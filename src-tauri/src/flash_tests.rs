// File-backed regression tests. No block devices or privilege escalation.
use crate::preflight::validate_flash_inputs;
use crate::rawwrite_unix::{patch_boot_partition as patch_fd, verify_image_on_raw_fd as verify_fd, write_image_to_raw_fd as write_prepared};
use crate::preflight::PreparedImage;

fn patch_boot_partition(image: &Path, dtbo: &Path, variant: &str) -> Result<(), String> {
    let mut file = OpenOptions::new().read(true).write(true).open(image).map_err(|e| e.to_string())?;
    patch_fd(&mut file, dtbo, variant)
}

fn write_image_to_raw_fd(dev: &mut File, path: &Path, size: Option<u64>, progress: impl FnMut(u64)) -> Result<crate::rawwrite_unix::WriteOutcome, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut image = PreparedImage::from_file(file, path.to_path_buf())?;
    write_prepared(dev, &mut image, size, progress)
}

fn verify_image_on_raw_fd(dev: &mut File, path: &Path, size: u64, progress: impl FnMut(u64)) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    verify_fd(dev, &mut file, size, progress)
}
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const BOOT_START: u64 = 1024 * 1024;
const BOOT_SIZE: u64 = 40 * 1024 * 1024;

fn boot_image(dir: &Path) -> PathBuf {
    let path = dir.join("source.img");
    let mut img = File::create(&path).unwrap();
    img.set_len(BOOT_START + BOOT_SIZE + 2 * 1024 * 1024).unwrap();
    let mut mbr = [0u8; 512];
    mbr[450] = 0x0c;
    mbr[454..458].copy_from_slice(&((BOOT_START / 512) as u32).to_le_bytes());
    mbr[458..462].copy_from_slice(&((BOOT_SIZE / 512) as u32).to_le_bytes());
    for (index, kind) in [(1, 0xda), (2, 0x83)] {
        let entry = &mut mbr[446 + index * 16..462 + index * 16];
        entry[4] = kind;
        let start = (BOOT_START + BOOT_SIZE) / 512 + (index as u64 - 1) * 2048;
        entry[8..12].copy_from_slice(&(start as u32).to_le_bytes());
        entry[12..16].copy_from_slice(&2048u32.to_le_bytes());
    }
    mbr[510..512].copy_from_slice(&[0x55, 0xaa]);
    img.write_all(&mbr).unwrap();
    drop(img);
    let img = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let mut slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
    fatfs::format_volume(
        &mut slice,
        fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32),
    )
    .unwrap();
    slice.seek(SeekFrom::Start(0)).unwrap();
    let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
    {
        let root = fat.root_dir();
        root.create_dir("overlays")
            .unwrap()
            .create_file("mipi-panel.dtbo")
            .unwrap()
            .write_all(b"original panel")
            .unwrap();
        let extlinux = root.create_dir("extlinux").unwrap();
        extlinux
            .create_file("extlinux.conf")
            .unwrap()
            .write_all(b"default config")
            .unwrap();
        extlinux
            .create_file("extlinux.conf.soysauce")
            .unwrap()
            .write_all(b"soysauce config")
            .unwrap();
    }
    fat.unmount().unwrap();
    path
}

fn boot_file(image: &Path, name: &str) -> Vec<u8> {
    let img = File::open(image).unwrap();
    let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
    let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
    let mut bytes = Vec::new();
    fat.root_dir()
        .open_file(name)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn skip_overlay_preserves_default_and_writes_variant() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    validate_flash_inputs(image.to_str().unwrap(), "").unwrap();
    patch_boot_partition(&image, Path::new(""), "original").unwrap();
    assert_eq!(
        boot_file(&image, "overlays/mipi-panel.dtbo"),
        b"original panel"
    );
    assert_eq!(boot_file(&image, "variant"), b"original");
}

