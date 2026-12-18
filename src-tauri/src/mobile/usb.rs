// SPDX-License-Identifier: GPL-3.0-or-later
use std::io::Read;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Cbw,
    Data,
    Csw,
}

pub(super) trait Bulk {
    fn send(&mut self, phase: Phase, data: &[u8]) -> Result<(), String>;
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<usize, String>;
    fn reset_device(&mut self) -> Result<(), String>;
    fn reset_recovery(&mut self) -> Result<(), String>;
    fn retry_wait(&mut self, ms: u64) -> Result<(), String>;
}
#[derive(serde::Deserialize)]
pub(super) struct Target {
    pub lun: u8,
    pub capacity: u64,
    pub fingerprint: String,
}

use sha2::{Digest, Sha256};

pub(super) fn authorize(
    enabled: bool,
    confirmed: bool,
    verify: bool,
    source: &str,
    panel_only: bool,
) -> Result<(), String> {
    if enabled
        && confirmed
        && verify
        && !panel_only
        && matches!(source, "latest" | "img" | "gz" | "xz")
    {
        Ok(())
    } else {
        Err("readonly".into())
    }
}

// These MBR images and READ/WRITE(10) use 512-byte LBAs. Never treat
// the READ CAPACITY(16) sentinel as a valid disk geometry.
pub(super) fn capacity(last: u32, block: u32) -> Result<u64, String> {
    if block != 512 || last == 0 || last == u32::MAX {
        return Err("capacity".into());
    }
    Ok((u64::from(last) + 1) * 512)
}

