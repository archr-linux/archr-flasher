// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 ArchR
use std::{fs::File, io::{Read, Seek, SeekFrom, Write}, path::Path};

/// Install the panel overlay, variant marker and the console's extlinux
/// config (soysauce, AISLPC boards; see console.rs) INSIDE the image file, before anything touches the
/// card. This is how the macOS and Linux paths configure the boot
/// partition. The ArchR boot FAT is a below-spec-cluster-count FAT32 that
/// the macOS msdos driver refuses to mount. On Linux, mounting the freshly
/// written card could reuse a stale vfat superblock of the previous card
/// layout and corrupt the DTBs. Patching the image up front also means a
/// subsequent verify pass covers the configuration bytes too. An empty
/// `dtbo` path preserves the existing overlay, including its absence.
pub fn patch_boot_partition(image: &mut File, dtbo: &Path, variant: &str) -> Result<(), String> {
    configure(image, dtbo, Some(variant), fatfs::FsOptions::new())
}

#[cfg(any(target_os = "android", test))]
pub fn patch_panel(image: &mut File, dtbo: &Path) -> Result<(), String> {
    configure(image, dtbo, None, fatfs::FsOptions::new())
}

pub(crate) fn configure(image: &mut File, dtbo: &Path, variant: Option<&str>, options: fatfs::FsOptions) -> Result<(), String> {
    use std::io::Read;

    let dtbo_bytes = if dtbo.as_os_str().is_empty() {
        None
    } else {
        let mut bytes = Vec::new();
        File::open(dtbo)
            .and_then(|mut f| f.read_to_end(&mut bytes))
            .map_err(|e| format!("err:image_patch reading dtbo at {}: {}", dtbo.display(), e))?;
        Some(bytes)
    };

    let img = image;
    let (part_start, part_end) = boot_partition_bounds(img)?;

    let slice = fscommon::StreamSlice::new(img, part_start, part_end)
        .map_err(|e| format!("err:image_patch slicing partition: {}", e))?;
    let fs = fatfs::FileSystem::new(slice, options)
        .map_err(|e| format!("err:image_patch opening FAT: {}", e))?;
    {
        let root = fs.root_dir();

        if let Some(dtbo_bytes) = dtbo_bytes {
            let overlays = root
                .create_dir("overlays")
                .map_err(|e| format!("err:image_patch overlays dir: {}", e))?;
            let mut f = overlays
                .create_file("mipi-panel.dtbo")
                .map_err(|e| format!("err:image_patch creating overlay: {}", e))?;
            f.truncate()
                .map_err(|e| format!("err:image_patch truncating overlay: {}", e))?;
            f.write_all(&dtbo_bytes)
                .map_err(|e| format!("err:image_patch writing overlay: {}", e))?;
        }

        let Some(variant) = variant else {
            drop(root);
            return fs.unmount().map_err(|e| format!("err:image_patch unmounting FAT: {}", e));
        };
        if crate::console::writes_variant_file(variant) {
            let mut v = root
                .create_file("variant")
                .map_err(|e| format!("err:image_patch creating variant: {}", e))?;
            v.truncate()
                .map_err(|e| format!("err:image_patch truncating variant: {}", e))?;
            v.write_all(variant.as_bytes())
                .map_err(|e| format!("err:image_patch writing variant: {}", e))?;
        }

        // Files an older image lacks (R36 Ultra: the eeclone DTB and its
        // extlinux config), added only when missing.
        for file in crate::console::bundled_boot_files(variant) {
            if root.open_file(file.path).is_ok() {
                continue;
            }
            if let Some((dir, _)) = file.path.rsplit_once('/') {
                root.create_dir(dir)
                    .map_err(|e| format!("err:image_patch {} dir: {}", dir, e))?;
            }
            let mut f = root
                .create_file(file.path)
                .map_err(|e| format!("err:image_patch creating {}: {}", file.path, e))?;
            f.truncate()
                .map_err(|e| format!("err:image_patch truncating {}: {}", file.path, e))?;
            f.write_all(file.bytes)
                .map_err(|e| format!("err:image_patch writing {}: {}", file.path, e))?;
        }

        if let Some(switch) = crate::console::extlinux_switch(variant) {
            let extlinux = root
                .open_dir("extlinux")
                .map_err(|e| format!("err:image_patch extlinux dir: {}", e))?;
            let mut board = Vec::new();
            match extlinux.open_file(&switch.source) {
                Ok(mut f) => {
                    f.read_to_end(&mut board)
                        .map_err(|e| format!("err:image_patch reading {}: {}", switch.source, e))?;
                }
                // Older soysauce images without the alternate config keep
                // the default; an AISLPC image must carry the board's.
                Err(_) if !switch.required => {}
                Err(e) => {
                    return Err(format!(
                        "err:image_no_board_config extlinux/{} is not in this image ({})",
                        switch.source, e
                    ));
                }
            }
            if board.is_empty() && switch.required {
                return Err(format!(
                    "err:image_no_board_config extlinux/{} is empty",
                    switch.source
                ));
            }
            if !board.is_empty() && switch.backup {
                let mut cur = Vec::new();
                extlinux
                    .open_file("extlinux.conf")
                    .and_then(|mut f| f.read_to_end(&mut cur).map(|_| ()))
                    .map_err(|e| format!("err:image_patch reading extlinux.conf: {}", e))?;
                let mut bak = extlinux
                    .create_file("extlinux.conf.bak")
                    .map_err(|e| format!("err:image_patch creating conf backup: {}", e))?;
                bak.truncate()
                    .map_err(|e| format!("err:image_patch truncating conf backup: {}", e))?;
                bak.write_all(&cur)
                    .map_err(|e| format!("err:image_patch writing conf backup: {}", e))?;
                drop(bak);
            }
            if !board.is_empty() {
                let mut conf = extlinux
                    .open_file("extlinux.conf")
                    .map_err(|e| format!("err:image_patch opening extlinux.conf: {}", e))?;
                conf.truncate()
                    .map_err(|e| format!("err:image_patch truncating extlinux.conf: {}", e))?;
                conf.write_all(&board)
                    .map_err(|e| format!("err:image_patch writing extlinux.conf: {}", e))?;
                drop(conf);
            }
        }
    }
    fs.unmount()
        .map_err(|e| format!("err:image_patch unmounting FAT: {}", e))?;
    Ok(())
}