#[test]
fn selected_overlay_replaces_default_without_trailing_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let overlay = dir.path().join("panel.dtbo");
    fs::write(&overlay, b"new").unwrap();
    patch_boot_partition(&image, &overlay, "clone").unwrap();
    assert_eq!(boot_file(&image, "overlays/mipi-panel.dtbo"), b"new");
    assert_eq!(boot_file(&image, "variant"), b"clone");
}

#[test]
fn skip_overlay_still_switches_soysauce_config() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    patch_boot_partition(&image, Path::new(""), "soysauce").unwrap();
    assert_eq!(
        boot_file(&image, "overlays/mipi-panel.dtbo"),
        b"original panel"
    );
    assert_eq!(
        boot_file(&image, "extlinux/extlinux.conf"),
        b"soysauce config"
    );
    assert_eq!(
        boot_file(&image, "extlinux/extlinux.conf.bak"),
        b"default config"
    );
}

#[test]
fn missing_selected_overlay_does_not_modify_image() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let before = fs::read(&image).unwrap();
    assert!(patch_boot_partition(&image, &dir.path().join("missing.dtbo"), "original").is_err());
    assert_eq!(fs::read(&image).unwrap(), before);
}

#[test]
fn missing_image_does_not_zero_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.img");
    let original = vec![0xa5; 3 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let mut dev = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&target)
        .unwrap();
    assert!(
        write_image_to_raw_fd(
            &mut dev,
            &dir.path().join("missing.img"),
            Some(original.len() as u64),
            |_| {}
        )
        .is_err()
    );
    assert!(
        fs::read(target).unwrap() == original,
        "target changed before the source image was opened"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn linux_native_writer_verifies_file_target_and_zeroes_only_the_last_mib() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("source.img");
    let target = dir.path().join("target.img");
    let progress = dir.path().join("progress");
    crate::test_support::valid_image(&image, 16 * 1024 * 1024 + 512);
    let bytes = fs::read(&image).unwrap();
    let mib = 1024 * 1024;
    fs::write(&target, vec![0xa5; 20 * mib]).unwrap();
    assert_eq!(helper(&image, &target, &progress), 0);
    let written = fs::read(&target).unwrap();
    assert!(written[..bytes.len()] == bytes);
    // The last MiB (a stale backup GPT lives there) is zeroed after the
    // image; the unused space between them is left alone.
    assert!(written[19 * mib..].iter().all(|&b| b == 0), "last MiB not zeroed");
    assert!(written[17 * mib..19 * mib].iter().all(|&b| b == 0xa5), "middle touched");
}

#[test]
fn skip_overlay_can_write_and_verify_a_file_backed_target() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    validate_flash_inputs(image.to_str().unwrap(), "").unwrap();
    patch_boot_partition(&image, Path::new(""), "original").unwrap();
    let target = dir.path().join("target.img");
    let mut dev = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&target)
        .unwrap();
    let size = fs::metadata(&image).unwrap().len();
    dev.set_len(size + 2 * 1024 * 1024).unwrap();
    let outcome =
        write_image_to_raw_fd(&mut dev, &image, Some(size + 2 * 1024 * 1024), |_| {}).unwrap();
    assert_eq!(outcome.bytes, size);
    verify_image_on_raw_fd(&mut dev, &image, size, |_| {}).unwrap();
    assert_eq!(
        boot_file(&target, "overlays/mipi-panel.dtbo"),
        b"original panel"
    );
}

#[test]
fn preflight_rejects_tiny_unaligned_and_non_mbr_images() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("invalid.img");
    for bytes in [vec![1], vec![0; 1025], vec![0; 16 * 1024 * 1024]] {
        fs::write(&image, bytes).unwrap();
        assert!(validate_flash_inputs(image.to_str().unwrap(), "").is_err());
    }
}

#[test]
fn image_larger_than_target_is_rejected_without_writes() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let target = dir.path().join("small-target.img");
    let original = vec![0xa5; 3 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let mut dev = OpenOptions::new().read(true).write(true).open(&target).unwrap();
    let result = write_image_to_raw_fd(&mut dev, &image, Some(original.len() as u64), |_| {});
    assert!(result.is_err(), "must not extend a file-backed target or start writing a small disk");
    assert!(fs::read(&target).unwrap() == original);
}

