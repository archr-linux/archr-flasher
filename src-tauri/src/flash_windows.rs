// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 ArchR
//
// Native Windows raw-disk writer, ported from rpi-imager's Windows engine
// (src/windows/diskpart_util.cpp + file_operations_windows.cpp).
//
// Why this exists: the previous Windows path shelled out to PowerShell
// (`Clear-Disk` + a .NET `FileStream` write). That is fragile — between
// clearing the disk and opening the FileStream, Windows can re-mount the
// volumes, and the raw write to sectors owned by a freshly-mounted volume
// comes back as "media is write protected" / access denied. Users saw the
// generic "Flash failed. Check that the SD card is ... write-protected"
// error even on perfectly good cards.
//
// rpi-imager avoids this by, in order:
//   1. Lock + dismount every volume on the target disk, then remove its
//      drive letter (DeleteVolumeMountPoint) so Explorer stops touching it.
//   2. Delete the partition layout (IOCTL_DISK_DELETE_DRIVE_LAYOUT).
//   3. Open \\.\PhysicalDriveN with FILE_FLAG_NO_BUFFERING |
//      FILE_FLAG_WRITE_THROUGH and write sector-aligned chunks.
//   4. Verify by reading the device back and comparing SHA-256.
//   5. Re-read the partition table (IOCTL_DISK_UPDATE_PROPERTIES) so the
//      boot partition re-enumerates for the post-write config step.
//
// The app already runs elevated (admin.manifest), so we can do all of this
// in-process with no PowerShell and no extra elevation.

use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::raw::c_ulong;
use sha2::{Sha256, Digest};

type Handle = isize;
const INVALID_HANDLE_VALUE: Handle = -1;

// Desired access / share / disposition / flags for CreateFileW.
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;

// DeviceIoControl codes (CTL_CODE-encoded, see winioctl.h).
const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
const FSCTL_ALLOW_EXTENDED_DASD_IO: u32 = 0x0009_0083;
const IOCTL_DISK_UPDATE_PROPERTIES: u32 = 0x0007_0140;
const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405c;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
// Mount manager (mountmgr.h): whether Windows mounts new volumes by itself
// ("mountvol /N" and "/E").
const IOCTL_MOUNTMGR_QUERY_AUTO_MOUNT: u32 = 0x006D_003C;
const IOCTL_MOUNTMGR_SET_AUTO_MOUNT: u32 = 0x006D_C040;

// A subset of Win32 error codes we translate into actionable messages.
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_WRITE_PROTECT: u32 = 19;
const ERROR_SHARING_VIOLATION: u32 = 32;

const FILE_BEGIN: u32 = 0;
const FILE_DEVICE_DISK: c_ulong = 7;

