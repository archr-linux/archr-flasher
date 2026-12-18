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
        let name = match self {
            Self::Cbw => "CBW",
            Self::Data => "DATA",
            Self::Csw => "CSW",
        };
        failure(name, errno)
    }
}

fn failure(phase: &str, errno: i32) -> String {
    let kind = match errno {
        libc::ETIMEDOUT => "usbTimeout",
        libc::ENODEV => "detached",
        _ => "usbTransfer",
    };
    format!("{kind}:{phase}:{errno}")
}

fn last_errno() -> i32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(libc::EIO)
}

// Mirrors usbdevfs_ctrltransfer in the NDK linux/usbdevice_fs.h.
#[repr(C)]
struct Control {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout: u32,
    data: *mut u8,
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
    interface: u8,
    #[serde(rename = "singleInterface")]
    single_interface: bool,
    input: u8,
    output: u8,
}

impl Connection {
    // Synchronous USB calls on the blocking worker only. Do not retry a
    // partial transfer, reopen by pathname, or change readers mid-command.
    fn transfer(&self, phase: Phase, ep: u8, data: *mut u8, len: usize) -> Result<usize, String> {
        if self.fd < 0 || !(129..=143).contains(&self.input) || !(1..=15).contains(&self.output) {
            return Err("phase:ENDPOINT".into());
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
            return Err(phase.failure(last_errno()));
        }
        Ok(n as usize)
    }
}
impl Bulk for Connection {
    fn send(&mut self, phase: Phase, data: &[u8]) -> Result<(), String> {
        for chunk in data.chunks(16384) {
            let sent = self.transfer(phase, self.output, chunk.as_ptr().cast_mut(), chunk.len())?;
            if sent != chunk.len() {
                return Err(if phase == Phase::Cbw {
                    "phase:CBW_SHORT"
                } else {
                    "phase:OUT_SHORT"
                }
                .into());
            }
        }
        Ok(())
    }
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<usize, String> {
        let mut total = 0;
        for chunk in data.chunks_mut(16384) {
            let n = self.transfer(phase, self.input, chunk.as_mut_ptr(), chunk.len())?;
            total += n;
            if n < chunk.len() {
                break;
            }
        }
        Ok(total)
    }

    fn reset_device(&mut self) -> Result<(), String> {
        // A device-wide reset would also affect unrelated interfaces.
        if self.single_interface {
            // SAFETY: USBDEVFS_RESET takes no payload and uses the claimed fd.
            let rc =
                unsafe { libc::ioctl(self.fd, libc::_IO(b'U' as u32, 20), std::ptr::null::<u8>()) };
            if rc == 0 {
                return Ok(());
            }
            match last_errno() {
                libc::EPERM | libc::EACCES | libc::ENOTTY | libc::EOPNOTSUPP | libc::EINVAL => (),
                errno => return Err(failure("RESET", errno)),
            }
        }
        self.reset_recovery()
    }

    fn reset_recovery(&mut self) -> Result<(), String> {
        // USB Mass Storage BOT 5.3.4. Reset only the claimed interface,
        // then clear the endpoint halts in Bulk-In, Bulk-Out order.
        let mut control = Control {
            request_type: 0x21,
            request: 0xff,
            value: 0,
            index: self.interface.into(),
            length: 0,
            timeout: 5000,
            data: std::ptr::null_mut(),
        };
        // SAFETY: the claimed descriptor remains open. No control data payload.
        let rc = unsafe {
            libc::ioctl(
                self.fd,
                libc::_IOWR::<Control>(b'U' as u32, 0),
                &mut control,
            )
        };
        if rc < 0 {
            return Err(failure("RESET", last_errno()));
        }
        for (name, ep) in [("CLEAR_IN", self.input), ("CLEAR_OUT", self.output)] {
            let address = u32::from(ep);
            // SAFETY: USBDEVFS_CLEAR_HALT takes a pointer to an unsigned int.
            let rc = unsafe { libc::ioctl(self.fd, libc::_IOR::<u32>(b'U' as u32, 21), &address) };
            if rc < 0 {
                return Err(failure(name, last_errno()));
            }
        }
        Ok(())
    }

    fn retry_wait(&mut self, ms: u64) -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        #[cfg(target_os = "android")]
        super::android::poll()?;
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
            interface: 3,
            single_interface: true,
            input: 129,
            output: 1,
        };
        assert_eq!(
            connection.receive(Phase::Csw, &mut [0; 13]).unwrap_err(),
            format!("usbTransfer:CSW:{}", libc::ENOTTY)
        );
    }
}