#[test]
fn directory_substituted_after_preflight_does_not_zero_target() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let inputs = validate_flash_inputs(image.to_str().unwrap(), "").unwrap();
    let mut prepared = PreparedImage::from_file(inputs.image, image.clone()).unwrap();
    fs::rename(&image, dir.path().join("saved.img")).unwrap();
    fs::create_dir(&image).unwrap();
    let target = dir.path().join("target.img");
    let original = vec![0xa5; 45 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let mut dev = OpenOptions::new().read(true).write(true).open(&target).unwrap();
    write_prepared(&mut dev, &mut prepared, Some(original.len() as u64), |_| {}).unwrap();
    let written = fs::read(&target).unwrap();
    let saved = fs::read(dir.path().join("saved.img")).unwrap();
    assert!(written[..saved.len()] == saved, "must write the file held by preflight, not its substituted pathname");
}

#[test]
fn overlay_replacement_after_validation_cannot_change_staged_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let overlay = dir.path().join("panel.dtbo");
    fs::write(&overlay, b"validated").unwrap();
    let inputs = validate_flash_inputs(image.to_str().unwrap(), overlay.to_str().unwrap()).unwrap();
    fs::rename(&overlay, dir.path().join("validated.dtbo")).unwrap();
    fs::write(&overlay, b"replacement").unwrap();
    let staged = crate::preflight::stage_overlay(inputs.overlay).unwrap().unwrap();
    assert_eq!(fs::read(staged.path()).unwrap(), b"validated");
}

// ---------------------------------------------------------------------------
// Regressions from the external review probes. Each reproduces a case that
// fa9d0de accepted; every target here is a regular file, never a device.
// ---------------------------------------------------------------------------

fn helper(image: &Path, target: &Path, progress: &Path) -> i32 {
    // As the GUI does: open once, pass that descriptor and its identity.
    let file = File::open(image).unwrap();
    let id = crate::flashwrite::image_identity(&file).unwrap();
    let args = [id, target.to_string_lossy().into_owned(), progress.to_string_lossy().into_owned()];
    crate::flashwrite::entry_with_image(file, &args)
}

#[test]
fn helper_rejects_one_byte_image_before_touching_target() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("corrupt.img");
    let target = dir.path().join("target.img");
    let original = vec![0xa5; 3 * 1024 * 1024];
    fs::write(&image, [0x42]).unwrap();
    fs::write(&target, &original).unwrap();
    assert!(validate_flash_inputs(image.to_str().unwrap(), "").is_err());
    assert_ne!(helper(&image, &target, &dir.path().join("progress")), 0);
    assert!(fs::read(&target).unwrap() == original);
}

#[test]
fn helper_rejects_image_without_archr_partition_layout() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("plain.img");
    let target = dir.path().join("target.img");
    // Right size and alignment, valid signature, but no partitions.
    let mut bytes = vec![0u8; 16 * 1024 * 1024];
    bytes[510] = 0x55;
    bytes[511] = 0xaa;
    fs::write(&image, &bytes).unwrap();
    let original = vec![0xa5; 20 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    assert_ne!(helper(&image, &target, &dir.path().join("progress")), 0);
    assert!(fs::read(&target).unwrap() == original);
}

#[test]
fn helper_rejects_image_larger_than_target_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("image.img");
    let target = dir.path().join("small-target.img");
    crate::test_support::valid_image(&image, 16 * 1024 * 1024);
    let original = vec![0xa5; 3 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    assert_ne!(helper(&image, &target, &dir.path().join("progress")), 0);
    // A file-backed target must not have been extended or overwritten.
    assert!(fs::read(&target).unwrap() == original);
}

