// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn space_covers_missing_download_and_staging_without_overflow() {
    assert!(space(100, 30, 70).is_ok());
    assert!(space(99, 30, 70).is_err());
    assert!(space(u64::MAX, u64::MAX, 1).is_err());
}

#[test]
fn partial_download_requires_same_asset_range_and_total() {
    assert!(append_range(206, Some("bytes 12-99/100"), 12, 100, true));
    for (code, range, same) in [
        (200, "bytes 12-99/100", true),
        (206, "bytes 0-99/100", true),
        (206, "bytes 12-99/101", true),
        (206, "bytes 12-99/100", false),
    ] {
        assert!(!append_range(code, Some(range), 12, 100, same));
    }
}

#[test]
fn resume_requires_matching_session_and_rechecks_every_written_byte() {
    let mut bytes = std::io::Cursor::new(vec![0x11; 2048]);
    let checkpoint = Checkpoint {
        card: "a".into(),
        source: "v1".into(),
        done: 1024,
    };
    let input = vec![0x11; 2048];
    for (device, image, done) in [
        ("b", "v1", 1024),
        ("a", "v2", 1024),
        ("a", "v1", 513),
        ("a", "v1", 3072),
    ] {
        let bad = Checkpoint {
            done,
            ..checkpoint.clone()
        };
        assert!(resume(&mut bytes, &mut &input[..], &bad, device, image, 2048).is_err());
    }
    let mut stream = &input[..];
    resume(&mut bytes, &mut stream, &checkpoint, "a", "v1", 2048).unwrap();
    assert_eq!(stream.len(), 1024);
    bytes.get_mut()[17] ^= 1;
    assert!(resume(&mut bytes, &mut &input[..], &checkpoint, "a", "v1", 2048).is_err());
}

#[test]
fn rejects_bad_inputs_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("image.img");
    crate::test_support::valid_image(&path, 16 << 20);
    let empty = Path::new("");
    for (target, free, console) in [
        (512, 128 << 20, "original"),
        (32 << 20, 1024, "original"),
        (32 << 20, 128 << 20, "unknown"),
    ] {
        assert!(prepare(&path, empty, console, target, free, || Ok(())).is_err());
    }
    std::fs::write(&path, b"corrupt").unwrap();
    assert!(prepare(&path, empty, "original", 32 << 20, 128 << 20, || Ok(())).is_err());
}

#[test]
fn staged_boot_includes_overlay_extlinux_and_unmodified_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.img");
    crate::test_support::archr_boot_image(&path);
    let overlay = dir.path().join("panel.dtbo");
    let panel = overlay_fixture();
    std::fs::write(&overlay, &panel).unwrap();
    let mut prepared =
        prepare(&path, &overlay, "soysauce", 128 << 20, 128 << 20, || Ok(())).unwrap();
    assert_eq!(prepared.size, 68 << 20);
    assert_eq!(prepared.boot.as_file().metadata().unwrap().len(), 65 << 20);
    assert_eq!(
        crate::test_support::boot_file(prepared.boot.path(), "extlinux/extlinux.conf"),
        b"soysauce config"
    );
    assert_eq!(
        crate::test_support::boot_file(prepared.boot.path(), "overlays/mipi-panel.dtbo"),
        panel
    );
    assert_eq!(
        crate::test_support::boot_file(&path, "overlays/mipi-panel.dtbo"),
        b"original panel"
    );
    let streamed = std::io::copy(&mut prepared.stream().unwrap(), &mut std::io::sink()).unwrap();
    assert_eq!(streamed, prepared.size);
}

#[test]
fn transfer_stops_resumes_verifies_and_preserves_card_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("card");
    let mut card = File::create_new(&path).unwrap();
    let data = vec![0xab; CHUNK * 2];
    card.set_len(3 * CHUNK as u64).unwrap();
    let mut cp = Checkpoint {
        card: "a".into(),
        source: "image".into(),
        done: 0,
    };
    let result = copy_verified(
        &mut card,
        &mut &data[..],
        data.len() as u64,
        &mut cp,
        true,
        |_, n| {
            if n == CHUNK as u64 {
                Err("cancel".into())
            } else {
                Ok(())
            }
        },
    );
    assert!(result.is_err());
    assert_eq!(cp.done, CHUNK as u64);
    let mut stream = &data[..];
    resume(&mut card, &mut stream, &cp, "a", "image", data.len() as u64).unwrap();
    copy_verified(
        &mut card,
        &mut stream,
        data.len() as u64,
        &mut cp,
        true,
        |_, _| Ok(()),
    )
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..data.len()], &data);
    assert!(bytes[data.len()..].iter().all(|b| *b == 0));
}

#[test]
fn changing_panel_preserves_variant_and_boot_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("card");
    crate::test_support::archr_boot_image(&path);
    let mut card = File::options().read(true).write(true).open(&path).unwrap();
    boot::patch_boot_partition(&mut card, Path::new(""), "clone").unwrap();
    let target = dir.path().join("screen.dtbo");
    let panel = overlay_fixture();
    std::fs::write(&target, &panel).unwrap();
    change_panel(&mut card, &target).unwrap();
    assert_eq!(
        boot::read_boot_file(&mut card, "overlays/mipi-panel.dtbo").unwrap(),
        panel
    );
    assert_eq!(
        boot::read_boot_file(&mut card, "variant").unwrap(),
        b"clone"
    );
    assert_eq!(
        boot::read_boot_file(&mut card, "extlinux/extlinux.conf").unwrap(),
        b"default config"
    );
}

