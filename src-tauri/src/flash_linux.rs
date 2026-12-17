// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 ArchR
//
// Linux flash path: pkexec + bash orchestration driving the native
// archr-flash-write helper (see flashwrite.rs). Split out of flash.rs so
// each OS owns its own flash logic.
#![allow(unused_imports)]

use std::io::{BufReader, Read, Write};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use serde::Serialize;
use crate::flash::{emit_progress, validate_device, poll_flash_progress};
use crate::diaglog::DiagLog;

// ---------------------------------------------------------------------------
// Linux: pkexec + helper script
// ---------------------------------------------------------------------------
#[cfg(target_os = "linux")]
pub fn flash_image_privileged(
    app: &AppHandle,
    image: crate::preflight::PreparedImage,
    device: &str,
    custom_dtbo_path: &str,
    variant: &str,
    verify: bool,
) -> Result<(), String> {
    let mut diag = DiagLog::new();
    let result = flash_core_linux(
        app, image, device, custom_dtbo_path, variant, verify, &mut diag,
    );
    match &result {
        Ok(()) => diag.push_str("result: success\n"),
        Err(e) => diag.push_str(&format!("result: {}\n", e)),
    }
    result.map_err(crate::diaglog::with_log_hint)
}

#[cfg(target_os = "linux")]
fn flash_core_linux(
    app: &AppHandle,
    image: crate::preflight::PreparedImage,
    device: &str,
    custom_dtbo_path: &str,
    variant: &str,
    verify: bool,
    diag: &mut DiagLog,
) -> Result<(), String> {
    use std::process::{Command, Stdio};
    use std::os::unix::fs::PermissionsExt;

    use tauri::Manager;

    let image_path = image.path.to_string_lossy().into_owned();
    validate_device(device)?;
    diag.push_str(&format!(
        "device: {}\nimage: {}\nverify: {}\n", device, image_path, verify
    ));

    // Configure the boot partition inside a private copy before writing,
    // so nothing ever mounts the card. The cache dir is on the user's data
    // disk; /tmp is often a small tmpfs.
    diag.push_str(&format!(
        "patching boot partition (dtbo: {}, variant: {})\n",
        custom_dtbo_path, variant
    ));
    let work_dir = app.path().app_cache_dir()
        .map_err(|e| format!("Cache dir error: {}", e))?;
    let image = stage_boot_config(image, Path::new(custom_dtbo_path), variant, &work_dir)
        .inspect_err(|e| diag.push_str(&format!("boot patch failed: {}\n", e)))?;
    diag.push_str(&format!("boot partition patched in {}\n", image.path.display()));

    // The GUI materialized and validated any archive in a private file.
    // The privileged helper gets that same descriptor as stdin, never the
    // pathname, plus its dev:ino:size identity. It revalidates the format and
    // checks target capacity on the descriptor before writing.
    let image_size = image.size;
    let image_id = crate::flashwrite::image_identity(&image.file)?;
    // Read-only, even when the image is the O_RDWR decompression temp file.
    let image_stdin = crate::flashwrite::read_only_descriptor(&image.file)?;

    // Step 2: Write helper script to temp file
    let script_path = std::env::temp_dir().join("archr-flash.sh");
    fs::write(&script_path, FLASH_SCRIPT)
        .map_err(|e| format!("Cannot write helper script: {}", e))?;
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("Cannot set script permissions: {}", e))?;

    // Step 3: Set up progress file and run via pkexec
    let progress_file = std::env::temp_dir().join("archr-flash-progress");
    fs::write(&progress_file, "0").ok();

    emit_progress(app, 60.0, "writing");

    let stop = Arc::new(AtomicBool::new(false));
    let poll_handle = poll_flash_progress(
        app.clone(), progress_file.clone(), image_size, stop.clone(),
    );

    // Wrap pkexec inside systemd-inhibit so the screen/lid/idle locks
    // are paused for the whole flash window. Sleeping in the middle of
    // a write can corrupt the SD (kernel writes-in-flight get lost
    // when the controller resumes). If systemd-inhibit isn't available
    // (very old systemd / non-systemd init), we fall back to plain
    // pkexec; suspend is then user-responsibility.
    let has_inhibit = Command::new("which")
        .arg("systemd-inhibit").output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    diag.push_str(&format!("systemd-inhibit available: {}\n", has_inhibit));

    // Taking a block lock can itself need polkit authorization (no agent,
    // or a session polkit does not count as active): systemd-inhibit then
    // fails with "Interactive authentication required" before pkexec ever
    // runs, and the whole flash failed (#17). Probe the locks first, the
    // full set, then without shutdown, and flash without one if neither
    // is granted.
    let inhibit_what = if has_inhibit {
        ["idle:sleep:shutdown", "idle:sleep"].into_iter().find(|what| {
            Command::new("systemd-inhibit")
                .arg(format!("--what={}", what))
                .arg("--who=ArcherOS Flasher")
                .arg("--why=Writing SD card")
                .arg("--mode=block")
                .arg("true")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        })
    } else {
        None
    };
    diag.push_str(&format!("inhibit lock: {}\n", inhibit_what.unwrap_or("none")));

    let mut cmd = if let Some(what) = inhibit_what {
        let mut c = Command::new("systemd-inhibit");
        c.arg(format!("--what={}", what))
         .arg("--who=ArcherOS Flasher")
         .arg("--why=Writing SD card")
         .arg("--mode=block")
         .arg("pkexec");
        c
    } else {
        Command::new("pkexec")
    };

    // The native write helper is the app binary itself, run as the
    // `__flash-write` subcommand (see main.rs). Using our own exe means
    // it is always present next to the GUI (it IS the GUI), so there is
    // nothing extra for the bundler to ship. The script invokes it as
    // `"$HELPER" __flash-write ...`.
    let helper_path = std::env::current_exe()
        .map_err(|e| format!("cannot resolve exe path: {}", e))?;
    if !helper_path.is_file() {
        return Err(format!(
            "Native write helper not found at {}",
            helper_path.display()
        ));
    }

    // Under an AppImage, current_exe() points inside the user's FUSE
    // mount (/tmp/.mount_*), which root cannot read: FUSE denies other
    // users by default, root included. The 1.3.6 workaround staged a
    // copy of the exe in /tmp, but the exe links webkit2gtk and friends
    // that only exist inside the AppDir - outside AppRun there is no
    // LD_LIBRARY_PATH and the helper died in the dynamic linker with
    // exit 127 before reaching __flash-write (#13). Use the .AppImage
    // file itself as the helper instead: root can read the *file* (the
    // FUSE denial applies to the mount, not the image), the runtime
    // brings its own libraries, and main() dispatches __flash-write
    // before any GUI code runs. The script exports
    // APPIMAGE_EXTRACT_AND_RUN=1 so the runtime self-extracts rather
    // than FUSE-mounting under pkexec.
    let helper_path = match std::env::var_os("APPIMAGE") {
        Some(appimage) => {
            let appimage = std::path::PathBuf::from(appimage);
            if !appimage.is_file() {
                return Err(format!(
                    "APPIMAGE points to a missing file: {}",
                    appimage.display()
                ));
            }
            appimage
        }
        None => helper_path,
    };

    let child = cmd
        .arg("bash")
        .arg(&script_path)
        .arg(&image_id)
        .arg(device)
        .arg(&progress_file)
        .arg(helper_path.to_str().unwrap_or(""))
        .arg(if verify { "1" } else { "0" })
        .stdin(Stdio::from(image_stdin))
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run pkexec: {}", e))?;

    let output = child.wait_with_output()
        .map_err(|e| format!("Failed to wait for pkexec: {}", e))?;

    // The helper script narrates every stage to stderr; keep the whole
    // capture in the diagnostic log regardless of the outcome (no env
    // or secrets ever go through this channel).
    diag.push_str(&format!(
        "helper exit: {:?}\n--- helper stderr ---\n{}\n---\n",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    ));

    // Stop polling thread
    stop.store(true, Ordering::Relaxed);
    let _ = poll_handle.join();

    // Cleanup temp files. A decompressed image is owned by PreparedImage
    // and removed when it drops, on success and on every error path.
    let _ = fs::remove_file(&script_path);
    let _ = fs::remove_file(&progress_file);
    // Older builds staged a copy of the exe as /tmp/archr-flash-helper;
    // remove any leftover from a previous version.
    let _ = fs::remove_file(std::env::temp_dir().join("archr-flash-helper"));

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!("[flash] script exit code: {:?}", output.status.code());
        eprintln!("[flash] stderr: {}", stderr);
        return Err(helper_error(&stderr));
    }

    emit_progress(app, 95.0, "syncing");
    emit_progress(app, 100.0, "done");

    Ok(())
}

