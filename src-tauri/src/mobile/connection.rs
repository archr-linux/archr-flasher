// SPDX-License-Identifier: GPL-3.0-or-later
use super::usb::Bulk;

// Android NDK linux/usbdevice_fs.h: USBDEVFS_BULK = _IOWR('U', 2, ...).
#[repr(C)]
struct Transfer {
    endpoint: u32,
    length: u32,
    timeout: u32,
    data: *mut u8,
}

#[derive(serde::Deserialize)]
pub(super) struct Connection {
    fd: i32,
    input: u8,
    output: u8,
}

impl Connection {
    // Synchronous USB calls on the blocking worker only. Do not retry a
    // partial transfer, reopen by pathname, or change readers mid-command.
    fn transfer(&self, ep: u8, data: *mut u8, len: usize) -> Result<(), String> {
        if self.fd < 0 || !(129..=143).contains(&self.input) || !(1..=15).contains(&self.output) {
            return Err("detached".into());
        }
        let mut request = Transfer {
            endpoint: ep.into(),
            length: len as u32,
            timeout: 5000,
            data,
        };
        // SAFETY: ReaderPlugin owns the claimed descriptor until end().
        // Each buffer is live until this synchronous call returns. The OUT
        // endpoint only reads and IN always gets an exclusive mutable slice.
        let n = unsafe {
            libc::ioctl(
                self.fd,
                libc::_IOWR::<Transfer>(b'U' as u32, 2),
                &mut request,
            )
        };
        if n != len as i32 {
            return Err("detached".into());
        }
        Ok(())
    }
}
impl Bulk for Connection {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        for chunk in data.chunks(16384) {
            self.transfer(self.output, chunk.as_ptr().cast_mut(), chunk.len())?;
        }
        Ok(())
    }
    fn receive(&mut self, data: &mut [u8]) -> Result<(), String> {
        for chunk in data.chunks_mut(16384) {
            self.transfer(self.input, chunk.as_mut_ptr(), chunk.len())?;
        }
        Ok(())
    }
}
