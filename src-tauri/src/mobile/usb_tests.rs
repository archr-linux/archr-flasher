// SPDX-License-Identifier: GPL-3.0-or-later
use super::usb::*;
use sha2::{Digest, Sha256};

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
        Ok(())
    }
    fn receive(&mut self, phase: Phase, data: &mut [u8]) -> Result<(), String> {
        assert_eq!(
            phase,
            if self.len == 0 {
                Phase::Csw
            } else {
                Phase::Data
            }
        );
        if self.len == 0 {
            assert_eq!(data.len(), 13);
            data.fill(0);
            data[..4].copy_from_slice(b"USBS");
            data[4..8].copy_from_slice(&self.tag);
            if self.bad_tag {
                data[4] ^= 1
            }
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
                2 => "detached",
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
    let mut last = (0, 0);
    flash(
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
    assert_eq!(last, (3, size));
    assert_eq!(&reader.bytes[510..512], &[0x55, 0xaa]);
    println!("verified {size} bytes, {} writes", reader.writes);
}
