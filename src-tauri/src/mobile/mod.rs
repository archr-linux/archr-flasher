// SPDX-License-Identifier: GPL-3.0-or-later
#[cfg(test)]
mod tests;

fn space(free: u64, download: u64, staging: u64) -> Result<(), String> {
    match download.checked_add(staging) {
        Some(bytes) if bytes <= free => Ok(()),
        _ => Err("space".into()),
    }
}

fn append_range(status: u16, header: Option<&str>, offset: u64, size: u64, same: bool) -> bool {
    same && status == 206
        && offset > 0
        && offset < size
        && header == Some(format!("bytes {offset}-{}/{size}", size - 1).as_str())
}

use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
};
#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Checkpoint {
    card: String,
    source: String,
    done: u64,
}
use crate::{boot, console, preflight};
use std::io::{self, Write};

const CHUNK: usize = 1024 * 1024;
fn io_error(e: io::Error) -> String {
    e.to_string()
}

// Matching device names alone cannot distinguish two cards in the same slot.
fn resume(
    card: &mut (impl Read + Seek),
    incoming: &mut impl Read,
    checkpoint: &Checkpoint,
    id: &str,
    source: &str,
    size: u64,
) -> Result<(), String> {
    if checkpoint.card != id
        || checkpoint.source != source
        || checkpoint.done > size
        || checkpoint.done % 512 != 0
    {
        return Err("changed".into());
    }
    card.rewind().map_err(io_error)?;
    let mut expected = vec![0; CHUNK];
    let mut actual = vec![0; CHUNK];
    let mut left = checkpoint.done;
    while left > 0 {
        let n = left.min(CHUNK as u64) as usize;
        incoming.read_exact(&mut expected[..n]).map_err(io_error)?;
        card.read_exact(&mut actual[..n]).map_err(io_error)?;
        if actual[..n] != expected[..n] {
            return Err("changed".into());
        }
        left -= n as u64;
    }
    Ok(())
}

// FAT creation timestamps are part of the bytes compared during resume.
// A constant build epoch keeps the staged prefix reproducible on every run.
#[derive(Debug)]
struct ImageClock;
impl fatfs::TimeProvider for ImageClock {
    fn get_current_date(&self) -> fatfs::Date {
        fatfs::Date {
            year: 2026,
            month: 1,
            day: 1,
        }
    }
    fn get_current_date_time(&self) -> fatfs::DateTime {
        fatfs::DateTime {
            date: self.get_current_date(),
            time: fatfs::Time {
                hour: 0,
                min: 0,
                sec: 0,
                millis: 0,
            },
        }
    }
}
fn image_options() -> fatfs::FsOptions {
    fatfs::FsOptions::new().time_provider(&ImageClock)
}

struct Prepared {
    size: u64,
    boot: tempfile::NamedTempFile,
    source: File,
    encoding: String,
}

fn decoder<'a>(file: &'a mut File, ext: &str) -> Result<Box<dyn Read + 'a>, String> {
    file.rewind().map_err(io_error)?;
    Ok(match ext {
        "gz" => Box::new(flate2::read::MultiGzDecoder::new(file)),
        "xz" => Box::new(xz2::read::XzDecoder::new_multi_decoder(file)),
        "img" => Box::new(file),
        _ => return Err("invalid".into()),
    })
}

impl Prepared {
    fn stream(&mut self) -> Result<impl Read + '_, String> {
        let n = self.boot.as_file().metadata().map_err(io_error)?.len();
        self.boot.rewind().map_err(io_error)?;
        let mut tail = decoder(&mut self.source, &self.encoding)?;
        if io::copy(&mut tail.by_ref().take(n), &mut io::sink()).map_err(io_error)? != n {
            return Err("invalid".into());
        }
        Ok(self.boot.as_file().chain(tail))
    }
}

fn check_overlay(path: &Path) -> Result<(), String> {
    let mut file = File::open(path).map_err(io_error)?;
    let len = file.metadata().map_err(io_error)?.len();
    if !(56..=4 * 1024 * 1024).contains(&len) {
        return Err("overlay".into());
    }
    let mut data = vec![0; len as usize];
    file.read_exact(&mut data).map_err(|_| "overlay")?;
    let word = |n: usize| u32::from_be_bytes(data[n..n + 4].try_into().unwrap()) as u64;
    let (used, start, strings, end) = (word(4), word(8), word(12), word(8) + word(36));
    // v17 header and structure bounds. A stock DTB has the same magic,
    // but lacks an overlay node in its structure block.
    if word(0) != 0xd00dfeed
        || word(20) < 17
        || used > len
        || start < 56
        || end > used
        || strings < end
        || strings + word(32) > used
    {
        return Err("overlay".into());
    }
    let tree = &data[start as usize..end as usize];
    let node = b"\0\0\0\x01__overlay__\0";
    if !tree.ends_with(&9u32.to_be_bytes()) || !tree.windows(node.len()).any(|w| w == node) {
        return Err("overlay".into());
    }
    Ok(())
}

