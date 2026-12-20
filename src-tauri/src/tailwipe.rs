// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 ArchR
//
// The end of the card, zeroed on every write. A card that held a GPT system
// before (dArkOS and others) keeps that system's backup GPT header in its
// last sector; the image (msdos) never reaches it, and Rockchip U-Boot
// restores the primary GPT from it at the first boot. The card then reads
// as a "hybrid MBR" and Windows refuses to mount ARCHR_ROMS. No std beyond
// core, so `rustc --test` checks it without the Tauri stack.

const MIB: u64 = 1024 * 1024;

/// The last MiB of a `capacity`-byte target, as (offset, length): the
/// offset aligned down to `align` (the writer's block size, 512 or 4096),
/// the length running to the true last byte, so a card whose size is not
/// a MiB multiple still has its final sector covered. None when that range
/// would reach into the image's `image_size` bytes (rounded up to `align`):
/// a target barely larger than the image has no unused tail.
pub(crate) fn tail_wipe_range(capacity: u64, image_size: u64, align: u64) -> Option<(u64, u64)> {
    if align == 0 || capacity < MIB {
        return None;
    }
    let off = (capacity - MIB) / align * align;
    let image_end = image_size.checked_add(align - 1)? / align * align;
    if off < image_end {
        return None;
    }
    // Whole 512-byte sectors only: raw handles reject partial writes.
    let len = (capacity - off) / 512 * 512;
    (len > 0).then_some((off, len))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SECTOR: u64 = 512;

    #[test]
    fn covers_the_true_last_sector() {
        // A 64 GB card whose size is not a MiB multiple.
        let size = 124_735_489 * SECTOR;
        let (off, len) = tail_wipe_range(size, 6 * 1024 * MIB, 4096).unwrap();
        assert_eq!(off + len, size);
        assert!(len >= MIB && len < MIB + 4096);
        assert_eq!(off % 4096, 0);
        assert_eq!(len % SECTOR, 0);
    }

    #[test]
    fn mib_multiple_is_exactly_the_last_mib() {
        assert_eq!(tail_wipe_range(9 * MIB, 8 * MIB, 512), Some((8 * MIB, MIB)));
        assert_eq!(tail_wipe_range(64 * MIB, MIB, 4096), Some((63 * MIB, MIB)));
    }

    #[test]
    fn never_touches_the_image() {
        assert_eq!(tail_wipe_range(8 * MIB, 8 * MIB, 512), None);
        assert_eq!(tail_wipe_range(8 * MIB, 7 * MIB + 1, 512), None);
        // the image padded up to the block size counts as image
        assert_eq!(tail_wipe_range(9 * MIB, 8 * MIB + 1, 4096), None);
        assert_eq!(tail_wipe_range(MIB / 2, 0, 512), None);
    }
}