fn helper_error(stderr: &str) -> String {
    if stderr.contains("dismissed") || stderr.contains("Not authorized") {
        return "cancelled".into();
    }
    // Pass errors through so frontend shows the real cause.
    // The bash preamble dumps diagnostic lines before any failure
    // marker, so we search line-by-line rather than expecting
    // a clean prefix on the whole stderr buffer.
    let stderr = stderr.trim();
    for line in stderr.lines() {
        let l = line.trim();
        // Busy card: nothing was written, the user only has to close
        // whatever holds it. Checked first, it is the actionable cause.
        if let Some(rest) = l.strip_prefix("card in use:") {
            return format!("err:card_in_use {}", rest.trim());
        }
        // The native helper prints the failing operation and offset before
        // the wrapper prints its generic "dd failed: ... exit 1" line.
        if let Some(cause) = l.strip_prefix("flash error: ") {
            let key = if cause.starts_with("Verifying write failed.") {
                "verify_failed"
            } else if cause.starts_with("Error reading from storage.") || cause.starts_with("verify: ") {
                "err:verify_read"
            } else if cause.starts_with("device write at offset ") || cause.starts_with("fsync at offset ")
                || cause.starts_with("final fsync:") {
                "err:media"
            } else {
                return format!("dd error: {cause}");
            };
            return format!("{key} ({cause})");
        }
        if let Some(rest) = l.strip_prefix("dd failed:") {
            return format!("dd error: {}", rest.trim());
        }
        if let Some(rest) = l.strip_prefix("Script error at line") {
            return format!("dd error: script aborted at line{}", rest);
        }
    }
    if stderr.contains("Verification failed") {
        // Extract expected vs got hashes if the script printed them
        // so the UI can show a precise message rather than the
        // generic "flash failed" label.
        let mut detail = String::new();
        for line in stderr.lines() {
            if line.contains("expected") || line.contains("got") {
                if !detail.is_empty() { detail.push('\n'); }
                detail.push_str(line.trim());
            }
        }
        if detail.is_empty() {
            return "verify_failed".into();
        }
        return format!("verify_failed: {}", detail);
    }
    // Last-resort: include the last 4 stderr lines in the message
    // so the UI shows something actionable instead of an opaque
    // "flash failed" path. The catch-all translation in main.js
    // maps "flash failed" to the generic "write-protected?" copy,
    // which is misleading when the real cause is e.g. "no space".
    let tail: Vec<&str> = stderr.lines().rev().take(4).collect();
    let tail_str = tail.into_iter().rev().collect::<Vec<_>>().join(" | ");
    format!("Flash failed: {}", tail_str)
}