#[test]
fn rawwriter_rejects_unknown_capacity_of_non_file_target() {
    // A capacity the writer cannot determine is a refusal, not "assume it fits".
    assert!(crate::preflight::validate_capacity(16 * 1024 * 1024, None, 512).is_err());
    assert!(crate::preflight::validate_capacity(16 * 1024 * 1024, Some(16 * 1024 * 1024), 512).is_ok());
    assert!(crate::preflight::validate_capacity(16 * 1024 * 1024, Some(16 * 1024 * 1024 - 512), 512).is_err());
    // O_DIRECT pads the tail to 4 KiB; that padding must also fit.
    assert!(crate::preflight::validate_capacity(16 * 1024 * 1024 + 512, Some(16 * 1024 * 1024 + 512), 4096).is_err());
}

#[test]
fn image_truncated_after_preflight_does_not_touch_target() {
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let inputs = validate_flash_inputs(image.to_str().unwrap(), "").unwrap();
    let mut prepared = PreparedImage::from_file(inputs.image, image.clone()).unwrap();
    // Same inode, changed in place: the retained descriptor must notice.
    OpenOptions::new().write(true).open(&image).unwrap().set_len(1).unwrap();
    let target = dir.path().join("target.img");
    let original = vec![0xa5; 45 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let mut dev = OpenOptions::new().read(true).write(true).open(&target).unwrap();
    assert!(write_prepared(&mut dev, &mut prepared, Some(original.len() as u64), |_| {}).is_err());
    assert!(fs::read(&target).unwrap() == original, "no wipe before a successful first read");
}

#[test]
fn compressed_retry_never_reuses_output_of_failed_decompression() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw.img");
    crate::test_support::valid_image(&raw, 16 * 1024 * 1024);
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&fs::read(&raw).unwrap()).unwrap();
    let mut bytes = enc.finish().unwrap();
    let crc_at = bytes.len() - 8;
    bytes[crc_at] ^= 1;
    let archive = dir.path().join("corrupt.img.gz");
    fs::write(&archive, &bytes).unwrap();
    let cache = dir.path().join("cache");
    for _ in 0..2 {
        let inputs = validate_flash_inputs(archive.to_str().unwrap(), "").unwrap();
        assert!(crate::image_cache::prepare(inputs.image, &archive, &cache).is_err());
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0, "failed output must be removed");
    }
}

