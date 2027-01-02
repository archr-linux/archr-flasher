// SPDX-License-Identifier: GPL-2.0-or-later
//! Unbuffered Windows writes. The policy runs against a fake disk on Linux too.

const ERROR_NOT_READY: u32 = 21;
const ERROR_CRC: u32 = 23;
const MAX_RETRIES: u8 = 2;
pub(crate) const ALIGNMENT: usize = 4096;

pub(crate) fn failure(op: &str, code: u32, offset: u64) -> String {
    let key = match code {
        5 | 32 => "device_busy",
        19 => "write_protected",
        _ => "media",
    };
    format!("err:{key} ({op} win {code}, offset {offset})")
}

/// Windows' "Controlled folder access" refuses an unknown program's writes to
/// a disk's first sectors with the code of a busy card. `mode` is its
/// EnableControlledFolderAccess: 1 blocks, 3 blocks only disk writes; the
/// others (off, audits) refuse nothing.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn explain(error: String, mode: Option<u32>) -> String {
    if matches!(mode, Some(1 | 3)) && error.starts_with("err:device_busy (write win 5,") {
        return error.replacen("device_busy", "folder_protection", 1);
    }
    error
}

pub(crate) trait Disk {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, u32>;
    fn seek(&mut self, offset: u64) -> Result<(), u32>;
    fn media_count(&self) -> Option<u32>;
    fn flush(&mut self) -> Result<(), u32>;
    fn retry(&mut self, offset: u64, error: u32, attempt: u8);
}

pub(crate) struct Session {
    initial: Option<u32>,
    pub retries: u8,
}

impl Session {
    pub fn new(disk: &impl Disk) -> Self {
        Self {
            initial: disk.media_count(),
            retries: 0,
        }
    }
    // Do not publish the partition table after a failed data flush.
    pub fn finish(
        &mut self,
        disk: &mut impl Disk,
        written: u64,
        head: &[u8],
    ) -> Result<(), String> {
        disk.flush().map_err(|e| failure("flush", e, written))?;
        disk.seek(0).map_err(|e| failure("header seek", e, 0))?;
        self.chunk(disk, 0, head)?;
        disk.flush().map_err(|e| failure("flush", e, 0))
    }