/// Install the panel overlay, the variant marker and, for soysauce, the
/// extlinux switch inside a private copy of the image, before anything
/// touches the card. Linux used to write the original image and then mount
/// the new boot partition to copy these files; with an old vfat superblock
/// still alive in the kernel, that mount reused the old FAT geometry and
/// the copies corrupted the DTBs. Patching first needs no mount at all and
/// the verify pass then covers the configuration too.
///
/// The selected image is never modified: a raw .img is copied from its
/// validated descriptor into `work_dir`; an archive was already
/// decompressed into a private temporary, which is patched in place. The
/// result is read back, MBR-validated again and handed to the helper
/// through the same read-only descriptor path as before.
pub(crate) fn stage_boot_config(
    mut image: crate::preflight::PreparedImage,
    dtbo: &Path,
    variant: &str,
    work_dir: &Path,
) -> Result<crate::preflight::PreparedImage, String> {
    use std::io::{Seek, SeekFrom};
    let dtbo_bytes = if dtbo.as_os_str().is_empty() {
        None
    } else {
        Some(fs::read(dtbo).map_err(|e| {
            format!("err:image_patch reading dtbo at {}: {}", dtbo.display(), e)
        })?)
    };

    let mut image = if image.is_private() {
        image
    } else {
        fs::create_dir_all(work_dir)
            .map_err(|e| format!("Cannot create boot-patch directory: {}", e))?;
        let mut working = tempfile::Builder::new()
            .prefix("archr-boot-")
            .suffix(".img")
            .tempfile_in(work_dir)
            .map_err(|e| format!("Cannot create private boot-patch image: {}", e))?;
        image.file.seek(SeekFrom::Start(0))
            .map_err(|e| format!("Cannot rewind image: {}", e))?;
        std::io::copy(&mut image.file, working.as_file_mut()).map_err(|e| {
            if e.raw_os_error() == Some(libc::ENOSPC) {
                format!("Not enough temp space for the boot-patch copy in {}", work_dir.display())
            } else {
                format!("Cannot copy image for boot patch: {}", e)
            }
        })?;
        crate::preflight::PreparedImage::from_temp(working)?
    };

    crate::rawwrite_unix::patch_boot_partition(&mut image.file, dtbo, variant)?;
    image.file.sync_all()
        .map_err(|e| format!("Cannot flush boot-patch image: {}", e))?;

    // Read back what the card will boot from. A mismatch here is a bug in
    // the patch step and must stop the flash, not surface on the device.
    let readback = |image: &mut File, path: &str, want: &[u8]| -> Result<(), String> {
        if crate::rawwrite_unix::read_boot_file(image, path)? != want {
            return Err(format!("err:image_patch {} differs after patching", path));
        }
        Ok(())
    };
    if let Some(bytes) = &dtbo_bytes {
        readback(&mut image.file, "overlays/mipi-panel.dtbo", bytes)?;
    }
    if crate::console::writes_variant_file(variant) {
        readback(&mut image.file, "variant", variant.as_bytes())?;
    }
    if let Some(switch) = crate::console::extlinux_switch(variant).filter(|s| s.required) {
        let want = crate::rawwrite_unix::read_boot_file(
            &mut image.file, &format!("extlinux/{}", switch.source),
        )?;
        readback(&mut image.file, "extlinux/extlinux.conf", &want)?;
    }

    image.revalidate()?;
    Ok(image)
}