#[test]
fn linux_helper_writes_the_validated_image_even_if_its_path_is_replaced() {
    // Validate A, then put B (also a valid ArchR layout) at the same path.
    // The helper must write A, the file whose descriptor it was given.
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("selected.img");
    let b = dir.path().join("replacement.img");
    let target = dir.path().join("target.img");
    let progress = dir.path().join("progress");
    crate::test_support::valid_image(&a, 16 * 1024 * 1024);
    crate::test_support::valid_image(&b, 16 * 1024 * 1024);
    for (path, marker) in [(&a, b'A'), (&b, b'B')] {
        let mut file = OpenOptions::new().write(true).open(path).unwrap();
        file.seek(SeekFrom::Start(1024)).unwrap();
        file.write_all(&[marker]).unwrap();
    }
    let inputs = validate_flash_inputs(a.to_str().unwrap(), "").unwrap();
    let prepared = PreparedImage::from_file(inputs.image, a.clone()).unwrap();
    let id = crate::flashwrite::image_identity(&prepared.file).unwrap();
    fs::rename(&b, &a).unwrap();
    File::create(&target).unwrap().set_len(20 * 1024 * 1024).unwrap();
    let args = [id.clone(), target.to_string_lossy().into_owned(), progress.to_string_lossy().into_owned()];
    assert_eq!(crate::flashwrite::entry_with_image(prepared.file.try_clone().unwrap(), &args), 0);
    let written = fs::read(&target).unwrap();
    assert_eq!(written[1024], b'A', "helper wrote the replacement, not the validated image");

    // A descriptor that is not the validated file is refused before any write.
    let original = vec![0xa5; 20 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let other = File::open(&a).unwrap(); // now B
    assert_ne!(crate::flashwrite::entry_with_image(other, &args), 0);
    assert!(fs::read(&target).unwrap() == original);
}

#[test]
fn linux_helper_refuses_a_writable_image_descriptor() {
    // The decompressed cache is opened O_RDWR. The helper must refuse it
    // unless the GUI handed over the read-only reopening.
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.img");
    let progress = dir.path().join("progress");
    let cached = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    crate::test_support::valid_image(cached.path(), 16 * 1024 * 1024);
    let original = vec![0xa5; 20 * 1024 * 1024];
    fs::write(&target, &original).unwrap();
    let id = crate::flashwrite::image_identity(cached.as_file()).unwrap();
    let args = [id, target.to_string_lossy().into_owned(), progress.to_string_lossy().into_owned()];
    assert_ne!(crate::flashwrite::entry_with_image(cached.as_file().try_clone().unwrap(), &args), 0);
    assert!(fs::read(&target).unwrap() == original);
    let read_only = crate::flashwrite::read_only_descriptor(cached.as_file()).unwrap();
    assert_eq!(crate::flashwrite::entry_with_image(read_only, &args), 0);
}

// ---- AISLPC (RK3562): one image, one extlinux config per board ----

const AISLPC_DEFAULT_CONF: &[u8] = b"FDT /dtbs/rk3562-aislpc-rg43v-pro.dtb\n# default\n";

fn aislpc_conf(board: &str) -> Vec<u8> {
    format!("FDT /dtbs/rk3562-aislpc-{}.dtb\n", board).into_bytes()
}

/// Boot FAT laid out like the AISLPC release image: KERNEL, one DTB per
/// screen, extlinux.conf (RG43V PRO 1024x768) plus extlinux.conf.<board>
/// for every board, a README, and no overlays directory.
fn aislpc_boot_image(dir: &Path) -> PathBuf {
    let path = boot_image(dir);
    let img = OpenOptions::new().read(true).write(true).open(&path).unwrap();
    let mut slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
    fatfs::format_volume(
        &mut slice,
        fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32),
    )
    .unwrap();
    slice.seek(SeekFrom::Start(0)).unwrap();
    let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
    {
        let root = fat.root_dir();
        root.create_file("KERNEL").unwrap().write_all(&[0x4b; 100_000]).unwrap();
        let dtbs = root.create_dir("dtbs").unwrap();
        let extlinux = root.create_dir("extlinux").unwrap();
        extlinux.create_file("extlinux.conf").unwrap().write_all(AISLPC_DEFAULT_CONF).unwrap();
        extlinux.create_file("README.txt").unwrap().write_all(b"copy one over extlinux.conf").unwrap();
        for (i, board) in crate::console::AISLPC_BOARDS.iter().enumerate() {
            dtbs.create_file(&format!("rk3562-aislpc-{}.dtb", board))
                .unwrap()
                .write_all(&vec![i as u8 + 1; 30_000 + i * 1_000])
                .unwrap();
            extlinux
                .create_file(&format!("extlinux.conf.{}", board))
                .unwrap()
                .write_all(&aislpc_conf(board))
                .unwrap();
        }
    }
    fat.unmount().unwrap();
    path
}

/// Every file of the boot FAT with its contents, keyed by path.
fn boot_tree(image: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk<T: fatfs::ReadWriteSeek>(
        dir: fatfs::Dir<'_, T>,
        prefix: &str,
        out: &mut std::collections::BTreeMap<String, Vec<u8>>,
    ) {
        for entry in dir.iter() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let path = format!("{}{}", prefix, name);
            if entry.is_dir() {
                walk(entry.to_dir(), &format!("{}/", path), out);
            } else {
                let mut bytes = Vec::new();
                entry.to_file().read_to_end(&mut bytes).unwrap();
                out.insert(path, bytes);
            }
        }
    }
    let img = File::open(image).unwrap();
    let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
    let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
    let mut out = std::collections::BTreeMap::new();
    walk(fat.root_dir(), "", &mut out);
    out
}