    pub fn chunk(&mut self, disk: &mut impl Disk, offset: u64, data: &[u8]) -> Result<(), String> {
        let mut done = 0;
        while done < data.len() {
            let at = offset + done as u64;
            match disk.write(&data[done..]) {
                Ok(n) if n > 0 && n <= data.len() - done && n.is_multiple_of(ALIGNMENT) => {
                    done += n
                }
                Ok(n) => return Err(format!("err:media (invalid write count {n}, offset {at})")),
                Err(code @ (ERROR_CRC | ERROR_NOT_READY))
                    if self.retries < MAX_RETRIES && self.initial.is_some() =>
                {
                    // Keep the same open handle and volume locks. Never reopen
                    // by physical drive number after a device disappears.
                    self.retries += 1;
                    disk.retry(at, code, self.retries);
                    if disk.media_count() != self.initial {
                        return Err(format!(
                            "err:media (write win {code}, offset {at}, media changed or unavailable)"
                        ));
                    }
                    disk.seek(at).map_err(|e| failure("retry seek", e, at))?;
                }
                Err(code) => return Err(failure("write", code, at)),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    struct Fake {
        replies: VecDeque<Result<usize, u32>>,
        position: u64,
        count: Option<u32>,
        after: Option<u32>,
        calls: Vec<(u64, usize, u8)>,
        seeks: Vec<u64>,
        fail_seek: bool,
        flushes: VecDeque<Result<(), u32>>,
    }
    impl Fake {
        fn new(replies: Vec<Result<usize, u32>>) -> Self {
            Self {
                replies: replies.into(),
                position: 8192,
                count: Some(2),
                after: Some(2),
                calls: vec![],
                seeks: vec![],
                fail_seek: false,
                flushes: VecDeque::new(),
            }
        }
    }
    impl Disk for Fake {
        fn write(&mut self, bytes: &[u8]) -> Result<usize, u32> {
            self.calls.push((self.position, bytes.len(), bytes[0]));
            let r = self.replies.pop_front().unwrap();
            self.position += r.unwrap_or(512) as u64; // a failed call can leave an uncertain pointer
            r
        }
        fn seek(&mut self, offset: u64) -> Result<(), u32> {
            self.seeks.push(offset);
            if self.fail_seek {
                return Err(5);
            }
            self.position = offset;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), u32> {
            self.flushes.pop_front().unwrap()
        }
        fn media_count(&self) -> Option<u32> {
            self.count
        }
        fn retry(&mut self, _: u64, _: u32, _: u8) {
            self.count = self.after
        }
    }

    #[test]
    fn both_flush_failures_are_fatal_and_data_flush_precedes_header() {
        for (flushes, expected_writes) in [(vec![Err(23)], 0), (vec![Ok(()), Err(21)], 1)] {
            let mut disk = Fake::new(vec![Ok(4096)]);
            disk.flushes = flushes.into();
            let error = Session::new(&disk)
                .finish(&mut disk, 8192, &[1; 4096])
                .unwrap_err();
            assert!(error.contains("flush win"));
            assert_eq!(disk.calls.len(), expected_writes);
        }
    }

    #[test]
    fn retries_only_unwritten_aligned_suffix_at_the_same_offset() {
        let mut disk = Fake::new(vec![Ok(4096), Err(23), Err(21), Ok(4096)]);
        let mut data = [1; 8192];
        data[4096..].fill(7);
        let mut s = Session::new(&disk);
        s.chunk(&mut disk, 8192, &data).unwrap();
        assert_eq!(s.retries, 2);
        assert_eq!(disk.seeks, [12288, 12288]);
        assert_eq!(
            disk.calls,
            [
                (8192, 8192, 1),
                (12288, 4096, 7),
                (12288, 4096, 7),
                (12288, 4096, 7)
            ]
        );
    }

    #[test]
    fn retry_budget_is_shared_with_the_final_header() {
        let mut disk = Fake::new(vec![Err(23), Ok(4096), Err(21), Err(21)]);
        let mut s = Session::new(&disk);
        s.chunk(&mut disk, 8192, &[7; 4096]).unwrap();
        disk.position = 0;
        let e = s.chunk(&mut disk, 0, &[9; 4096]).unwrap_err();
        assert!(e.contains("win 21") && e.contains("offset 0"), "{e}");
        assert_eq!(disk.seeks, [8192, 0]);
        assert_eq!(s.retries, 2);
    }

    #[test]
    fn no_replay_after_media_change_unknown_counter_or_seek_failure() {
        for (initial, after, fail_seek) in [
            (None, None, false),
            (Some(2), None, false),
            (Some(2), Some(3), false),
            (Some(2), Some(2), true),
        ] {
            let mut disk = Fake::new(vec![Err(21)]);
            disk.count = initial;
            disk.after = after;
            disk.fail_seek = fail_seek;
            assert!(
                Session::new(&disk)
                    .chunk(&mut disk, 8192, &[0; 4096])
                    .is_err()
            );
            assert_eq!(disk.calls.len(), 1);
            assert_eq!(disk.seeks.len(), usize::from(fail_seek));
        }
    }

    #[test]
    fn a_write_windows_ransomware_protection_refused_says_so() {
        let refused = failure("write", 5, 0);
        for mode in [1, 3] {
            assert_eq!(
                explain(refused.clone(), Some(mode)),
                "err:folder_protection (write win 5, offset 0)"
            );
        }
        // Off, only auditing, or unknown: it refused nothing.
        for mode in [None, Some(0), Some(2), Some(4)] {
            assert_eq!(explain(refused.clone(), mode), refused);
        }
        for other in [failure("write", 32, 0), failure("write", 19, 0), failure("flush", 5, 0)] {
            assert_eq!(explain(other.clone(), Some(1)), other);
        }
    }

    #[test]
    fn no_retry_on_protection_busy_disconnect_or_bad_transfer_counts() {
        for (reply, key) in [
            (Err(5), "device_busy"),
            (Err(19), "write_protected"),
            (Err(32), "device_busy"),
            (Err(1167), "media"),
            (Ok(0), "media"),
            (Ok(512), "media"),
            (Ok(8192), "media"),
        ] {
            let mut disk = Fake::new(vec![reply]);
            let mut s = Session::new(&disk);
            let err = s.chunk(&mut disk, 8192, &[0; 4096]).unwrap_err();
            assert!(err.contains(key) && err.contains("8192"), "{err}");
            assert_eq!(s.retries, 0);
        }
    }
}