#[cfg(target_os = "linux")]
const FLASH_SCRIPT: &str = r#"#!/bin/bash
set -eE
trap 'echo "Script error at line $LINENO: $BASH_COMMAND" >&2' ERR
# pkexec keeps the user's locale. Everything this script parses (the
# BLKRRPART error text) must be the untranslated C message.
export LC_ALL=C

# The image is stdin: the descriptor the GUI validated. $1 is only its
# dev:ino:size identity, rechecked by the helper. Park it on fd 3 and give
# the script /dev/null as stdin. fd 3 is closed for every command except
# the helper: the preparation runs in a { } 3<&- block, the helper gets it
# as stdin with 3<&-, and the script closes it right after the helper.
IMAGE_ID="$1"
exec 3<&0 </dev/null
if [ ! -f /dev/fd/3 ] || [ ! -r /dev/fd/3 ]; then
    echo "dd failed: source image descriptor is not a readable regular file" >&2
    exit 1
fi
DEVICE="$2"
PROGRESS_FILE="$3"
HELPER="$4"
VERIFY="$5"   # "1" = run the SHA-256 verify pass, "0" = skip it
# The panel overlay, variant and extlinux switch are already inside the
# image (stage_boot_config). This script never mounts the card.

{
# Up-front diagnostics. When the script aborts later for any reason,
# this preamble lets the maintainer correlate "what was the input?"
# without depending on the UI capturing the full stderr stream.
echo "=== flash.sh start $(date -u +%FT%TZ) ===" >&2
echo "  IMAGE   = $IMAGE_ID (stdin)" >&2
echo "  DEVICE  = $DEVICE" >&2
echo "  HELPER  = $HELPER" >&2

if [ ! -b "$DEVICE" ]; then
    echo "dd failed: target $DEVICE is not a block device" >&2
    exit 1
fi
if [ ! -x "$HELPER" ]; then
    echo "dd failed: native write helper missing or not executable at $HELPER" >&2
    exit 1
fi
echo "  DEVICE size = $(blockdev --getsize64 "$DEVICE" 2>/dev/null || echo unknown) bytes" >&2

# Recreate progress file as root (fs.protected_regular=2 on Ubuntu blocks
# root from writing to user-owned files in /tmp via O_CREAT)
rm -f "$PROGRESS_FILE"
echo "0" > "$PROGRESS_FILE"
chmod 666 "$PROGRESS_FILE"

# Suspend udisks2 for the entire flash. Without this, the desktop
# automount kicks in after `dd` finishes (or after `partprobe` later),
# mounts the freshly-written ext4 partitions, and the kernel updates
# inode mtime/atime + replays the journal, which invalidates every
# metadata_csum baked into the image. The R36S initramfs e2fsck then
# rejects the rootfs as "Filesystem corruption has been detected!"
# even though the dd write was byte-perfect. We verified this in
# 20260514: same image, with udisks2 stopped the SD's partition MD5s
# match the .img bit-for-bit; with udisks2 running they diverge in a
# 256-byte pattern that exactly tracks ext4 inode boundaries.
#
# `systemctl stop` is asynchronous by default, so we poll until the
# service actually reports inactive. Without the wait the dd race
# against the dying udisks2 was the most common cause of intermittent
# corruption on otherwise byte-perfect writes.
UDISKS2_WAS_ACTIVE=0
if systemctl is-active --quiet udisks2.service 2>/dev/null; then
    UDISKS2_WAS_ACTIVE=1
    # Mask the service first. `systemctl stop` alone is not enough on
    # systems where another process (a DBus client, a udev rule, an
    # auto-mount agent) bus-activates udisks2 again seconds later.
    # `mask` symlinks the unit to /dev/null, which blocks every form
    # of (re)activation until we unmask. This is the only reliable
    # way to keep the daemon down during a write.
    systemctl mask udisks2.service 2>/dev/null || true
    systemctl stop udisks2.service 2>/dev/null || true
    # Poll up to 10 s for the stop job to complete.
    for _wait in 1 2 3 4 5 6 7 8 9 10; do
        if ! systemctl is-active --quiet udisks2.service 2>/dev/null; then
            break
        fi
        sleep 1
    done
    # If it is somehow still alive, SIGKILL the process itself. With
    # the unit masked nothing can restart it.
    if systemctl is-active --quiet udisks2.service 2>/dev/null; then
        pkill -9 -x udisksd 2>/dev/null || true
        sleep 1
    fi
fi
restore_udisks2() {
    if [ "$UDISKS2_WAS_ACTIVE" -eq 1 ]; then
        systemctl unmask udisks2.service 2>/dev/null || true
        systemctl start udisks2.service 2>/dev/null || true
    fi
}
trap restore_udisks2 EXIT

# Release every partition of this device, or refuse to write. Never use
# umount -l (MNT_DETACH) or umount -f: a detached vfat stays alive in the
# kernel while something holds it, and the later mount of the new boot
# partition reused that old superblock, old FAT geometry included. Files
# written through it landed on top of the DTBs. A partition that does not
# let go aborts the flash before a single byte reaches the card.
release_card() {
    local part tries busy=()
    for part in "${DEVICE}"*; do
        [ -b "$part" ] || continue
        tries=0
        while findmnt -rn -S "$part" >/dev/null 2>&1; do
            if [ "$tries" -ge 3 ]; then
                busy+=("$part")
                break
            fi
            # Ask the desktop session first, then a plain umount.
            udisksctl unmount -b "$part" --no-user-interaction >/dev/null 2>&1 || true
            umount "$part" 2>/dev/null || sleep 1
            tries=$((tries + 1))
        done
    done
    if [ "${#busy[@]}" -gt 0 ]; then
        echo "card in use: ${busy[*]} still mounted (EBUSY)" >&2
        return 1
    fi
    # No mountpoint left. A superblock detached earlier, or any other open
    # holder, still makes the kernel refuse to re-read the partition table.
    # Only EBUSY aborts: a reader that rejects BLKRRPART for another reason
    # says nothing about holders. blockdev exits 1 for every errno, so the
    # decision rests on the C-locale strerror text of EBUSY.
    local err
    for tries in 1 2 3; do
        err=$(LC_ALL=C blockdev --rereadpt "$DEVICE" 2>&1) && return 0
        case "$err" in
            *"Device or resource busy"*) sleep 1 ;;
            *) echo "  rereadpt: $err (ignored)" >&2; return 0 ;;
        esac
    done
    echo "card in use: $DEVICE is held open (BLKRRPART: $err)" >&2
    return 1
}

