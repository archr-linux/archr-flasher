// SPDX-License-Identifier: GPL-2.0-or-later
//! Check required boot files before Windows acquires the target for writing.
//! PowerShell still installs them after verifying the unmodified image.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

// fatfs expects a writable stream even for read-only operations and may
// try to update volume metadata on drop. Never change the source image.
struct ReadOnly<'a>(&'a mut File);
impl Read for ReadOnly<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}
impl Seek for ReadOnly<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}
impl Write for ReadOnly<'_> {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn check(image: &mut File, model: &str) -> Result<(), String> {
    let Some(switch) = crate::console::extlinux_switch(model).filter(|s| s.required) else {
        return Ok(());
    };
    let config = format!("extlinux/{}", switch.source);
    let result = inspect(image, model, &config);
    image
        .rewind()
        .map_err(|e| format!("Cannot rewind image: {e}"))?;
    result.map_err(|e| format!("err:image_no_board_config {config} ({e})"))
}

fn inspect(image: &mut File, model: &str, config: &str) -> Result<(), String> {
    crate::preflight::validate_image_file(image)?;
    let mut mbr = [0; 512];
    image.read_exact(&mut mbr).map_err(|e| e.to_string())?;
    let start = u32::from_le_bytes(mbr[454..458].try_into().unwrap()) as u64 * 512;
    let size = u32::from_le_bytes(mbr[458..462].try_into().unwrap()) as u64 * 512;
    let slice = fscommon::StreamSlice::new(ReadOnly(image), start, start + size)
        .map_err(|e| e.to_string())?;
    let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).map_err(|e| e.to_string())?;
    let root = fs.root_dir();
    // Mirror the Windows copy-if-missing rule. Never silently replace an
    // unreadable or invalid image file with a bundled one.
    let load = |path: &str, limit: u64| -> Result<Vec<u8>, String> {
        match root.open_file(path) {
            Ok(f) => {
                let mut bytes = Vec::new();
                f.take(limit + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("{path}: {e}"))?;
                if bytes.len() as u64 > limit {
                    return Err(format!("{path} too large"));
                }
                Ok(bytes)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                crate::console::bundled_boot_files(model)
                    .iter()
                    .find(|file| file.path.eq_ignore_ascii_case(path))
                    .map(|file| file.bytes.to_vec())
                    .ok_or_else(|| format!("missing {path}"))
            }
            Err(e) => Err(format!("{path}: {e}")),
        }
    };
    let bytes = load(config, 64 * 1024)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "invalid extlinux encoding")?;
    let mut found = false;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        if !key.eq_ignore_ascii_case("FDT") && !key.eq_ignore_ascii_case("DEVICETREE") {
            continue;
        }
        let path = words
            .next()
            .ok_or("missing FDT path")?
            .trim_start_matches('/');
        if !path.to_ascii_lowercase().ends_with(".dtb")
            || path.contains('\\')
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err("invalid FDT path".into());
        }
        let dtb = load(path, 4 * 1024 * 1024)?;
        if dtb.len() < 40
            || !dtb.starts_with(&0xd00dfeedu32.to_be_bytes())
            || !(40..=dtb.len())
                .contains(&(u32::from_be_bytes(dtb[4..8].try_into().unwrap()) as usize))
        {
            return Err(format!("invalid DTB header in {path}"));
        }
        found = true;
    }
    if !found {
        return Err("no FDT directive".into());
    }
    Ok(())
}