#[test]
fn repeated_preparation_keeps_checkpoint_bytes_identical() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.img");
    crate::test_support::archr_boot_image(&path);
    let hash = || {
        let mut out = prepare(
            &path,
            Path::new(""),
            "original",
            128 << 20,
            128 << 20,
            || Ok(()),
        )
        .unwrap();
        let mut digest = Sha256::new();
        out.boot.rewind().unwrap();
        std::io::copy(&mut out.boot, &mut digest).unwrap();
        digest.finalize()
    };
    let first = hash();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(first, hash());
}

#[test]
fn block_backend_detects_a_bad_readback() {
    struct Faulty(std::io::Cursor<Vec<u8>>);
    impl Read for Faulty {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.read(buf)?;
            if n > 0 {
                buf[0] ^= 1;
            }
            Ok(n)
        }
    }
    impl Write for Faulty {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Seek for Faulty {
        fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
            self.0.seek(pos)
        }
    }
    impl BlockTarget for Faulty {
        fn sync_chunk(&mut self) -> io::Result<()> {
            self.flush()
        }
    }
    let mut card = Faulty(std::io::Cursor::new(vec![0; 512]));
    let mut cp = Checkpoint {
        card: "mock".into(),
        source: "image".into(),
        done: 0,
    };
    let result = copy_verified(
        &mut card,
        &mut &[1u8; 512][..],
        512,
        &mut cp,
        true,
        |_, _| Ok(()),
    );
    assert_eq!(result.unwrap_err(), "verify");
}

#[test]
fn fails_on_truncated_compressed_tail_before_writing() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.img");
    crate::test_support::archr_boot_image(&path);
    for ext in ["gz", "xz"] {
        let compressed = path.with_extension(ext);
        let file = File::create(&compressed).unwrap();
        let mut writer: Box<dyn Write> = match ext {
            "gz" => Box::new(flate2::write::GzEncoder::new(
                file,
                flate2::Compression::fast(),
            )),
            _ => Box::new(xz2::write::XzEncoder::new(file, 1)),
        };
        io::copy(&mut File::open(&path).unwrap(), &mut writer).unwrap();
        drop(writer);
        let load = || {
            prepare(
                &compressed,
                Path::new(""),
                "original",
                128 << 20,
                128 << 20,
                || Ok(()),
            )
        };
        assert_eq!(load().unwrap().size, 68 << 20);
        let file = File::options().write(true).open(&compressed).unwrap();
        file.set_len(file.metadata().unwrap().len() - 4).unwrap();
        assert!(load().is_err());
    }
}

#[test]
fn rejects_header_only_and_non_overlay_device_trees() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bad.dtbo");
    let mut header = [0; 40];
    header[..8].copy_from_slice(&[208, 13, 254, 237, 0, 0, 0, 40]);
    std::fs::write(&path, header).unwrap();
    assert!(check_overlay(&path).is_err());
    std::fs::write(&path, console::bundled_boot_files("r36ultra")[0].bytes).unwrap();
    assert!(check_overlay(&path).is_err());
}

fn overlay_fixture() -> Vec<u8> {
    // v17 FDT with an empty fragment@0/__overlay__ node.
    let mut data: Vec<u8> = [0xd00dfeedu32, 112, 56, 112, 40, 17, 16, 0, 0, 56]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    data.resize(56, 0);
    for name in ["", "fragment@0", "__overlay__"] {
        data.extend(1u32.to_be_bytes());
        data.extend(name.as_bytes());
        data.push(0);
        while data.len() % 4 != 0 {
            data.push(0);
        }
    }
    for token in [2u32, 2, 2, 9] {
        data.extend(token.to_be_bytes());
    }
    assert_eq!(data.len(), 112);
    data
}

#[test]
#[ignore = "requires ARCHR_AISLPC_GZ"]
fn rg43h_release_uses_its_own_boot_profile() {
    let path = std::path::PathBuf::from(std::env::var_os("ARCHR_AISLPC_GZ").unwrap());
    let mut prepared = prepare(
        &path,
        Path::new(""),
        "rg43h-pro",
        32_000_000_000,
        2 << 30,
        || Ok(()),
    )
    .unwrap();
    let file = prepared.boot.as_file_mut();
    let conf = boot::read_boot_file(file, "extlinux/extlinux.conf").unwrap();
    assert_eq!(
        conf,
        boot::read_boot_file(file, "extlinux/extlinux.conf.rg43h-pro").unwrap()
    );
    assert!(
        String::from_utf8(conf)
            .unwrap()
            .lines()
            .any(|line| line.trim() == "FDT /dtbs/rk3562-aislpc-rg43h-pro.dtb")
    );
    let dtb = boot::read_boot_file(file, "dtbs/rk3562-aislpc-rg43h-pro.dtb").unwrap();
    assert!(dtb.starts_with(&[0xd0, 0x0d, 0xfe, 0xed]));
}
