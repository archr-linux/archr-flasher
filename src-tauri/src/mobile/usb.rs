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
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<(), String>;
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
struct Session<'a, B> {
    bus: &'a mut B,
    lun: u8,
    tag: u32,
}
impl<B: Bulk> Session<'_, B> {
    // USB Mass Storage Bulk-Only Transport. CBW and CSW are little
    // endian, while the embedded SCSI commands are big endian.
    fn command(&mut self, cdb: &[u8], data: Data<'_>) -> Result<bool, String> {
        self.tag += 1;
        let mut cbw = [0; 31];
        cbw[..4].copy_from_slice(b"USBC");
        cbw[4..8].copy_from_slice(&self.tag.to_le_bytes());
        let n = match &data {
            Data::In(b) => {
                cbw[12] = 128;
                b.len()
            }
            Data::Out(b) => b.len(),
            Data::None => 0,
        };
        cbw[8..12].copy_from_slice(&(n as u32).to_le_bytes());
        cbw[13] = self.lun;
        cbw[14] = cdb.len() as u8;
        cbw[15..15 + cdb.len()].copy_from_slice(cdb);
        self.bus.send(Phase::Cbw, &cbw)?;
        match data {
            Data::Out(b) => self.bus.send(Phase::Data, b)?,
            Data::In(b) => self.bus.receive(Phase::Data, b)?,
            Data::None => {}
        }
        let mut status = [0; 13];
        self.bus.receive(Phase::Csw, &mut status)?;
        if &status[..4] != b"USBS"
            || status[4..8] != cbw[4..8]
            || status[8..12] != [0; 4]
            || status[12] > 1
        {
            return Err("detached".into());
        }
        Ok(status[12] == 0)
    }
    fn sense(&mut self) -> Result<(u8, u8), String> {
        let mut buf = [0; 18];
        if !self.command(&[3, 0, 0, 0, 18, 0], Data::In(&mut buf))?
            || !matches!(buf[0] & 127, 0x70 | 0x71)
        {
            return Err("detached".into());
        }
        Ok((buf[2] & 15, buf[12]))
    }
    fn check(&mut self, target: &Target) -> Result<(), String> {
        if !self.command(&[0; 6], Data::None)? {
            // Some readers flag unit attention when re-claimed.
            if self.sense()?.0 != 6 || !self.command(&[0; 6], Data::None)? {
                return Err("replaced".into());
            }
        }
        let mut cap = [0; 8];
        let mut cdb = [0; 10];
        cdb[0] = 0x25;
        if !self.command(&cdb, Data::In(&mut cap))? {
            return Err("detached".into());
        }
        let size = capacity(
            u32::from_be_bytes(cap[..4].try_into().unwrap()),
            u32::from_be_bytes(cap[4..].try_into().unwrap()),
        )?;
        if size != target.capacity {
            return Err("replaced".into());
        }
        let mut sector = [0; 512];
        self.blocks(0, &mut sector, false)?;
        if format!("{:x}", Sha256::digest(sector)) != target.fingerprint {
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
        if !self.command(&cdb, data)? {
            return Err("detached".into());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), String> {
        let mut cdb = [0; 10];
        cdb[0] = 0x35;
        // Readers without SYNCHRONIZE CACHE return ILLEGAL REQUEST /
        // INVALID COMMAND OPERATION CODE. Still require full readback.
        if self.command(&cdb, Data::None)? || self.sense()? == (5, 0x20) {
            Ok(())
        } else {
            Err("detached".into())
        }
    }
}

// Every write starts at zero on a freshly checked device. Never resume
// a physical card or replay an uncertain transfer after transport failure.
pub(super) fn flash(
    bus: &mut impl Bulk,
    target: &Target,
    stream: &mut impl Read,
    size: u64,
    mut progress: impl FnMut(u8, u64) -> Result<(), String>,
) -> Result<(), String> {
    if target.lun > 15 || size == 0 || size % 512 != 0 || size > target.capacity {
        return Err("capacity".into());
    }
    let mut session = Session {
        bus,
        lun: target.lun,
        tag: 0,
    };
    session.check(target)?;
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
                        session.flush()?
                    }
                    return Err("invalid".into());
                }
                expected.update(&*chunk);
            }
            session.blocks(offset, chunk, stage == 2)?;
            if stage == 3 {
                actual.update(&*chunk)
            }
            offset += n as u64;
            let result = progress(stage, offset);
            if stage == 2 && (offset == size || result.is_err()) {
                session.flush()?
            }
            result?;
        }
    }
    if expected.finalize() != actual.finalize() {
        return Err("verify".into());
    }
    Ok(())
}