enum Data<'a> {
    Out(&'a [u8]),
    In(&'a mut [u8]),
    None,
}
enum Status {
    Passed(usize),
    Failed,
    Invalid(&'static str),
}

#[derive(Clone, Copy)]
struct Sense {
    key: u8,
    asc: u8,
    ascq: u8,
    deferred: bool,
}

impl Sense {
    fn parse(buf: &[u8]) -> Result<Self, String> {
        let (key, asc, ascq) = match buf.first().map(|b| b & 0x7f) {
            Some(0x70 | 0x71) if buf.len() >= 14 && buf[7] >= 6 => (buf[2], buf[12], buf[13]),
            Some(0x72 | 0x73) if buf.len() >= 8 => (buf[1], buf[2], buf[3]),
            _ => return Err("phase:SENSE_FORMAT".into()),
        };
        Ok(Self {
            key: key & 15,
            asc,
            ascq,
            deferred: matches!(buf[0] & 0x7f, 0x71 | 0x73),
        })
    }

    fn code(self) -> String {
        format!("sense:{:02X}/{:02X}/{:02X}", self.key, self.asc, self.ascq)
    }

    fn transient(self, write: bool) -> bool {
        // Never replay a write on medium change (28h), absent media (3Ah),
        // write protection or a failed automatic reallocation.
        if self.deferred {
            return false;
        }
        match (self.key, self.asc, self.ascq) {
            (_, 0x28 | 0x3a, _) => false,
            (2 | 6, 0, 0) | (2, 0x04, 0 | 1 | 4 | 7..=9) | (6, 0x29, _) | (0xb, _, _) => true,
            (3 | 4, 0x0c, 0 | 7) => write,
            _ => false,
        }
    }
}

struct Session<'a, B> {
    bus: &'a mut B,
    target: &'a Target,
    fingerprint: String,
    tag: u32,
    recoveries: u8,
}
impl<B: Bulk> Session<'_, B> {
    // USB Mass Storage Bulk-Only Transport. CBW and CSW are little
    // endian, while the embedded SCSI commands are big endian.
    fn exchange(&mut self, cdb: &[u8], data: &mut Data<'_>) -> Result<Status, String> {
        self.tag += 1;
        let mut cbw = [0; 31];
        cbw[..4].copy_from_slice(b"USBC");
        cbw[4..8].copy_from_slice(&self.tag.to_le_bytes());
        let n = match data {
            Data::In(b) => {
                cbw[12] = 128;
                b.len()
            }
            Data::Out(b) => b.len(),
            Data::None => 0,
        };
        cbw[8..12].copy_from_slice(&(n as u32).to_le_bytes());
        cbw[13] = self.target.lun;
        cbw[14] = cdb.len() as u8;
        cbw[15..15 + cdb.len()].copy_from_slice(cdb);
        self.bus.send(Phase::Cbw, &cbw)?;
        let transferred = match data {
            Data::Out(b) => {
                self.bus.send(Phase::Data, b)?;
                n
            }
            Data::In(b) => self.bus.receive(Phase::Data, b)?,
            Data::None => 0,
        };
        let mut status = [0; 13];
        if self.bus.receive(Phase::Csw, &mut status)? != status.len() {
            return Ok(Status::Invalid("phase:CSW_SHORT"));
        }
        if &status[..4] != b"USBS" {
            return Ok(Status::Invalid("phase:CSW_SIGNATURE"));
        }
        if status[4..8] != cbw[4..8] {
            return Ok(Status::Invalid("phase:CSW_TAG"));
        }
        let residue = u32::from_le_bytes(status[8..12].try_into().unwrap()) as usize;
        // Failed commands can legitimately have residue. Only REQUEST SENSE
        // can succeed with less data than requested (descriptor format).
        Ok(match status[12] {
            2 => Status::Invalid("phase:CSW_PHASE"),
            0 | 1 if residue > n => Status::Invalid("phase:CSW_RESIDUE"),
            1 => Status::Failed,
            0 if cdb[0] == 3 => Status::Passed(transferred.min(n - residue)),
            0 if residue != 0 => Status::Invalid("phase:CSW_RESIDUE"),
            0 if transferred != n => Status::Invalid("phase:DATA_SHORT"),
            0 => Status::Passed(n),
            _ => Status::Invalid("phase:CSW_STATUS"),
        })
    }

    fn command(&mut self, cdb: &[u8], data: Data<'_>) -> Result<usize, String> {
        self.execute(cdb, data, false)
    }

    fn execute(
        &mut self,
        cdb: &[u8],
        mut data: Data<'_>,
        image_chunk: bool,
    ) -> Result<usize, String> {
        const MAX_PER_CHUNK: u8 = 5;
        const MAX_PER_JOB: u8 = 50;
        const MAX_ATTEMPTS: u8 = 5;
        let mut retries = 0;
        let op = cdb[0];
        let mut reset = false;
        let mut attempt = 1;
        loop {
            // Only the image READ/WRITE may restart after a bus error. A failed
            // identity probe, REQUEST SENSE or flush must never trigger a replay.
            let status = match self.exchange(cdb, &mut data) {
                Ok(status) => status,
                Err(code)
                    if image_chunk
                        && retries < MAX_PER_CHUNK
                        && self.recoveries < MAX_PER_JOB
                        && matches!(
                            code.as_str(),
                            "usbTransfer:DATA:71"
                                | "usbTransfer:DATA:32"
                                | "usbTransfer:DATA:84"
                                | "usbTransfer:CSW:71"
                                | "usbTransfer:CSW:32"
                                | "usbTransfer:CSW:84"
                        ) =>
                {
                    self.bus.retry_wait(0)?;
                    self.bus.reset_device()?;
                    self.bus.retry_wait(100)?;
                    self.recheck(cdb, &data)?;
                    retries += 1;
                    self.recoveries += 1;
                    continue;
                }
                Err(code) => return Err(code),
            };
            match status {
                Status::Passed(n) => return Ok(n),
                Status::Invalid(code) => {
                    if reset || attempt == MAX_ATTEMPTS {
                        return Err(code.into());
                    }
                    self.bus.reset_recovery()?;
                    reset = true;
                }
                Status::Failed => {
                    // A failed REQUEST SENSE cannot itself be diagnosed with REQUEST SENSE.
                    if op == 3 {
                        return Err("phase:SENSE_FAILED".into());
                    }
                    let sense = self.sense()?;
                    if op == 0x35
                        && !sense.deferred
                        && (sense.key, sense.asc, sense.ascq) == (5, 0x20, 0)
                    {
                        // Unsupported SYNCHRONIZE CACHE. Still require full readback.
                        return Ok(0);
                    }
                    if reset
                        || attempt == MAX_ATTEMPTS
                        || !matches!(op, 0 | 0x28 | 0x2a)
                        || !sense.transient(op == 0x2a)
                    {
                        return Err(sense.code());
                    }
                    self.bus.retry_wait(100 << (attempt - 1))?;
                }
            }
            if matches!(data, Data::Out(_)) {
                self.recheck(cdb, &data)?;
            }
            attempt += 1;
        }
    }

    fn recheck(&mut self, cdb: &[u8], data: &Data<'_>) -> Result<(), String> {
        // During the very first WRITE, a lost response can leave sector zero
        // either untouched or already written. Only that WRITE may change it.
        let first = match data {
            Data::Out(bytes) if cdb[2..6] == [0; 4] => Some(&bytes[..512]),
            _ => None,
        };
        self.check(first)?;
        self.bus.retry_wait(0)
    }

    fn sense(&mut self) -> Result<Sense, String> {
        let mut buf = [0; 18];
        let n = self.command(&[3, 0, 0, 0, 18, 0], Data::In(&mut buf))?;
        Sense::parse(&buf[..n])
    }

    fn check(&mut self, first_write: Option<&[u8]>) -> Result<(), String> {
        self.command(&[0; 6], Data::None)?;
        let mut cap = [0; 8];
        let mut cdb = [0; 10];
        cdb[0] = 0x25;
        self.command(&cdb, Data::In(&mut cap))?;
        let size = capacity(
            u32::from_be_bytes(cap[..4].try_into().unwrap()),
            u32::from_be_bytes(cap[4..].try_into().unwrap()),
        )?;
        if size != self.target.capacity {
            return Err("replaced".into());
        }
        let mut sector = [0; 512];
        self.command(&[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0], Data::In(&mut sector))?;
        if first_write != Some(&sector[..])
            && format!("{:x}", Sha256::digest(sector)) != self.fingerprint
        {
            return Err("replaced".into());
        }
        Ok(())
    }
    fn blocks(&mut self, offset: u64, buf: &mut [u8], write: bool) -> Result<(), String> {
        let mut cdb = [0; 10];
        cdb[0] = if write { 0x2a } else { 0x28 };
        cdb[2..6].copy_from_slice(&((offset / 512) as u32).to_be_bytes());
        cdb[7..9].copy_from_slice(&((buf.len() / 512) as u16).to_be_bytes());
        let data = if write { Data::Out(buf) } else { Data::In(buf) };
        self.execute(&cdb, data, true)?;
        if write && offset == 0 {
            self.fingerprint = format!("{:x}", Sha256::digest(&buf[..512]));
        }
        Ok(())
    }
    fn run(
        &mut self,
        stream: &mut impl Read,
        size: u64,
        mut progress: impl FnMut(u8, u64) -> Result<(), String>,
    ) -> Result<(), String> {
        self.check(None)?;
        let mut buf = vec![0; 128 * 1024];
        let mut expected = Sha256::new();
        let mut actual = Sha256::new();
        for stage in [2, 3] {
            let mut offset = 0;
            progress(stage, 0)?;
            while offset < size {
                let n = (size - offset).min(buf.len() as u64) as usize;
                let chunk = &mut buf[..n];
                if stage == 2 {
                    if stream.read_exact(chunk).is_err() {
                        if offset > 0 {
                            self.flush()?
                        }
                        return Err("invalid".into());
                    }
                    expected.update(&*chunk);
                }
                self.blocks(offset, chunk, stage == 2)?;
                if stage == 3 {
                    actual.update(&*chunk)
                }
                offset += n as u64;
                let result = progress(stage, offset);
                if stage == 2 && (offset == size || result.is_err()) {
                    self.flush()?
                }
                result?;
            }
        }
        if expected.finalize() != actual.finalize() {
            return Err("verify".into());
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        let mut cdb = [0; 10];
        cdb[0] = 0x35;
        self.command(&cdb, Data::None)?;
        Ok(())
    }
}

// Every job starts at zero. Recovery stays inside a single chunk on the
// same claimed descriptor, before either hash or progress advances again.
pub(super) fn flash(
    bus: &mut impl Bulk,
    target: &Target,
    stream: &mut impl Read,
    size: u64,
    progress: impl FnMut(u8, u64) -> Result<(), String>,
) -> Result<u8, String> {
    if target.lun > 15 || size == 0 || size % 512 != 0 || size > target.capacity {
        return Err("capacity".into());
    }
    let mut session = Session {
        bus,
        target,
        fingerprint: target.fingerprint.clone(),
        tag: 0,
        recoveries: 0,
    };
    match session.run(stream, size, progress) {
        Ok(()) => Ok(session.recoveries),
        Err(code) if session.recoveries > 0 => Err(format!("{code}|{}", session.recoveries)),
        Err(code) => Err(code),
    }
}
