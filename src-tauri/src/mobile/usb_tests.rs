// SPDX-License-Identifier: GPL-3.0-or-later
use super::usb::*;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
enum Fault {
    Check(u8, u8, u8),
    Phase,
    Tag,
    Short,
    Residue,
    Signature,
    Timeout,
}

#[derive(Default)]
struct Reader {
    bytes: Vec<u8>,
    tag: [u8; 4],
    command: u8,
    pos: usize,
    len: usize,
    writes: usize,
    unplug: bool,
    corrupt: bool,
    bad_tag: bool,
    flushed: bool,
    faults: std::collections::VecDeque<Fault>,
    fault_opcode: u8,
    fault_offset: usize,
    pending_sense: [u8; 3],
    descriptor: bool,
    requests: usize,
    resets: usize,
    reset_error: bool,
    swap: bool,
    waits: Vec<u64>,
    write_log: Vec<(usize, u8)>,
    cancelled: bool,
    transport: std::collections::VecDeque<(u8, Phase, usize, &'static str)>,
    resize: bool,
    partial: bool,
}

impl Reader {
    fn fault(&mut self, phase: Phase) -> Result<(), String> {
        if let Some(&(op, when, pos, code)) = self.transport.front() {
            if (op, when, pos) == (self.command, phase, self.pos) {
                self.transport.pop_front();
                return Err(code.into());
            }
        }
        Ok(())
    }
}

impl Bulk for Reader {
    fn send(&mut self, phase: Phase, data: &[u8]) -> Result<(), String> {
        assert_eq!(
            phase,
            if self.len == 0 {
                Phase::Cbw
            } else {
                Phase::Data
            }
        );
        if self.unplug && self.writes > 0 {
            return Err("detached".into());
        }
        if self.len != 0 {
            assert_eq!(self.command, 0x2a);
            assert_eq!(self.len, data.len());
            self.write_log.push((self.pos, self.tag[0]));
            if self.partial {
                let n = self.len / 2;
                self.bytes[self.pos..self.pos + n].copy_from_slice(&data[..n]);
            }
            self.fault(phase)?;
            self.bytes[self.pos..self.pos + self.len].copy_from_slice(data);
            self.writes += 1;
            self.len = 0;
            return Ok(());
        }
        assert_eq!(data.len(), 31);
        assert_eq!(&data[..4], b"USBC");
        self.tag.copy_from_slice(&data[4..8]);
        self.command = data[15];
        assert_eq!(data[13], 2);
        self.len = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        if self.len > 0 {
            assert_eq!(data[12] == 128, self.command != 0x2a)
        }
        match self.command {
            0 => assert_eq!(data[14], 6),
            3 => {
                self.requests += 1;
                assert_eq!(self.len, 18);
            }
            0x25 => assert_eq!(self.len, 8),
            0x35 => self.flushed = true,
            0x28 | 0x2a => {
                assert_eq!(data[14], 10);
                self.pos = u32::from_be_bytes(data[17..21].try_into().unwrap()) as usize * 512;
                assert_eq!(
                    self.len,
                    u16::from_be_bytes([data[22], data[23]]) as usize * 512
                );
                assert!(self.len > 0 && self.len <= 128 * 1024);
            }
            _ => panic!("unexpected command"),
        }
        self.fault(phase)
    }
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<usize, String> {
        assert_eq!(
            phase,
            if self.len == 0 {
                Phase::Csw
            } else {
                Phase::Data
            }
        );
        self.fault(phase)?;
        if self.len == 0 {
            assert_eq!(data.len(), 13);
            data.fill(0);
            data[..4].copy_from_slice(b"USBS");
            data[4..8].copy_from_slice(&self.tag);
            if self.bad_tag {
                data[4] ^= 1
            }
            if self.command == self.fault_opcode
                && (!matches!(self.command, 0x28 | 0x2a) || self.pos == self.fault_offset)
            {
                if let Some(fault) = self.faults.pop_front() {
                    match fault {
                        Fault::Check(k, asc, ascq) => {
                            data[12] = 1;
                            if self.command == 0x2a {
                                data[8..12].copy_from_slice(&512u32.to_le_bytes());
                            }
                            self.pending_sense = [k, asc, ascq];
                        }
                        Fault::Phase => data[12] = 2,
                        Fault::Tag => data[4] ^= 1,
                        Fault::Short => return Ok(9),
                        Fault::Residue => data[8] = 1,
                        Fault::Signature => data[0] = 0,
                        Fault::Timeout => return Err("usbTimeout:CSW:110".into()),
                    }
                }
            }
        } else if self.command == 3 {
            if self.descriptor {
                data[0] = 0x72;
                data[1..4].copy_from_slice(&self.pending_sense);
                self.len = 0;
                return Ok(8);
            }
            data[0] = 0x70;
            data[7] = 10;
            data[2] = self.pending_sense[0];
            data[12..14].copy_from_slice(&self.pending_sense[1..]);
        } else if self.command == 0x25 {
            data[..4].copy_from_slice(&((self.bytes.len() / 512 - 1) as u32).to_be_bytes());
            data[4..].copy_from_slice(&512u32.to_be_bytes());
        } else {
            assert_eq!(self.command, 0x28);
            data.copy_from_slice(&self.bytes[self.pos..self.pos + self.len]);
            if self.corrupt && self.flushed && self.pos == 0 {
                data[42] ^= 1
            }
        }
        self.len = 0;
        Ok(data.len())
    }
    fn reset_device(&mut self) -> Result<(), String> {
        self.reset_recovery()
    }
    fn reset_recovery(&mut self) -> Result<(), String> {
        self.resets += 1;
        self.len = 0;
        if self.resize {
            self.bytes.truncate(self.bytes.len() - 512);
        }
        if self.reset_error {
            return Err("usbTransfer:RESET:5".into());
        }
        if self.swap {
            self.bytes[25] ^= 1;
        }
        Ok(())
    }
    fn retry_wait(&mut self, ms: u64) -> Result<(), String> {
        if ms != 0 {
            self.waits.push(ms);
        }
        if self.cancelled {
            return Err("cancel".into());
        }
        Ok(())
    }
}
fn fixture() -> (Reader, Target, Vec<u8>) {
    let bytes = vec![0x55; 2 << 20];
    let target = Target {
        lun: 2,
        capacity: 2097152,
        fingerprint: format!("{:x}", Sha256::digest(&bytes[..512])),
    };
    let image = (0..(1024 * 1024 + 512)).map(|n| (n % 251) as u8).collect();
    (
        Reader {
            bytes,
            ..Default::default()
        },
        target,
        image,
    )
}
#[test]
fn usb_whole_disk_from_last_lba() {
    assert_eq!(capacity(124999999, 512).unwrap(), 64_000_000_000);
    assert_eq!(capacity(104959999, 512).unwrap(), 53_739_520_000);
    assert!(capacity(u32::MAX, 512).is_err());
    assert!(capacity(124999999, 4096).is_err());
}
#[test]
fn usb_writes_all_blocks_then_flushes_and_reads_them_back() {
    let (mut reader, target, image) = fixture();
    let mut seen = Vec::new();
    flash(
        &mut reader,
        &target,
        &mut &image[..],
        image.len() as u64,
        |stage, n| {
            seen.push((stage, n));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(&reader.bytes[..image.len()], image);
    assert!(reader.bytes[image.len()..].iter().all(|b| *b == 0x55));
    assert!(reader.flushed);
    assert_eq!(seen.last(), Some(&(3, image.len() as u64)));
}
#[test]
fn usb_refuses_replacement_wrong_geometry_malformed_status_and_oversize() {
    for case in 0..5 {
        let (mut reader, mut target, image) = fixture();
        let mut len = image.len() as u64;
        match case {
            0 => reader.bytes[3] = 1,
            1 => target.capacity += 512,
            2 => reader.bad_tag = true,
            3 => len -= 1,
            _ => len = target.capacity + 512,
        }
        assert_eq!(
            flash(&mut reader, &target, &mut &image[..], len, |_, _| Ok(())).unwrap_err(),
            match case {
                0 | 1 => "replaced",
                2 => "phase:CSW_TAG",
                _ => "capacity",
            }
        );
        assert_eq!(reader.writes, 0);
    }
}
#[test]
fn usb_stops_on_detach_cancel_or_readback_corruption() {
    for cause in ["detached", "cancel", "verify"] {
        let (mut reader, target, image) = fixture();
        reader.unplug = cause == "detached";
        reader.corrupt = cause == "verify";
        let result = flash(
            &mut reader,
            &target,
            &mut &image[..],
            image.len() as u64,
            |stage, n| {
                if cause == "cancel" && stage == 2 && n > 0 {
                    Err("cancel".into())
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result.unwrap_err(), cause);
        if cause != "verify" {
            assert_eq!(reader.writes, 1)
        }
        if cause == "cancel" {
            assert!(reader.flushed)
        }
    }
}

#[test]
fn usb_requires_explicit_confirmation_real_image_and_verification() {
    assert!(authorize(true, true, true, "gz", false).is_ok());
    for (enabled, confirmed, verify, source, panel_only) in [
        (false, true, true, "gz", false),
        (true, false, true, "gz", false),
        (true, true, false, "gz", false),
        (true, true, true, "sample", false),
        (true, true, true, "img", true),
    ] {
        assert!(authorize(enabled, confirmed, verify, source, panel_only).is_err());
    }
}

#[test]
#[ignore = "requires ARCHR_ORIGINAL_GZ and enough RAM for one raw release image"]
fn usb_original_release_round_trip() {
    let path = std::path::PathBuf::from(std::env::var_os("ARCHR_ORIGINAL_GZ").unwrap());
    let mut prepared = super::prepare(
        &path,
        std::path::Path::new(""),
        "original",
        32_000_000_000,
        2 << 30,
        || Ok(()),
    )
    .unwrap();
    let size = prepared.size;
    let target = Target {
        lun: 2,
        capacity: size,
        fingerprint: format!("{:x}", Sha256::digest([0; 512])),
    };
    let mut reader = Reader {
        bytes: vec![0; size as usize],
        ..Default::default()
    };
    // Reproduce the observed failure around 4.53 GB on a release image.
    let pos = 4_530_000_000u64 / CHUNK as u64 * CHUNK as u64;
    let inject = pos < size;
    if inject {
        reader.partial = true;
        reader.transport.extend([
            (0x2a, Phase::Data, pos as usize, "usbTransfer:DATA:71"),
            (0x28, Phase::Csw, pos as usize, "usbTransfer:CSW:71"),
        ]);
    }
    let mut last = (0, 0);
    let recovered = flash(
        &mut reader,
        &target,
        &mut prepared.stream().unwrap(),
        size,
        |stage, n| {
            last = (stage, n);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(recovered, if inject { 2 } else { 0 });
    assert_eq!(last, (3, size));
    assert_eq!(&reader.bytes[510..512], &[0x55, 0xaa]);
    println!("verified {size} bytes, {} writes", reader.writes);
}

fn exercise(reader: &mut Reader, target: &Target, image: &[u8]) -> Result<u8, String> {
    flash(
        reader,
        target,
        &mut &image[..],
        image.len() as u64,
        |_, _| Ok(()),
    )
}

#[test]
fn usb_retries_the_same_write_with_fresh_tags_and_full_readback() {
    for (key, asc, ascq) in [
        (2, 4, 1),
        (6, 0x29, 0),
        (0xb, 0, 0),
        (3, 0x0c, 0),
        (4, 0x0c, 7),
    ] {
        let (mut r, t, image) = fixture();
        r.fault_opcode = 0x2a;
        r.fault_offset = 128 * 1024;
        r.descriptor = key == 6;
        r.faults.push_back(Fault::Check(key, asc, ascq));
        exercise(&mut r, &t, &image).unwrap();
        assert_eq!(r.requests, 1);
        assert_eq!(r.resets, 0);
        assert_eq!(r.waits, [100]);
        assert_eq!(r.write_log[1].0, r.fault_offset);
        assert_eq!(r.write_log[2].0, r.fault_offset);
        assert_ne!(r.write_log[1].1, r.write_log[2].1);
        assert_eq!(r.writes, 10);
        assert_eq!(&r.bytes[..image.len()], image);
    }
}

#[test]
fn usb_sense_retries_are_bounded_and_cancellable() {
    let (mut r, t, image) = fixture();
    r.fault_opcode = 0x2a;
    r.faults.extend([Fault::Check(2, 4, 1); 5]);
    assert_eq!(exercise(&mut r, &t, &image).unwrap_err(), "sense:02/04/01");
    assert_eq!((r.writes, r.requests), (5, 5));
    assert_eq!(r.waits, [100, 200, 400, 800]);
    let (mut r, t, image) = fixture();
    r.fault_opcode = 0x2a;
    r.faults.push_back(Fault::Check(0xb, 0, 0));
    r.cancelled = true;
    assert_eq!(exercise(&mut r, &t, &image).unwrap_err(), "cancel");
    assert_eq!(r.writes, 1);
}

#[test]
fn usb_does_not_replay_on_media_change_permanent_failure_or_timeout() {
    for (fault, code) in [
        (Fault::Check(6, 0x28, 0), "sense:06/28/00"),
        (Fault::Check(2, 0x3a, 0), "sense:02/3A/00"),
        (Fault::Check(7, 0x27, 1), "sense:07/27/01"),
        (Fault::Check(3, 0x0c, 2), "sense:03/0C/02"),
        (Fault::Timeout, "usbTimeout:CSW:110"),
    ] {
        let (mut r, t, image) = fixture();
        r.fault_opcode = 0x2a;
        r.faults.push_back(fault);
        assert_eq!(exercise(&mut r, &t, &image).unwrap_err(), code);
        assert_eq!((r.writes, r.resets), (1, 0));
        assert!(r.waits.is_empty());
    }
}

#[test]
fn usb_resets_once_and_checks_the_card_before_replaying_a_write() {
    for (fault, code) in [
        (Fault::Phase, "phase:CSW_PHASE"),
        (Fault::Tag, "phase:CSW_TAG"),
        (Fault::Short, "phase:CSW_SHORT"),
        (Fault::Signature, "phase:CSW_SIGNATURE"),
        (Fault::Residue, "phase:CSW_RESIDUE"),
    ] {
        for count in 1..=2 {
            let (mut r, t, image) = fixture();
            r.fault_opcode = 0x2a;
            r.faults.extend(vec![fault; count]);
            let result = exercise(&mut r, &t, &image);
            if count == 1 {
                result.unwrap();
                assert_eq!(&r.bytes[..image.len()], image);
            } else {
                assert_eq!(result.unwrap_err(), code);
                assert_eq!(r.writes, 2);
            }
            assert_eq!(r.resets, 1);
            assert_eq!(r.requests, 0);
        }
    }
    for swap in [false, true] {
        let (mut r, t, image) = fixture();
        r.fault_opcode = 0x2a;
        r.faults.push_back(Fault::Phase);
        r.swap = swap;
        r.reset_error = !swap;
        assert_eq!(
            exercise(&mut r, &t, &image).unwrap_err(),
            if swap {
                "replaced"
            } else {
                "usbTransfer:RESET:5"
            }
        );
        assert_eq!(r.writes, 1);
    }
}

#[test]
fn usb_reads_sense_for_read_and_flush_errors() {
    for (op, key, asc, code) in [
        (0x28, 3, 0x11, "sense:03/11/00"),
        (0x35, 4, 0x44, "sense:04/44/00"),
        (0x35, 5, 0x20, ""),
    ] {
        let (mut r, t, image) = fixture();
        r.fault_opcode = op;
        r.faults.push_back(Fault::Check(key, asc, 0));
        let result = exercise(&mut r, &t, &image);
        assert_eq!(result.err().unwrap_or_default(), code);
        assert_eq!(r.requests, 1);
    }
}

const CHUNK: usize = 128 * 1024;

#[test]
fn usb_recovers_partial_data_and_lost_status_without_skipping_bytes() {
    let (mut r, t, image) = fixture();
    r.partial = true;
    r.transport.extend([
        (0x2a, Phase::Data, CHUNK, "usbTransfer:DATA:71"),
        (0x2a, Phase::Csw, CHUNK, "usbTransfer:CSW:32"),
        (0x28, Phase::Data, CHUNK, "usbTransfer:DATA:84"),
        (0x28, Phase::Csw, CHUNK, "usbTransfer:CSW:71"),
    ]);
    assert_eq!(exercise(&mut r, &t, &image).unwrap(), 4);
    assert_eq!(r.resets, 4);
    assert!(r.transport.is_empty());
    assert_eq!(&r.bytes[..image.len()], image);
    assert_eq!(r.write_log.len(), 11);
    for i in 1..=3 {
        assert_eq!(r.write_log[i].0, CHUNK);
        assert_ne!(r.write_log[i].1, r.write_log[i - 1].1);
    }
}

#[test]
fn usb_transport_requires_the_expected_card_and_a_clean_recheck() {
    for (case, expected) in [
        (0, "replaced"),
        (1, "replaced"),
        (2, "usbTransfer:RESET:5"),
        (3, "usbTransfer:DATA:71"),
        (4, "cancel"),
    ] {
        let (mut r, t, image) = fixture();
        r.transport
            .push_back((0x2a, Phase::Data, CHUNK, "usbTransfer:DATA:71"));
        match case {
            0 => r.swap = true,
            1 => r.resize = true,
            2 => r.reset_error = true,
            3 => r
                .transport
                .push_back((0x28, Phase::Data, 0, "usbTransfer:DATA:71")),
            _ => r.cancelled = true,
        }
        assert_eq!(exercise(&mut r, &t, &image).unwrap_err(), expected);
        assert_eq!(r.write_log.len(), 2);
        assert_eq!(r.resets, usize::from(case != 4));
    }
}

#[test]
fn usb_no_reset_on_disconnect_cbw_flush_or_initial_probe() {
    for fault in [
        (0x2a, Phase::Data, CHUNK, "detached:DATA:19"),
        (0x2a, Phase::Cbw, CHUNK, "usbTransfer:CBW:71"),
        (0x28, Phase::Data, 0, "usbTransfer:DATA:71"),
        (0x35, Phase::Csw, 8 * CHUNK, "usbTransfer:CSW:71"),
        (0x2a, Phase::Data, CHUNK, "usbTransfer:DATA:5"),
    ] {
        let (mut r, t, image) = fixture();
        r.transport.push_back(fault);
        assert_eq!(exercise(&mut r, &t, &image).unwrap_err(), fault.3);
        assert_eq!(r.resets, 0);
    }
}

#[test]
fn usb_transport_limits_cover_both_write_and_verification() {
    for total in [false, true] {
        let (mut r, t, image) = fixture();
        if total {
            for i in 0..9 {
                r.transport
                    .extend([(0x2a, Phase::Data, CHUNK * i, "usbTransfer:DATA:71"); 5]);
            }
            r.transport
                .extend([(0x28, Phase::Csw, CHUNK, "usbTransfer:CSW:84"); 5]);
            r.transport
                .push_back((0x28, Phase::Data, 2 * CHUNK, "usbTransfer:DATA:71"));
        } else {
            r.transport
                .extend([(0x2a, Phase::Data, CHUNK, "usbTransfer:DATA:71"); 6]);
        }
        let count = if total { 50 } else { 5 };
        assert_eq!(
            exercise(&mut r, &t, &image).unwrap_err(),
            format!("usbTransfer:DATA:71|{count}")
        );
        assert_eq!(r.resets, count);
        assert_eq!(r.flushed, total);
    }
}

#[test]
fn usb_first_chunk_can_fail_before_or_after_sector_zero_lands() {
    for (phase, partial, code) in [
        (Phase::Data, false, "usbTransfer:DATA:32"),
        (Phase::Data, true, "usbTransfer:DATA:84"),
        (Phase::Csw, false, "usbTransfer:CSW:71"),
    ] {
        let (mut reader, target, image) = fixture();
        reader.partial = partial;
        reader.transport.push_back((0x2a, phase, 0, code));
        assert_eq!(exercise(&mut reader, &target, &image).unwrap(), 1);
        assert_eq!(&reader.bytes[..image.len()], image);
    }
}