#[test]
fn aislpc_board_changes_only_extlinux_conf() {
    for board in crate::console::AISLPC_BOARDS {
        let dir = tempfile::tempdir().unwrap();
        let image = aislpc_boot_image(dir.path());
        validate_flash_inputs(image.to_str().unwrap(), "").unwrap();
        let mut want = boot_tree(&image);
        patch_boot_partition(&image, Path::new(""), board).unwrap();
        want.insert("extlinux/extlinux.conf".into(), aislpc_conf(board));
        // No variant marker, no overlays directory, no backup: the
        // extlinux.conf contents are the only difference.
        assert_eq!(boot_tree(&image), want, "{board}");
    }
}

#[test]
fn aislpc_board_refuses_an_image_without_its_config() {
    // An R36S image picked for an AISLPC console carries no
    // extlinux.conf.<board>: flashing it would boot the wrong board.
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let before = boot_tree(&image);
    let err = patch_boot_partition(&image, Path::new(""), "rg52-mini").unwrap_err();
    assert!(err.contains("err:image_no_board_config"), "{err}");
    assert!(err.contains("extlinux.conf.rg52-mini"), "{err}");
    assert_eq!(boot_tree(&image), before);
}

#[test]
fn rg43h_requires_its_own_config_even_when_the_default_is_present() {
    for missing_dir in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let image = aislpc_boot_image(dir.path());
        let img = OpenOptions::new().read(true).write(true).open(&image).unwrap();
        let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
        let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
        {
            let root = fat.root_dir();
            if missing_dir {
                root.rename("extlinux", &root, "other").unwrap();
            } else {
                root.remove("extlinux/extlinux.conf.rg43h-pro").unwrap();
            }
        }
        fat.unmount().unwrap();
        let before = boot_tree(&image);
        let err = patch_boot_partition(&image, Path::new(""), "rg43h-pro").unwrap_err();
        assert!(err.contains("err:image_no_board_config extlinux/extlinux.conf.rg43h-pro"), "{err}");
        assert_eq!(boot_tree(&image), before);
    }
}

#[test]
fn game_console_on_aislpc_layout_keeps_its_default_config() {
    // Original/clone never touch extlinux.conf.
    let dir = tempfile::tempdir().unwrap();
    let image = aislpc_boot_image(dir.path());
    patch_boot_partition(&image, Path::new(""), "original").unwrap();
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf"), AISLPC_DEFAULT_CONF);
}

// ---- R36 Ultra: original image, eeclone DTB, extlinux.conf.eeclone ----

#[test]
fn r36ultra_adds_missing_eeclone_files_and_switches() {
    // Images up to 3.2.0 ship neither file: the bundled ones go in, then
    // extlinux.conf becomes the eeclone config with a backup.
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let mut want = boot_tree(&image);
    patch_boot_partition(&image, Path::new(""), "r36ultra").unwrap();
    let files = crate::console::bundled_boot_files("r36ultra");
    for f in files {
        want.insert(f.path.into(), f.bytes.to_vec());
    }
    want.insert("variant".into(), b"r36ultra".to_vec());
    want.insert("extlinux/extlinux.conf.bak".into(), b"default config".to_vec());
    want.insert("extlinux/extlinux.conf".into(), files[1].bytes.to_vec());
    assert_eq!(boot_tree(&image), want);
}

#[test]
fn r36ultra_keeps_the_image_own_eeclone_files() {
    // A newer image carries its own DTB and config: they win.
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    {
        let img = OpenOptions::new().read(true).write(true).open(&image).unwrap();
        let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
        let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
        let root = fat.root_dir();
        root.create_dir("dtbs").unwrap()
            .create_file("rk3326-gameconsole-eeclone.dtb").unwrap()
            .write_all(b"image dtb").unwrap();
        root.open_dir("extlinux").unwrap()
            .create_file("extlinux.conf.eeclone").unwrap()
            .write_all(b"image eeclone config").unwrap();
        drop(root);
        fat.unmount().unwrap();
    }
    patch_boot_partition(&image, Path::new(""), "r36ultra").unwrap();
    assert_eq!(boot_file(&image, "dtbs/rk3326-gameconsole-eeclone.dtb"), b"image dtb");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf.eeclone"), b"image eeclone config");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf"), b"image eeclone config");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf.bak"), b"default config");
}