// STORAGE_DEVICE_NUMBER (winioctl.h): identifies which physical disk a
// volume lives on, so we can find every volume belonging to our target.
#[repr(C)]
struct StorageDeviceNumber {
    device_type: c_ulong,
    device_number: c_ulong,
    partition_number: c_ulong,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        h_key: Handle,
        lp_sub_key: *const u16,
        lp_value: *const u16,
        dw_flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *mut c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: Handle,
    ) -> Handle;
    fn DeviceIoControl(
        h_device: Handle,
        dw_io_control_code: u32,
        lp_in_buffer: *mut c_void,
        n_in_buffer_size: u32,
        lp_out_buffer: *mut c_void,
        n_out_buffer_size: u32,
        lp_bytes_returned: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
    fn WriteFile(
        h_file: Handle,
        lp_buffer: *const u8,
        n_number_of_bytes_to_write: u32,
        lp_number_of_bytes_written: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
    fn ReadFile(
        h_file: Handle,
        lp_buffer: *mut u8,
        n_number_of_bytes_to_read: u32,
        lp_number_of_bytes_read: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
    fn SetFilePointerEx(
        h_file: Handle,
        li_distance_to_move: i64,
        lp_new_file_pointer: *mut i64,
        dw_move_method: u32,
    ) -> i32;
    fn FlushFileBuffers(h_file: Handle) -> i32;
    fn CloseHandle(h_object: Handle) -> i32;
    fn GetLastError() -> u32;
    fn FindFirstVolumeW(lpsz_volume_name: *mut u16, cch_buffer_length: u32) -> Handle;
    fn FindNextVolumeW(h_find_volume: Handle, lpsz_volume_name: *mut u16, cch_buffer_length: u32) -> i32;
    fn FindVolumeClose(h_find_volume: Handle) -> i32;
    fn GetVolumePathNamesForVolumeNameW(
        lpsz_volume_name: *const u16,
        lpsz_volume_path_names: *mut u16,
        cch_buffer_length: u32,
        lpcch_return_length: *mut u32,
    ) -> i32;
    fn DeleteVolumeMountPointW(lpsz_volume_mount_point: *const u16) -> i32;
}

/// 4 KiB-aligned buffer, mandatory for FILE_FLAG_NO_BUFFERING: the kernel
/// rejects reads/writes whose buffer address or size is not sector-aligned.
struct AlignedBuffer {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedBuffer {
    fn new(size: usize) -> Self {
        let layout = Layout::from_size_align(size, 4096).expect("aligned layout");
        // SAFETY: layout has non-zero size and valid alignment.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        Self { ptr, layout }
    }
    fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: ptr is valid for layout.size() bytes, bound to &mut self.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        // SAFETY: ptr came from alloc_zeroed with this exact layout.
        unsafe { dealloc(self.ptr, self.layout) }
    }
}

const CHUNK_BYTES: usize = 4 * 1024 * 1024; // multiple of the 4 KiB sector alignment
const SECTOR: u64 = crate::windows_write::ALIGNMENT as u64;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_progress(path: &str, content: &str) {
    let _ = std::fs::write(path, content);
}

/// Parse the disk number from a `\\.\PhysicalDriveN` path.
fn extract_disk_number(device: &str) -> Result<u32, String> {
    let upper = device.to_uppercase();
    let idx = upper
        .find("PHYSICALDRIVE")
        .ok_or_else(|| format!("Not a physical drive path: {}", device))?;
    let digits: String = upper[idx + "PHYSICALDRIVE".len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits
        .parse::<u32>()
        .map_err(|_| format!("No disk number in: {}", device))
}

/// RAII wrapper so every early return closes the handle.
struct OwnedHandle(Handle);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: self.0 is a valid handle we own.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn open_handle(path: &str, access: u32, flags: u32) -> Result<OwnedHandle, u32> {
    let wpath = wide(path);
    // SAFETY: wpath is a valid NUL-terminated UTF-16 string; other args are
    // plain scalars. Returns INVALID_HANDLE_VALUE on failure.
    let h = unsafe {
        CreateFileW(
            wpath.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            flags,
            0,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        // SAFETY: no intervening calls since CreateFileW failed.
        Err(unsafe { GetLastError() })
    } else {
        Ok(OwnedHandle(h))
    }
}

/// Windows' automount, off for the write and the verify and back as it was
/// afterwards (Rufus does the same). The image's partition table lands on
/// the card while it is written; with automount on, Windows mounts the new
/// partitions it describes (volumes nobody locked) and writes to them
/// (System Volume Information, a FAT's dirty flag), so the card no longer
/// reads back as the image: "verify_failed" on good cards (issues #15, #16).
struct AutoMountOff {
    restore: bool,
}

impl AutoMountOff {
    fn new(diag: &mut DiagLog) -> AutoMountOff {
        let Ok(mgr) = open_handle(r"\\.\MountPointManager", GENERIC_READ | GENERIC_WRITE, 0) else {
            diag.push_str("automount: mount manager not reachable, left as it is\n");
            return AutoMountOff { restore: false };
        };
        let mut state: u32 = 0;
        let mut returned: u32 = 0;
        // SAFETY: mgr is valid; the out buffer is a u32 (MOUNTMGR_AUTO_MOUNT_STATE).
        let queried = unsafe {
            DeviceIoControl(mgr.0, IOCTL_MOUNTMGR_QUERY_AUTO_MOUNT, std::ptr::null_mut(), 0,
                &mut state as *mut u32 as *mut c_void, 4, &mut returned, std::ptr::null_mut()) != 0
        };
        if !queried || state == 0 {
            diag.push_str(if queried { "automount: already off\n" } else { "automount: state unknown, left as it is\n" });
            return AutoMountOff { restore: false };
        }
        let restore = set_automount(&mgr, 0);
        diag.push_str(if restore { "automount: off for the write\n" } else { "automount: could not turn it off\n" });
        AutoMountOff { restore }
    }
}

impl Drop for AutoMountOff {
    fn drop(&mut self) {
        if self.restore {
            if let Ok(mgr) = open_handle(r"\\.\MountPointManager", GENERIC_READ | GENERIC_WRITE, 0) {
                set_automount(&mgr, 1);
            }
        }
    }
}

fn set_automount(mgr: &OwnedHandle, state: u32) -> bool {
    let mut state = state;
    let mut returned: u32 = 0;
    // SAFETY: mgr is valid; the in buffer is a u32 (MOUNTMGR_SET_AUTO_MOUNT).
    unsafe {
        DeviceIoControl(mgr.0, IOCTL_MOUNTMGR_SET_AUTO_MOUNT, &mut state as *mut u32 as *mut c_void, 4,
            std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut()) != 0
    }
}

fn ioctl(h: Handle, code: u32) -> bool {
    let mut returned: u32 = 0;
    // SAFETY: h is a valid handle; no in/out buffers for these control codes.
    unsafe {
        DeviceIoControl(
            h,
            code,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        ) != 0
    }
}

/// Every volume Windows knows, as `\\?\Volume{...}\`, with the letters and
/// folders it is mounted at. By letter alone a volume that lost its own (a
/// flash stopped half way takes them off) is never found, never locked, and
/// Windows then denies the write (issues #32, #33).
fn volumes() -> Vec<(String, Vec<String>)> {
    let text = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
    let mut found = Vec::new();
    let mut name = [0u16; 64]; // a volume name has 49 characters
    // SAFETY: name is a writable buffer of the length given, here and below.
    let find = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if find == INVALID_HANDLE_VALUE {
        return found;
    }
    loop {
        let volume = text(&name);
        let mut paths = vec![0u16; 1024];
        let mut length = 0u32;
        // SAFETY: both strings are NUL-terminated or sized; length is a u32.
        let ok = unsafe {
            GetVolumePathNamesForVolumeNameW(wide(&volume).as_ptr(), paths.as_mut_ptr(), paths.len() as u32, &mut length) != 0
        };
        let mounted = if ok {
            paths.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(text).collect()
        } else {
            Vec::new()
        };
        found.push((volume, mounted));
        if unsafe { FindNextVolumeW(find, name.as_mut_ptr(), name.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: find came from FindFirstVolumeW and is closed once.
    unsafe { FindVolumeClose(find) };
    found
}

/// Lock + dismount every volume on the target physical disk and RETURN the
/// locked volume handles. The caller MUST keep them alive for the whole
/// write: Windows denies raw writes to a physical drive's sectors that fall
/// inside a mounted volume's extent unless that volume is locked (the classic
/// Win32DiskImager / Rufus pattern — dismounting then releasing the lock lets
/// Windows auto-remount the volume and re-arm the protection, which is why
/// WriteFile came back ERROR_ACCESS_DENIED). Dropping the returned handles
/// releases the locks. Best-effort: a volume that can't be locked is still
/// dismounted and its handle kept.
fn lock_and_dismount_volumes(disk: u32, diag: &mut DiagLog) -> Vec<OwnedHandle> {
    let mut held = Vec::new();
    for (volume, mounted) in volumes() {
        // A volume is opened by its name without the last backslash.
        let vol_path = volume.trim_end_matches('\\');
        let letter = if mounted.is_empty() { "without a letter".to_string() } else { mounted.join(" ") };

        // Query which physical disk this volume sits on (0 access is enough
        // for IOCTL_STORAGE_GET_DEVICE_NUMBER).
        let query = match open_handle(vol_path, 0, 0) {
            Ok(h) => h,
            Err(_) => continue,
        };
        let mut sdn = StorageDeviceNumber { device_type: 0, device_number: 0, partition_number: 0 };
        let mut returned: u32 = 0;
        // SAFETY: query.0 is valid; sdn is a correctly-sized out buffer.
        let ok = unsafe {
            DeviceIoControl(
                query.0,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null_mut(),
                0,
                &mut sdn as *mut _ as *mut c_void,
                std::mem::size_of::<StorageDeviceNumber>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            ) != 0
        };
        drop(query);
        // Optical drives count from 0 too: only FILE_DEVICE_DISK is a disk.
        if !ok || sdn.device_type != FILE_DEVICE_DISK || sdn.device_number != disk {
            continue;
        }

        eprintln!("[flash-win] locking + dismounting volume {}", letter);
        diag.push_str(&format!("volume {}: lock+dismount\n", letter));
        let vh = match open_handle(vol_path, GENERIC_READ | GENERIC_WRITE, 0) {
            Ok(h) => h,
            Err(e) => {
                diag.push_str(&format!("volume {}: open failed, win {}\n", letter, e));
                continue;
            }
        };

        // Lock with geometric backoff (Explorer / AV / indexer may hold it).
        let mut delay = 100u64;
        let mut locked = false;
        for attempt in 0..8 {
            if ioctl(vh.0, FSCTL_LOCK_VOLUME) {
                locked = true;
                break;
            }
            if attempt < 7 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                delay *= 2;
            }
        }
        // Dismount whether or not the lock stuck; a dismounted+locked volume
        // is what lets the physical-drive write through.
        ioctl(vh.0, FSCTL_DISMOUNT_VOLUME);
        if !locked {
            eprintln!("[flash-win] warning: could not lock {} — write may still be denied", letter);
            diag.push_str(&format!("volume {}: LOCK FAILED, write may be denied\n", letter));
        } else {
            diag.push_str(&format!("volume {}: locked\n", letter));
        }

        // Take its letter off so Explorer stops probing it. This does not
        // affect the lock we hold.
        for path in &mounted {
            // SAFETY: a valid NUL-terminated UTF-16 string, ending in a
            // backslash as Windows gave it.
            unsafe { DeleteVolumeMountPointW(wide(path).as_ptr()) };
        }

        // Keep the (locked) handle alive by moving it into the returned vec.
        held.push(vh);
    }
    if held.is_empty() {
        diag.push_str("no volumes to lock on the disk\n");
    }
    held
}

/// The mode of Windows' ransomware protection ("Controlled folder access"),
/// the one a company's policy sets before the user's own.
fn controlled_folder_access() -> Option<u32> {
    const HKEY_LOCAL_MACHINE: Handle = 0x8000_0002_u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const KEY: &str = r"Windows Defender\Windows Defender Exploit Guard\Controlled Folder Access";
    [r"SOFTWARE\Policies\Microsoft", r"SOFTWARE\Microsoft"].iter().find_map(|root| {
        let mut mode = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: NUL-terminated names and an output of the size given.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                wide(&format!(r"{root}\{KEY}")).as_ptr(),
                wide("EnableControlledFolderAccess").as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut mode as *mut u32).cast(),
                &mut size,
            )
        };
        (status == 0).then_some(mode)
    })
}

/// Ask Windows to re-read the partition table so the boot partition
/// re-enumerates and can be mounted by the post-write config step.
fn rescan_disk(device: &str) {
    if let Ok(h) = open_handle(device, GENERIC_READ | GENERIC_WRITE, 0) {
        ioctl(h.0, IOCTL_DISK_UPDATE_PROPERTIES);
    }
    // Give the OS a moment to bring the new volume online before the
    // PowerShell config step tries to assign it a drive letter.
    std::thread::sleep(std::time::Duration::from_millis(1500));
}

// The returned strings are stable tokens (err:<kind>) that the frontend's
// translateError() maps to a localized message. The parenthetical detail is
// only for logs — the UI shows the translated key, never this English text.
fn classify_open_error(err: u32, device: &str) -> String {
    match err {
        ERROR_ACCESS_DENIED => format!("err:device_busy (access denied opening {})", device),
        ERROR_SHARING_VIOLATION => format!("err:device_busy ({} in use)", device),
        ERROR_WRITE_PROTECT => format!("err:write_protected ({})", device),
        _ => format!("err:open_device ({} win {})", device, err),
    }
}

struct Writer<'a> {
    dev: &'a OwnedHandle,
    diag: &'a mut DiagLog,
}

impl crate::windows_write::Disk for Writer<'_> {
    fn write(&mut self, data: &[u8]) -> Result<usize, u32> {
        let mut wrote = 0;
        // SAFETY: synchronous handle, sector-aligned slice and valid output.
        let ok = unsafe {
            WriteFile(self.dev.0, data.as_ptr(), data.len() as u32, &mut wrote, std::ptr::null_mut())
        };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(wrote as usize)
    }

    fn seek(&mut self, offset: u64) -> Result<(), u32> {
        // SAFETY: the validated image fits a positive i64 disk capacity.
        if unsafe { SetFilePointerEx(self.dev.0, offset as i64, std::ptr::null_mut(), FILE_BEGIN) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), u32> {
        // SAFETY: the handle remains open throughout the write pass.
        if unsafe { FlushFileBuffers(self.dev.0) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(())
    }

    fn media_count(&self) -> Option<u32> {
        const IOCTL_STORAGE_CHECK_VERIFY: u32 = 0x002d_4800;
        let mut count = 0u32;
        let mut size = 0;
        // SAFETY: the optional media change count is a single ULONG.
        let ok = unsafe {
            DeviceIoControl(self.dev.0, IOCTL_STORAGE_CHECK_VERIFY, std::ptr::null_mut(), 0,
                (&mut count as *mut u32).cast(), 4, &mut size, std::ptr::null_mut())
        };
        (ok != 0 && size == 4).then_some(count)
    }

    fn retry(&mut self, offset: u64, error: u32, attempt: u8) {
        self.diag.push_str(&format!(
            "write win {error} at offset {offset}, retry {attempt} pending media check\n"
        ));
        std::thread::sleep(std::time::Duration::from_millis(250 * u64::from(attempt)));
    }
}

/// Full raw write: unmount → clean → write → verify → rescan.
pub fn write_image(
    device: &str,
    image: &mut crate::preflight::PreparedImage,
    progress_path: &str,
    verify: bool,
    diag: &mut DiagLog,
) -> Result<(), String> {
    let disk = extract_disk_number(device)?;
    let image_size = crate::preflight::validate_image_file(&mut image.file)?;
    let image_path = image.path.to_string_lossy();
    let query = open_handle(device, GENERIC_READ, 0)
        .map_err(|e| classify_open_error(e, device))?;
    let mut capacity = 0i64;
    let mut returned = 0u32;
    // GET_LENGTH_INFO is read-only and runs before dismounting or any raw write.
    let queried = unsafe {
        DeviceIoControl(query.0, IOCTL_DISK_GET_LENGTH_INFO, std::ptr::null_mut(), 0,
            &mut capacity as *mut i64 as *mut c_void, std::mem::size_of::<i64>() as u32,
            &mut returned, std::ptr::null_mut())
    };
    if queried == 0 || returned < 8 || capacity <= 0 {
        return Err("Cannot determine target capacity; refusing to write".into());
    }
    crate::preflight::validate_capacity(image_size, Some(capacity as u64), SECTOR)?;
    drop(query);

    eprintln!("=== archr flash (windows native) ===");
    eprintln!("  device = {} (disk {})", device, disk);
    eprintln!("  image  = {} ({} bytes)", image_path, image_size);
    eprintln!("  verify = {}", verify);
    diag.push_str(&format!(
        "native write: device {} (disk {}), image {} ({} bytes), verify {}\n",
        device, disk, image_path, image_size, verify
    ));

    // Lock + dismount the disk's volumes and HOLD the locks for the whole
    // write+verify. Two things matter here (learned from Rufus, format.c):
    //   - Releasing the locks early lets Windows remount the volume and deny
    //     the raw write (ERROR_ACCESS_DENIED).
    //   - We must NOT open+close a separate physical handle to "clean" the
    //     layout first: closing it makes Windows re-enumerate the disk and
    //     reassign the volume, which invalidates the lock we are holding and
    //     re-arms the write protection. The image write lays down the new
    //     partition table itself, so no pre-clean is needed.
    let automount = AutoMountOff::new(diag);
    let volume_locks = lock_and_dismount_volumes(disk, diag);

    write_progress(progress_path, "STAGE:writing");
    let (write_hash, retried) = match write_pass(device, &mut image.file, image_size, capacity as u64, progress_path, diag) {
        Ok((h, retried)) => {
            diag.push_str(&format!("write pass done, sha256 {}\n", h));
            (h, retried)
        }
        Err(e) => {
            let mode = controlled_folder_access();
            let e = crate::windows_write::explain(e, mode);
            diag.push_str(&format!("write pass failed: {}\n", e));
            diag.push_str(&format!(
                "controlled folder access: {}, program: {}\n",
                mode.map_or("not set".into(), |m| m.to_string()),
                std::env::current_exe().unwrap_or_default().display()
            ));
            return Err(e);
        }
    };

    if retried && !verify {
        diag.push_str("verification required after a write retry\n");
    }
    if verify || retried {
        write_progress(progress_path, "STAGE:verifying:0");
        let read_hash = match verify_pass(device, image_size, progress_path) {
            Ok(h) => h,
            Err(e) => {
                diag.push_str(&format!("verify read failed: {}\n", e));
                return Err(e);
            }
        };
        if read_hash != write_hash {
            eprintln!("  verify mismatch: expected {} got {}", write_hash, read_hash);
            diag.push_str(&format!(
                "verify mismatch: wrote {}, read back {}\n", write_hash, read_hash
            ));
            locate_mismatch(device, &mut image.file, image_size, diag);
            return Err("verify_failed".to_string());
        }
        eprintln!("  verify ok: {}", read_hash);
        diag.push_str("verify ok, hashes match\n");
    }

    // Release the volume locks so the freshly-written partitions can mount
    // for the config step, then ask Windows to re-read the partition table.
    drop(volume_locks);
    drop(automount);
    rescan_disk(device);
    diag.push_str("volume locks released, disk rescanned\n");
    write_progress(progress_path, "STAGE:done");
    Ok(())
}

fn write_pass(
    device: &str,
    image: &mut File,
    image_size: u64,
    capacity: u64,
    progress_path: &str,
    diag: &mut DiagLog,
) -> Result<(String, bool), String> {
    use crate::windows_write::Session;
    let dev = open_handle(
        device,
        GENERIC_READ | GENERIC_WRITE,
        FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH | FILE_FLAG_SEQUENTIAL_SCAN,
    )
    .map_err(|e| classify_open_error(e, device))?;

    // Disable I/O boundary checks on the write handle (Rufus does this before
    // every raw write — "I/O boundary checks disabled"). Without it, writes
    // that straddle the extents Windows still considers volume-owned can come
    // back ERROR_ACCESS_DENIED even with the volumes locked. Also take a
    // best-effort lock on the physical handle itself; it returns
    // ERROR_INVALID_FUNCTION on a non-volume handle, which is harmless.
    ioctl(dev.0, FSCTL_ALLOW_EXTENDED_DASD_IO);
    ioctl(dev.0, FSCTL_LOCK_VOLUME);

    let mut writer = Writer { dev: &dev, diag };
    let mut session = Session::new(&writer);
    let mut aligned = AlignedBuffer::new(CHUNK_BYTES);
    let buf = aligned.as_mut_slice();
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;
    // The first chunk (partition table and the start of the boot partition)
    // goes on the card last; zeros take its place meanwhile, so the card has
    // no partitions for Windows to find while the rest is written.
    let mut head = AlignedBuffer::new(CHUNK_BYTES);
    let mut head_size = 0usize;

    loop {
        let to_read = ((image_size - written).min(CHUNK_BYTES as u64)) as usize;
        if to_read == 0 {
            break;
        }
        image.read_exact(&mut buf[..to_read])
            .map_err(|e| format!("image read at {}: {}", written, e))?;
        let filled = to_read;

        // Hash the real image bytes (before zero-padding the tail).
        hasher.update(&buf[..filled]);

        // FILE_FLAG_NO_BUFFERING needs a sector-multiple write size; pad the
        // final short chunk with zeros (the disk tail is unused).
        let aligned_size = ((filled as u64 + SECTOR - 1) & !(SECTOR - 1)) as usize;
        for b in &mut buf[filled..aligned_size] {
            *b = 0;
        }
        if written == 0 {
            head.as_mut_slice()[..aligned_size].copy_from_slice(&buf[..aligned_size]);
            head_size = aligned_size;
            buf[..aligned_size].fill(0);
        }

        session.chunk(&mut writer, written, &buf[..aligned_size])?;

        written += filled as u64;
        write_progress(progress_path, &written.to_string());
    }

    // Zero the end of the card: a stale backup GPT there turns the card
    // into a hybrid MBR at the first boot (see tailwipe.rs). Best effort
    // and outside the session's retries: a card whose tail cannot be
    // written still boots.
    if let Some((off, len)) = crate::tailwipe::tail_wipe_range(capacity, image_size, SECTOR) {
        use crate::windows_write::Disk;
        let len = len as usize;
        buf[..len].fill(0);
        match writer.seek(off).and_then(|_| writer.write(&buf[..len])) {
            Ok(n) if n == len => writer.diag.push_str(&format!("tail wiped: {len} bytes at {off}\n")),
            Ok(n) => writer.diag.push_str(&format!("tail wipe short: {n} of {len} bytes at {off}\n")),
            Err(e) => writer.diag.push_str(&format!("tail wipe failed at {off}: win {e}\n")),
        }
    }

    session.finish(&mut writer, written, &head.as_mut_slice()[..head_size])?;
    eprintln!("  wrote {} bytes", written);
    Ok((format!("{:x}", hasher.finalize()), session.retries > 0))
}

/// After a failed verify, which parts of the card differ from the image, for
/// the log: a few spots inside a partition point at something writing to the
/// card (a mounted volume, antivirus); everything from some point on, at a
/// card smaller than it says (a fake) or one that stopped taking writes.
fn locate_mismatch(device: &str, image: &mut File, image_size: u64, diag: &mut DiagLog) {
    use std::io::{Seek, SeekFrom};
    let Ok(dev) = open_handle(device, GENERIC_READ, FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN) else {
        return;
    };
    if image.seek(SeekFrom::Start(0)).is_err() {
        return;
    }
    // SAFETY: dev is valid; null new-pointer is allowed.
    unsafe { SetFilePointerEx(dev.0, 0, std::ptr::null_mut(), FILE_BEGIN) };
    let mut aligned = AlignedBuffer::new(CHUNK_BYTES);
    let card = aligned.as_mut_slice();
    let mut want = vec![0u8; CHUNK_BYTES];
    let (mut at, mut bad, mut zeros) = (0u64, 0u64, 0u64);
    let mut first = Vec::new();
    while at < image_size {
        let n = (image_size - at).min(CHUNK_BYTES as u64) as usize;
        if image.read_exact(&mut want[..n]).is_err() {
            break;
        }
        let mut got: u32 = 0;
        // SAFETY: dev is valid; card is valid for CHUNK_BYTES.
        let ok = unsafe { ReadFile(dev.0, card.as_mut_ptr(), CHUNK_BYTES as u32, &mut got, std::ptr::null_mut()) != 0 };
        if !ok || (got as usize) < n {
            diag.push_str(&format!("verify: card read stopped at {} MiB\n", at >> 20));
            break;
        }
        if card[..n] != want[..n] {
            bad += 1;
            if card[..n].iter().all(|&b| b == 0) {
                zeros += 1;
            }
            if first.len() < 8 {
                let off = card[..n].iter().zip(&want[..n]).position(|(a, b)| a != b).unwrap_or(0) as u64;
                first.push(format!("{} MiB", (at + off) >> 20));
            }
        }
        at += n as u64;
    }
    diag.push_str(&format!(
        "verify: {} of {} chunks of 4 MiB differ ({} read back as zeros); first at {}\n",
        bad,
        (image_size + CHUNK_BYTES as u64 - 1) / CHUNK_BYTES as u64,
        zeros,
        first.join(", ")
    ));
}

fn verify_pass(device: &str, image_size: u64, progress_path: &str) -> Result<String, String> {
    let dev = open_handle(
        device,
        GENERIC_READ,
        FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN,
    )
    .map_err(|e| classify_open_error(e, device))?;
    // Rewind to the start of the disk.
    // SAFETY: dev is valid; null new-pointer is allowed.
    unsafe { SetFilePointerEx(dev.0, 0, std::ptr::null_mut(), FILE_BEGIN) };

    let mut aligned = AlignedBuffer::new(CHUNK_BYTES);
    let buf = aligned.as_mut_slice();
    let mut hasher = Sha256::new();
    let mut read_so_far: u64 = 0;
    let mut last_pct = u32::MAX;

    while read_so_far < image_size {
        // Reads under NO_BUFFERING must be sector-multiple, so always read a
        // full aligned chunk and only hash the real image bytes.
        let mut got: u32 = 0;
        // SAFETY: dev is valid; buf is valid for CHUNK_BYTES.
        let ok = unsafe {
            ReadFile(
                dev.0,
                buf.as_mut_ptr(),
                CHUNK_BYTES as u32,
                &mut got,
                std::ptr::null_mut(),
            ) != 0
        };
        if !ok {
            // SAFETY: no intervening calls since ReadFile failed.
            return Err(format!("err:verify_read (read win {}, offset {})", unsafe { GetLastError() }, read_so_far));
        }
        if got == 0 {
            break;
        }
        let want = ((image_size - read_so_far).min(got as u64)) as usize;
        hasher.update(&buf[..want]);
        read_so_far += want as u64;

        let pct = (read_so_far as f64 / image_size as f64 * 100.0) as u32;
        if pct != last_pct {
            write_progress(progress_path, &format!("STAGE:verifying:{}", pct));
            last_pct = pct;
        }
    }

    if read_so_far != image_size {
        return Err(format!(
            "err:verify_read (short read {} of {} bytes)",
            read_so_far, image_size
        ));
    }
    Ok(format!("{:x}", hasher.finalize()))
}


// ---------------------------------------------------------------------------
// Windows flash orchestration (moved here from flash.rs). Uses the native
// write_image above, then a small PowerShell step for the post-write config.
// ---------------------------------------------------------------------------
#[allow(unused_imports)]
use crate::flash::{emit_progress, validate_device, poll_flash_progress};
#[allow(unused_imports)]
use crate::diaglog::DiagLog;
#[allow(unused_imports)]
use std::fs;
#[allow(unused_imports)]
use std::path::PathBuf;
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use std::sync::atomic::{AtomicBool, Ordering};
#[allow(unused_imports)]
use tauri::AppHandle;
// ---------------------------------------------------------------------------
// Windows: admin manifest provides elevation at startup (like Rufus).
// No runtime UAC, no PowerShell elevation layers, no visible windows.
// ---------------------------------------------------------------------------
#[cfg(target_os = "windows")]
pub fn flash_image_privileged(
    app: &AppHandle,
    image: crate::preflight::PreparedImage,
    device: &str,
    custom_dtbo_path: &str,
    variant: &str,
    verify: bool,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let mut diag = DiagLog::new();
    let result = flash_core_windows(
        app, image, device, custom_dtbo_path, variant, verify, &mut diag,
    );
    match &result {
        Ok(()) => diag.push_str("result: success\n"),
        Err(e) => diag.push_str(&format!("result: {}\n", e)),
    }
    result.map_err(crate::diaglog::with_log_hint)
}

#[cfg(target_os = "windows")]
fn flash_core_windows(
    app: &AppHandle,
    mut image: crate::preflight::PreparedImage,
    device: &str,
    custom_dtbo_path: &str,
    variant: &str,
    verify: bool,
    diag: &mut DiagLog,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let image_path = image.path.to_string_lossy().into_owned();
    validate_device(device)?;
    diag.push_str(&format!(
        "device: {}\nimage: {}\nverify: {}\n", device, image_path, verify
    ));

    // Validate the selected board on the pinned source before unmounting,
    // disabling automount or writing any part of the target.
    crate::windows_boot::check(&mut image.file, variant)?;
    let image_size = image.size;

    // Step 2: Raw write via the native writer (ported from rpi-imager). The
    // app is already elevated (admin.manifest), so this runs in-process with
    // no PowerShell. It unmounts/locks the disk's volumes, clears the layout,
    // writes with FILE_FLAG_NO_BUFFERING, verifies, then rescans — which is
    // what avoids the "media is write-protected" failures the old
    // Clear-Disk + FileStream path produced.
    let temp = std::env::temp_dir();
    let progress_file = temp.join("archr-flash-progress");
    let _ = fs::remove_file(&progress_file);
    fs::write(&progress_file, "0").ok();

    emit_progress(app, 60.0, "writing");

    let stop = Arc::new(AtomicBool::new(false));
    let poll_handle = poll_flash_progress(
        app.clone(), progress_file.clone(), image_size, stop.clone(),
    );

    let write_result = crate::flash_windows::write_image(
        device,
        &mut image,
        &progress_file.to_string_lossy(),
        verify,
        diag,
    );

    stop.store(true, Ordering::Relaxed);
    let _ = poll_handle.join();

    if let Err(e) = write_result {
        let _ = fs::remove_file(&progress_file);
        return Err(e);
    }

    // Step 3: Post-write config (mount boot partition, copy DTBO, write the
    // variant file, switch extlinux.conf for soysauce and the AISLPC
    // boards). This stays in PowerShell — it only touches a mounted FAT
    // partition with high-level cmdlets, none of the fragile raw-disk work.
    emit_progress(app, 95.0, "syncing");
    let switch = crate::console::extlinux_switch(variant);

    // Files the image may lack (R36 Ultra: eeclone DTB and its config)
    // go through a temp dir; the script copies each one only if missing.
    let bundled = crate::console::bundled_boot_files(variant);
    let bundle_dir = temp.join("archr-flash-bundle");
    let _ = fs::remove_dir_all(&bundle_dir);
    for file in bundled {
        let dest = bundle_dir.join(file.path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Cannot stage {}: {}", file.path, e))?;
        }
        fs::write(&dest, file.bytes)
            .map_err(|e| format!("Cannot stage {}: {}", file.path, e))?;
    }
    let bundle_list = bundled.iter().map(|f| f.path).collect::<Vec<_>>().join(";");

    let script_path = temp.join("archr-flash-config.ps1");
    let script_content = generate_windows_config_script();
    fs::write(&script_path, &script_content)
        .map_err(|e| format!("Cannot write config script: {}", e))?;

    // Device/DTBO/variant travel as environment variables, not script
    // literals: Windows PowerShell 5.1 reads a BOM-less .ps1 in the ANSI
    // code page, so non-ASCII paths (e.g. Chinese folder names) turned
    // into mojibake and Test-Path failed (#12). The environment block is
    // UTF-16 end to end, immune to code pages, and keeping the script
    // pure ASCII also removes the quote-escaping surface.
    let output = Command::new("powershell")
        .env("ARCHR_DEVICE", device)
        .env("ARCHR_DTBO", custom_dtbo_path)
        .env("ARCHR_VARIANT", variant)
        .env("ARCHR_WRITE_VARIANT", if crate::console::writes_variant_file(variant) { "1" } else { "0" })
        .env("ARCHR_EXTLINUX_SRC", switch.as_ref().map(|s| s.source.as_str()).unwrap_or(""))
        .env("ARCHR_EXTLINUX_REQUIRED", if switch.as_ref().is_some_and(|s| s.required) { "1" } else { "0" })
        .env("ARCHR_EXTLINUX_BACKUP", if switch.as_ref().is_some_and(|s| s.backup) { "1" } else { "0" })
        .env("ARCHR_BUNDLE_DIR", &bundle_dir)
        .env("ARCHR_BUNDLE_FILES", &bundle_list)
        .args([
            "-NoProfile", "-ExecutionPolicy", "Bypass",
            "-File", script_path.to_str().unwrap_or(""),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run PowerShell: {}", e))?
        .wait_with_output()
        .map_err(|e| format!("Failed to wait for PowerShell: {}", e))?;

    let _ = fs::remove_file(&script_path);
    let _ = fs::remove_file(&progress_file);
    let _ = fs::remove_dir_all(&bundle_dir);

    let cfg_stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    diag.push_str(&format!(
        "config script: {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}\n",
        output.status, cfg_stdout.trim(), stderr.trim()
    ));

    if output.status.success() {
        emit_progress(app, 100.0, "done");
        return Ok(());
    }

    Err(format!("Flash failed: {}", stderr.trim()))
}

/// Generate the post-write PowerShell config script. The raw image write is
/// done natively (see flash_windows::write_image), which already cleared,
/// wrote, verified and rescanned the disk. This script only mounts the boot
/// partition and lays down the panel config:
/// - Copy the custom DTBO as overlays/mipi-panel.dtbo
/// - Write the `variant` file (R36S family)
/// - Add the bundled boot files the image lacks (R36 Ultra)
/// - Switch extlinux.conf for soysauce, G350, R36 Ultra and the AISLPC boards
#[cfg(target_os = "windows")]
fn generate_windows_config_script() -> String {
    // Pure-ASCII script; all variable input arrives via the environment
    // (see the caller). UTF-8 console output so stderr survives
    // from_utf8_lossy in the crash reporter instead of arriving in the
    // OEM code page.
    format!(
        r#"$ErrorActionPreference = "Stop"
try {{
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $Device = $env:ARCHR_DEVICE
    $CustomDTBO = $env:ARCHR_DTBO
    $Variant = $env:ARCHR_VARIANT

    $diskNum = [int]([regex]::Match($Device, '\d+$').Value)

    # Find and mount boot partition
    $bootPart = Get-Partition -DiskNumber $diskNum -PartitionNumber 1 -ErrorAction SilentlyContinue
    if ($bootPart -and (-not $bootPart.DriveLetter -or $bootPart.DriveLetter -eq [char]0)) {{
        $bootPart | Add-PartitionAccessPath -AssignDriveLetter -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
        $bootPart = Get-Partition -DiskNumber $diskNum -PartitionNumber 1 -ErrorAction SilentlyContinue
    }}

    if (-not ($bootPart -and $bootPart.DriveLetter -and $bootPart.DriveLetter -ne [char]0)) {{
        throw "Could not mount boot partition to configure panel"
    }}

    # Right after the rescan the letter can be assigned while the volume is
    # still being mounted (#26): wait for it, up to 20 s.
    $bootDrive = "$($bootPart.DriveLetter):\"
    $tries = 0
    while (-not (Test-Path $bootDrive) -and $tries -lt 40) {{
        Start-Sleep -Milliseconds 500
        $tries++
    }}
    if (-not (Test-Path $bootDrive)) {{
        throw "Boot partition drive $bootDrive not accessible"
    }}

    # Empty means retain the panel configuration shipped in the image.
    # Selected sources were validated in Rust before the raw write.
    if (-not [string]::IsNullOrWhiteSpace($CustomDTBO)) {{
        $overlayDir = Join-Path $bootDrive "overlays"
        if (-not (Test-Path -LiteralPath $overlayDir)) {{
            New-Item -ItemType Directory -Path $overlayDir -Force | Out-Null
        }}
        Copy-Item -LiteralPath $CustomDTBO -Destination (Join-Path $overlayDir "mipi-panel.dtbo") -Force
    }}

    # Write variant file (R36S family only; AISLPC boards take none)
    if ($env:ARCHR_WRITE_VARIANT -eq '1') {{
        Set-Content -Path (Join-Path $bootDrive "variant") -Value $Variant -NoNewline
    }}

    # Files an older image lacks (R36 Ultra: the eeclone DTB and its
    # extlinux config), copied only when the card has none.
    $bundleFiles = $env:ARCHR_BUNDLE_FILES
    if (-not [string]::IsNullOrWhiteSpace($bundleFiles)) {{
        foreach ($rel in $bundleFiles.Split(';')) {{
            $relWin = $rel.Replace('/', '\')
            $dest = Join-Path $bootDrive $relWin
            if (-not (Test-Path -LiteralPath $dest)) {{
                $destDir = Split-Path -Parent $dest
                if (-not (Test-Path -LiteralPath $destDir)) {{
                    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
                }}
                Copy-Item -LiteralPath (Join-Path $env:ARCHR_BUNDLE_DIR $relWin) -Destination $dest
            }}
        }}
    }}

    # Switch extlinux config for consoles that boot with their own one
    # (soysauce: explicit FDT; AISLPC: one device tree per screen). This
    # mirrors the Linux flash path; without it the board keeps the
    # default extlinux.conf and boots the wrong device tree, or none.
    $extlinuxSrc = $env:ARCHR_EXTLINUX_SRC
    if (-not [string]::IsNullOrWhiteSpace($extlinuxSrc)) {{
        $extlinuxDir = Join-Path $bootDrive "extlinux"
        $extlinuxConf = Join-Path $extlinuxDir "extlinux.conf"
        $boardConf = Join-Path $extlinuxDir $extlinuxSrc
        if (Test-Path -LiteralPath $boardConf) {{
            if ($env:ARCHR_EXTLINUX_BACKUP -eq '1' -and (Test-Path -LiteralPath $extlinuxConf)) {{
                Copy-Item -LiteralPath $extlinuxConf -Destination (Join-Path $extlinuxDir "extlinux.conf.bak") -Force
            }}
            Copy-Item -LiteralPath $boardConf -Destination $extlinuxConf -Force
        }} elseif ($env:ARCHR_EXTLINUX_REQUIRED -eq '1') {{
            throw "err:image_no_board_config extlinux/$extlinuxSrc is not in this image"
        }}
    }}

    exit 0
}} catch {{
    Write-Error $_.Exception.Message
    exit 1
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erases the disk ARCHR_TEST_DISK: only for the virtual one that
    /// .github/workflows/windows-write.yml makes.
    #[test]
    #[ignore]
    fn writes_a_disk_whose_volume_has_no_letter() {
        let disk: u32 = std::env::var("ARCHR_TEST_DISK").unwrap().parse().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("card.img");
        // An ArcherOS partition table and no zeros after it.
        let mut bytes: Vec<u8> = (0..32usize << 20).map(|i| (i % 251) as u8 + 1).collect();
        bytes[446..510].fill(0);
        for (i, (kind, first, count)) in
            [(0x0cu8, 2048u32, 40960u32), (0x83, 43008, 8192), (0x83, 51200, 8192)].into_iter().enumerate()
        {
            let entry = &mut bytes[446 + i * 16..462 + i * 16];
            entry[4] = kind;
            entry[8..12].copy_from_slice(&first.to_le_bytes());
            entry[12..16].copy_from_slice(&count.to_le_bytes());
        }
        bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
        std::fs::write(&path, &bytes).unwrap();
        let mut image =
            crate::preflight::PreparedImage::from_file(File::open(&path).unwrap(), path.clone())
                .unwrap();
        let progress = dir.path().join("progress");
        let mut diag = DiagLog::new();
        let result = write_image(
            &format!(r"\\.\PhysicalDrive{disk}"),
            &mut image,
            progress.to_str().unwrap(),
            true,
            &mut diag,
        );
        drop(diag);
        println!("{}", std::fs::read_to_string(crate::diaglog::log_path()).unwrap_or_default());
        assert_eq!(result, Ok(()));
    }
}