/// Byte range of the boot FAT, the first MBR partition.
fn boot_partition_bounds(img: &mut File) -> Result<(u64, u64), String> {
    img.seek(SeekFrom::Start(0))
        .map_err(|e| format!("err:image_patch seeking image: {}", e))?;

    // First MBR partition entry: status byte at 446, type at 446+4,
    // start LBA (little endian u32) at 446+8, sector count at 446+12.
    let mut mbr = [0u8; 512];
    img.read_exact(&mut mbr)
        .map_err(|e| format!("err:image_patch reading MBR: {}", e))?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Err("err:image_patch image has no MBR signature".into());
    }
    let entry = &mbr[446..462];
    let ptype = entry[4];
    // FAT32 LBA (0x0c) or FAT32 CHS (0x0b); everything ArchR ships uses 0x0c.
    if ptype != 0x0c && ptype != 0x0b {
        return Err(format!(
            "err:image_patch first partition is not FAT32 (type 0x{:02x})",
            ptype
        ));
    }
    let start_lba = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as u64;
    let num_sectors = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as u64;
    if start_lba == 0 || num_sectors == 0 {
        return Err("err:image_patch empty boot partition entry".into());
    }
    let part_start = start_lba * 512;
    Ok((part_start, part_start + num_sectors * 512))
}

/// Read one file of the image's boot FAT, e.g. "overlays/mipi-panel.dtbo".
/// Used to read back what patch_boot_partition wrote before trusting it.
pub fn read_boot_file(image: &mut File, path: &str) -> Result<Vec<u8>, String> {
    let (start, end) = boot_partition_bounds(image)?;
    let slice = fscommon::StreamSlice::new(&mut *image, start, end)
        .map_err(|e| format!("err:image_patch slicing partition: {}", e))?;
    let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new())
        .map_err(|e| format!("err:image_patch opening FAT: {}", e))?;
    let mut bytes = Vec::new();
    fs.root_dir()
        .open_file(path)
        .and_then(|mut f| f.read_to_end(&mut bytes))
        .map_err(|e| format!("err:image_patch reading back {}: {}", path, e))?;
    Ok(bytes)
}
