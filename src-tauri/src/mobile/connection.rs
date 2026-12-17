// SPDX-License-Identifier: GPL-3.0-or-later
use super::usb::{Bulk, Phase};

impl Phase {
    // Per ioctl. A card can stall during a write or before returning
    // status, including the response to SYNCHRONIZE CACHE.
    fn timeout_ms(self) -> u32 {
        match self {
            Self::Cbw => 5_000,
            Self::Data | Self::Csw => 30_000,
        }
    }

    fn failure(self, errno: i32) -> String {
        let kind = match errno {
            libc::ETIMEDOUT => "usbTimeout",
            libc::ENODEV => "detached",
            _ => "usbTransfer",
        };
        let phase = match self {
            Self::Cbw => "CBW",
            Self::Data => "DATA",
            Self::Csw => "CSW",
        };
        format!("{kind}:{phase}:{errno}")
    }
}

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
    fn transfer(&self, phase: Phase, ep: u8, data: *mut u8, len: usize) -> Result<(), String> {
        if self.fd < 0 || !(129..=143).contains(&self.input) || !(1..=15).contains(&self.output) {
            return Err("detached".into());
        }
        let mut request = Transfer {
            endpoint: ep.into(),
            length: len as u32,
            timeout: phase.timeout_ms(),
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
        if n < 0 {
            let error = std::io::Error::last_os_error();
            return Err(phase.failure(error.raw_os_error().unwrap_or(libc::EIO)));
        }
        // A successful but short ioctl has no meaningful errno.
        if n != len as i32 {
            return Err("usbTransfer".into());
        }
        Ok(())
    }
}
impl Bulk for Connection {
    fn send(&mut self, phase: Phase, data: &[u8]) -> Result<(), String> {
        for chunk in data.chunks(16384) {
            self.transfer(phase, self.output, chunk.as_ptr().cast_mut(), chunk.len())?;
        }
        Ok(())
    }
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<(), String> {
        for chunk in data.chunks_mut(16384) {
            self.transfer(phase, self.input, chunk.as_mut_ptr(), chunk.len())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    #[test]
    fn usb_bulk_allows_slow_data_and_status() {
        assert_eq!(Phase::Cbw.timeout_ms(), 5_000);
        assert_eq!(Phase::Data.timeout_ms(), 30_000);
        assert_eq!(Phase::Csw.timeout_ms(), 30_000);
    }

    #[test]
    fn usb_bulk_reports_phase_and_errno() {
        assert_eq!(Phase::Csw.failure(libc::ETIMEDOUT), "usbTimeout:CSW:110");
        assert_eq!(Phase::Data.failure(libc::ENODEV), "detached:DATA:19");
        assert_eq!(Phase::Data.failure(libc::EIO), "usbTransfer:DATA:5");
        let file = std::fs::File::open("/dev/null").unwrap();
        let mut connection = Connection {
            fd: file.as_raw_fd(),
            input: 129,
            output: 1,
        };
        assert_eq!(
            connection.receive(Phase::Csw, &mut [0; 13]).unwrap_err(),
            format!("usbTransfer:CSW:{}", libc::ENOTTY)
        );
    }
}