if ! release_card; then
    exit 1
fi
sleep 2

# Flush kernel buffers (do NOT wipefs or write garbage to the device
# before the real dd: every byte written before the image is bytes the
# image has to overwrite, and on cheap SD controllers the in-flight
# writes from those pre-passes were producing a deterministic post-dd
# hash mismatch even when the image dd itself completed cleanly).
blockdev --flushbufs "$DEVICE" 2>/dev/null || true

# Tiny pause for udev events from the unmounts above to settle. We
# deliberately do NOT zero the first/last MB any more: the image
# writes through the same byte range, and the pre-passes were
# implicated in the deterministic-mismatch corruption pattern. macOS keeps
# its existing signature wipe in rawwrite_unix.rs; importing that pre-pass
# here would undo the Linux controller-corruption workaround above.
sleep 1
blockdev --flushbufs "$DEVICE" 2>/dev/null || true

# The boot configuration was patched into the private image before this
# script ran, as on macOS, so verification covers it and no mount follows.
# No destructive speed probe: it adds another write to the same cheap SD
# controllers implicated above. The current Windows/macOS writers also have
# no speed pre-pass. Do not emit a synthetic speed_ok result with zero MB/s.
echo "STAGE:writing" > "$PROGRESS_FILE"
} 3<&-

# === WRITE + VERIFY (native helper) ===
# The previous version invoked `dd if=$IMAGE of=$DEVICE oflag=dsync
# conv=fsync` inline. oflag=dsync forced a per-chunk sync, which we
# needed back when udisks2 was racing the write; with systemctl-mask
# udisks2 above, the race is gone and the per-chunk sync is just
# burning throughput. We now spawn the archr-flash-write helper which
# does pwrite() in 4 MiB chunks (O_DIRECT when supported), a periodic
# fsync every 64 MiB to bound the dirty-page backlog, then streams
# the SD content through SHA-256 for in-process verification. The
# helper publishes live byte counts to PROGRESS_FILE for the writing
# bar and "STAGE:verifying:NN" for the verify bar; the existing Rust
# poller already speaks both.
HELPER_ARGS=()
if [ "$VERIFY" = "0" ]; then
    HELPER_ARGS+=("--no-verify")