// First pass drains the decoder (CRC, exact length and MBR) before returning
// anything writable. Stage only through the end of partition 1 on disk.
fn prepare(
    path: &Path,
    overlay: &Path,
    variant: &str,
    capacity: u64,
    free: u64,
    poll: impl Fn() -> Result<(), String>,
) -> Result<Prepared, String> {
    console::check_flash_request(variant, overlay.to_str().unwrap_or(""))?;
    if !overlay.as_os_str().is_empty() {
        check_overlay(overlay)?;
    }
    let mut source = File::open(path).map_err(io_error)?;
    let encoding = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut input = decoder(&mut source, &encoding)?;
    let mut mbr = [0; 512];
    input.read_exact(&mut mbr).map_err(|_| "invalid")?;
    let sector = |i| u32::from_le_bytes(mbr[i..i + 4].try_into().unwrap()) as u64;
    let end = (sector(454) + sector(458)) * 512;
    if end < 512 || end > capacity || end > 1024 * 1024 * 1024 {
        return Err("invalid".into());
    }
    space(free, 0, end)?;
    let mut boot =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("invalid")?).map_err(io_error)?;
    boot.write_all(&mbr).map_err(io_error)?;
    let mut size = 512u64;
    let mut buf = vec![0; CHUNK];
    loop {
        poll()?;
        let n = input.read(&mut buf).map_err(|_| "invalid")?;
        if n == 0 {
            break;
        }
        if size < end {
            boot.write_all(&buf[..n.min((end - size) as usize)])
                .map_err(io_error)?;
        }
        size += n as u64;
        if size > capacity {
            return Err("capacity".into());
        }
    }
    drop(input);
    preflight::validate_layout(&mbr, size).map_err(|_| "invalid")?;
    preflight::validate_capacity(size, Some(capacity), 512)?;
    boot::configure(boot.as_file_mut(), overlay, Some(variant), image_options())?;
    Ok(Prepared {
        size,
        boot,
        source,
        encoding,
    })
}

// The backend owns durability. Tests can inject short reads, corruption
// or detach errors without a USB device or filesystem mount.
trait BlockTarget: Read + Write + Seek {
    fn sync_chunk(&mut self) -> io::Result<()>;
}
impl BlockTarget for File {
    fn sync_chunk(&mut self) -> io::Result<()> {
        self.sync_data()
    }
}

// A checkpoint is published only after a durable chunk. Verification is a
// separate read pass over the whole output, including the resumed portion.
fn copy_verified(
    card: &mut impl BlockTarget,
    stream: &mut impl Read,
    size: u64,
    cp: &mut Checkpoint,
    verify: bool,
    mut progress: impl FnMut(u8, u64) -> Result<(), String>,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let mut buffer = vec![0; CHUNK];
    let mut digest = Sha256::new();
    card.rewind().map_err(io_error)?;
    if verify {
        io::copy(&mut card.take(cp.done), &mut digest).map_err(io_error)?;
    }
    card.seek(io::SeekFrom::Start(cp.done)).map_err(io_error)?;
    while cp.done < size {
        let n = (size - cp.done).min(CHUNK as u64) as usize;
        stream.read_exact(&mut buffer[..n]).map_err(io_error)?;
        card.write_all(&buffer[..n]).map_err(io_error)?;
        if verify {
            digest.update(&buffer[..n]);
        }
        card.sync_chunk().map_err(io_error)?;
        cp.done += n as u64;
        progress(2, cp.done)?;
    }
    if verify {
        card.rewind().map_err(io_error)?;
        let mut readback = Sha256::new();
        let mut count = 0;
        while count < size {
            let n = (size - count).min(CHUNK as u64) as usize;
            card.read_exact(&mut buffer[..n]).map_err(io_error)?;
            readback.update(&buffer[..n]);
            count += n as u64;
            progress(3, count)?;
        }
        if digest.finalize() != readback.finalize() {
            return Err("verify".into());
        }
    }
    Ok(())
}

fn change_panel(card: &mut File, panel: &Path) -> Result<(), String> {
    check_overlay(panel)?;
    preflight::validate_image_file(card)?;
    boot::read_boot_file(card, "extlinux/extlinux.conf")?;
    boot::patch_panel(card, panel)?;
    card.sync_all().map_err(io_error)?;
    if boot::read_boot_file(card, "overlays/mipi-panel.dtbo")?
        != std::fs::read(panel).map_err(io_error)?
    {
        return Err("verify".into());
    }
    Ok(())
}
#[cfg(target_os = "android")]
pub(crate) mod android;

mod usb;
#[cfg(test)]
mod usb_tests;

#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
mod connection;