// ---- XF35H: clone image, its own DTB, extlinux.conf.xf35h ----

#[test]
fn xf35h_adds_missing_files_and_switches_without_an_overlay() {
    // Released clone images ship neither file in /flash: the bundled ones
    // go in, then extlinux.conf becomes the XF35H config with a backup.
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    let mut want = boot_tree(&image);
    patch_boot_partition(&image, Path::new(""), "xf35h").unwrap();
    let files = crate::console::bundled_boot_files("xf35h");
    for f in files {
        want.insert(f.path.into(), f.bytes.to_vec());
    }
    want.insert("variant".into(), b"xf35h".to_vec());
    want.insert("extlinux/extlinux.conf.bak".into(), b"default config".to_vec());
    want.insert("extlinux/extlinux.conf".into(), files[1].bytes.to_vec());
    assert_eq!(boot_tree(&image), want);
}

#[test]
fn xf35h_keeps_the_image_own_files() {
    // A newer image carrying its own DTB and config wins.
    let dir = tempfile::tempdir().unwrap();
    let image = boot_image(dir.path());
    {
        let img = OpenOptions::new().read(true).write(true).open(&image).unwrap();
        let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
        let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
        let root = fat.root_dir();
        root.create_dir("dtbs").unwrap()
            .create_file("rk3326-gameconsole-xf35h.dtb").unwrap()
            .write_all(b"image dtb").unwrap();
        root.open_dir("extlinux").unwrap()
            .create_file("extlinux.conf.xf35h").unwrap()
            .write_all(b"image xf35h config").unwrap();
        drop(root);
        fat.unmount().unwrap();
    }
    patch_boot_partition(&image, Path::new(""), "xf35h").unwrap();
    assert_eq!(boot_file(&image, "dtbs/rk3326-gameconsole-xf35h.dtb"), b"image dtb");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf.xf35h"), b"image xf35h config");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf"), b"image xf35h config");
    assert_eq!(boot_file(&image, "extlinux/extlinux.conf.bak"), b"default config");
}

#[test]
fn windows_requires_the_selected_config_and_its_device_tree_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = aislpc_boot_image(dir.path());
    let check = |model| crate::windows_boot::check(&mut File::open(&path).unwrap(), model);
    assert!(check("g350").unwrap_err().contains("extlinux.conf.g350"));
    assert!(check("rg52-mini").unwrap_err().contains("rk3562-aislpc-rg52-mini.dtb"));
    let put = |name: &str, bytes: &[u8]| {
        let img = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        let slice = fscommon::StreamSlice::new(img, BOOT_START, BOOT_START + BOOT_SIZE).unwrap();
        let fat = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).unwrap();
        {
            let mut file = fat.root_dir().create_file(name).unwrap();
            file.truncate().unwrap();
            file.write_all(bytes).unwrap();
        }
        fat.unmount().unwrap();
    };
    let dtb = crate::console::bundled_boot_files("r36ultra")[0].bytes;
    put("dtbs/rk3562-aislpc-rg52-mini.dtb", dtb);
    let original = boot_tree(&path);
    check("rg52-mini").unwrap();
    assert_eq!(boot_tree(&path), original);
    for malformed in ["", "# FDT /dtbs/foo.dtb", "FDT /dtbs/missing.dtb", "FDT /dtbs/../KERNEL"] {
        put("extlinux/extlinux.conf.rg52-mini", malformed.as_bytes());
        assert!(check("rg52-mini").unwrap_err().starts_with("err:image_no_board_config"));
    }
}

#[test]
fn windows_boot_preflight_keeps_the_ultra_fallback_and_optional_soysauce() {
    let dir = tempfile::tempdir().unwrap();
    let path = boot_image(dir.path());
    let mut file = File::open(&path).unwrap();
    for variant in ["r36ultra", "xf35h", "soysauce", "original", "clone"] {
        crate::windows_boot::check(&mut file, variant).unwrap();
        assert_eq!(file.stream_position().unwrap(), 0);
    }
}