fi
# When HELPER is the .AppImage itself, make its runtime self-extract
# instead of FUSE-mounting: pkexec runs us as root with a sanitized
# environment and FUSE may be unavailable or denied there. Harmless
# for a plain binary helper (.deb/.rpm installs), which ignores it.
export APPIMAGE_EXTRACT_AND_RUN=1
HELPER_RC=0
"$HELPER" __flash-write "${HELPER_ARGS[@]}" "$IMAGE_ID" "$DEVICE" "$PROGRESS_FILE" <&3 3<&- || HELPER_RC=$?
exec 3<&-

if [ "$HELPER_RC" -ne 0 ]; then
    # "dd failed:" prefix kept for the Rust matcher in flash.rs.
    echo "dd failed: archr-flash-write exit $HELPER_RC" >&2
    exit 1
fi

# Belt-and-suspenders: extra global sync after the helper. The helper
# already fsynced its own fd, but this catches any other dirty pages
# the kernel was holding for this device under different fds.
sync

# archr-flash-write already streamed the device through SHA-256 and
# aborted with non-zero exit if the hash differed from the image. No
# second verify here.

# Let the kernel see the new partition table. Nothing is mounted: the
# boot partition was configured inside the image before the write.
partprobe "$DEVICE" 2>/dev/null || true

echo "STAGE:done" > "$PROGRESS_FILE"

# Eject the device
eject "$DEVICE" 2>/dev/null || true
"#;

#[cfg(test)]
#[path = "flash_linux_tests.rs"]
mod tests;
