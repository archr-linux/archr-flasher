//! What each selectable console needs from the flasher: which release
//! image it boots, whether it takes a panel overlay, and which
//! extlinux.conf it boots with.
//!
//! Game Console (R36S family): original/clone images, a mipi-panel.dtbo
//! from the web generator and a `variant` marker on the boot partition.
//! Soysauce boots the original image with extlinux.conf.soysauce, the
//! BatleXP G350 the clone image with extlinux.conf.g350, the R36 Ultra
//! (GR36-MB board) the original image with extlinux.conf.eeclone, and the
//! XiFan XF35H the clone image with extlinux.conf.xf35h (its own device
//! tree carries the screen, so it takes no overlay).
//!
//! AISLPC (RK3562): one image for every model. Each screen has its own
//! device tree and its own extlinux.conf.<board> on the boot partition;
//! selecting the console only copies that file over extlinux.conf. No
//! overlay, no variant marker.

/// Image family of a release asset: the marker in its file name.
pub const FAMILY_ORIGINAL: &str = "original";
pub const FAMILY_CLONE: &str = "clone";
pub const FAMILY_AISLPC: &str = "aislpc";

/// AISLPC console ids, as the frontend sends them. The id is also the
/// suffix of the board's extlinux config (extlinux.conf.<id>).
pub const AISLPC_BOARDS: &[&str] = &["rg43v-pro", "rg43h-pro", "rg52-mini"];

pub fn is_aislpc(console: &str) -> bool {
    AISLPC_BOARDS.contains(&console)
}

/// Release image family a console (or a family name) boots.
pub fn image_family(console: &str) -> Option<&'static str> {
    match console {
        "original" | "soysauce" | "r36ultra" => Some(FAMILY_ORIGINAL),
        "clone" | "g350" | "xf35h" => Some(FAMILY_CLONE),
        FAMILY_AISLPC => Some(FAMILY_AISLPC),
        c if is_aislpc(c) => Some(FAMILY_AISLPC),
        _ => None,
    }
}

/// Consoles the flash command accepts.
pub fn is_known_console(console: &str) -> bool {
    matches!(
        console,
        "original" | "clone" | "soysauce" | "g350" | "r36ultra" | "xf35h"
    ) || is_aislpc(console)
}

/// Consoles whose device tree already carries the screen take no panel
/// overlay: the AISLPC boards, and the XF35H, whose extlinux.conf.xf35h
/// has no FDTOVERLAYS line.
pub fn takes_overlay(console: &str) -> bool {
    !is_aislpc(console) && console != "xf35h"
}

/// The R36S family keeps its `variant` marker on the boot partition.
pub fn writes_variant_file(console: &str) -> bool {
    !is_aislpc(console)
}

/// extlinux config to copy over extlinux.conf, and whether its absence is
/// an error. Soysauce tolerates older images that ship without the
/// alternate config; an AISLPC image without the board's config is the
/// wrong image and must not be flashed as if it were configured.
/// Soysauce also keeps the replaced config as extlinux.conf.bak. AISLPC
/// does not: every board config stays on the card, so switching back is
/// one copy, and nothing but extlinux.conf changes.
pub struct ExtlinuxSwitch {
    pub source: String,
    pub required: bool,
    pub backup: bool,
}

pub fn extlinux_switch(console: &str) -> Option<ExtlinuxSwitch> {
    if console == "soysauce" {
        return Some(ExtlinuxSwitch {
            source: "extlinux.conf.soysauce".into(),
            required: false,
            backup: true,
        });
    }
    // The G350 boots only with its own device tree, which U-Boot does not
    // pick by itself; an image without extlinux.conf.g350 (before 3.2.0)
    // cannot boot it, so it is required.
    if console == "g350" {
        return Some(ExtlinuxSwitch {
            source: "extlinux.conf.g350".into(),
            required: true,
            backup: true,
        });
    }
    // The R36 Ultra boots the original image with the eeclone device tree,
    // which the original boot.ini never picks. Images up to 3.2.0 ship
    // neither the DTB nor the config: bundled_boot_files adds them first,
    // so the switch always finds its source.
    if console == "r36ultra" {
        return Some(ExtlinuxSwitch {
            source: "extlinux.conf.eeclone".into(),
            required: true,
            backup: true,
        });
    }
    // The XF35H reads the same ADC as other clones, so U-Boot never picks
    // its device tree. Released clone images ship neither the DTB in /flash
    // nor the config: bundled_boot_files adds both first.
    if console == "xf35h" {
        return Some(ExtlinuxSwitch {
            source: "extlinux.conf.xf35h".into(),
            required: true,
            backup: true,
        });
    }
    if is_aislpc(console) {
        return Some(ExtlinuxSwitch {
            source: format!("extlinux.conf.{}", console),
            required: true,
            backup: false,
        });
    }
    None
}

/// A file the flasher carries for a console whose image may lack it,
/// written to the boot partition only when the image has none: a newer
/// image's own copy always wins.
pub struct BootFile {
    pub path: &'static str,
    pub bytes: &'static [u8],
}

const R36ULTRA_FILES: &[BootFile] = &[
    BootFile {
        path: "dtbs/rk3326-gameconsole-eeclone.dtb",
        bytes: include_bytes!("../assets/r36ultra/rk3326-gameconsole-eeclone.dtb"),
    },
    BootFile {
        path: "extlinux/extlinux.conf.eeclone",
        bytes: include_bytes!("../assets/r36ultra/extlinux.conf.eeclone"),
    },
];

// The XF35H device tree without its rumble motor: the motor is a pwm-gpio
// PWM, a driver the released images' kernels lack, and the joypad waits
// for that PWM forever (no buttons). The first update brings a kernel that
// has it and replaces this file with the full device tree.
const XF35H_FILES: &[BootFile] = &[
    BootFile {
        path: "dtbs/rk3326-gameconsole-xf35h.dtb",
        bytes: include_bytes!("../assets/xf35h/rk3326-gameconsole-xf35h.dtb"),
    },
    BootFile {
        path: "extlinux/extlinux.conf.xf35h",
        bytes: include_bytes!("../assets/xf35h/extlinux.conf.xf35h"),
    },
];

/// Boot files to add when missing, before the extlinux switch.
pub fn bundled_boot_files(console: &str) -> &'static [BootFile] {
    match console {
        "r36ultra" => R36ULTRA_FILES,
        "xf35h" => XF35H_FILES,
        _ => &[],
    }
}

/// Refuse a flash request the console cannot boot: an unknown console, or
/// a panel overlay for a console that takes none (AISLPC boards and the
/// XF35H: the screen comes from the console's own device tree).
pub fn check_flash_request(console: &str, overlay_path: &str) -> Result<(), String> {
    if !is_known_console(console) {
        return Err(format!("Unknown console '{}'", console));
    }
    if !takes_overlay(console) && !overlay_path.trim().is_empty() {
        return Err(format!("{} takes no panel overlay", console));
    }
    Ok(())
}

/// Pick the image asset of a family among release asset names.
/// Asset names seen so far:
///   v1: ArchR-R36S-YYYYMMDD.img.gz / ArchR-R36S-clone-YYYYMMDD.img.gz
///   v2: ArchR-R36S.aarch64-YYYYMMDD-original.img.gz / ...-clone.img.gz
///   AISLPC: ArchR-RK3562.aarch64-YYYYMMDD-aislpc.img.gz
pub fn pick_image_asset<'a, I>(names: I, family: &str) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a str>,
{
    names.into_iter().find(|name| {
        let is_image = name.ends_with(".img.xz") || name.ends_with(".img.gz");
        if !is_image {
            return false;
        }
        let aislpc = name.contains("-aislpc");
        match family {
            FAMILY_AISLPC => aislpc,
            FAMILY_CLONE => name.contains("-clone") && !aislpc,
            FAMILY_ORIGINAL => name.starts_with("ArchR-R36S") && !name.contains("-clone") && !aislpc,
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE_3_1_1: &[&str] = &[
        "ArchR-R36S.aarch64-20261201-original.img.gz",
        "ArchR-R36S.aarch64-20261201-original.img.gz.sha256",
        "ArchR-R36S.aarch64-20261201-clone.img.gz",
        "ArchR-R36S.aarch64-20261201-clone.img.gz.sha256",
        "ArchR-RK3562.aarch64-20261201-aislpc.img.gz",
        "ArchR-RK3562.aarch64-20261201-aislpc.img.gz.sha256",
    ];

    fn pick(names: &[&'static str], console: &str) -> Option<&'static str> {
        pick_image_asset(names.iter().copied(), image_family(console)?)
    }

    #[test]
    fn game_consoles_pick_original_or_clone() {
        assert_eq!(pick(RELEASE_3_1_1, "original"), Some("ArchR-R36S.aarch64-20261201-original.img.gz"));
        assert_eq!(pick(RELEASE_3_1_1, "soysauce"), Some("ArchR-R36S.aarch64-20261201-original.img.gz"));
        assert_eq!(pick(RELEASE_3_1_1, "clone"), Some("ArchR-R36S.aarch64-20261201-clone.img.gz"));
        assert_eq!(pick(RELEASE_3_1_1, "g350"), Some("ArchR-R36S.aarch64-20261201-clone.img.gz"));
        assert_eq!(pick(RELEASE_3_1_1, "r36ultra"), Some("ArchR-R36S.aarch64-20261201-original.img.gz"));
        assert_eq!(pick(RELEASE_3_1_1, "xf35h"), Some("ArchR-R36S.aarch64-20261201-clone.img.gz"));
    }

    #[test]
    fn every_aislpc_board_picks_the_aislpc_image() {
        for board in AISLPC_BOARDS {
            assert_eq!(pick(RELEASE_3_1_1, board), Some("ArchR-RK3562.aarch64-20261201-aislpc.img.gz"), "{board}");
        }
        assert_eq!(pick(RELEASE_3_1_1, "aislpc"), Some("ArchR-RK3562.aarch64-20261201-aislpc.img.gz"));
    }

    #[test]
    fn aislpc_image_never_stands_in_for_a_game_console() {
        // Asset order must not matter: the AISLPC image listed first.
        let names = ["ArchR-RK3562.aarch64-20261201-aislpc.img.gz", "ArchR-R36S.aarch64-20261201-clone.img.gz"];
        assert_eq!(pick(&names, "original"), None);
        assert_eq!(pick(&names, "clone"), Some("ArchR-R36S.aarch64-20261201-clone.img.gz"));
    }

    #[test]
    fn release_without_aislpc_has_no_image_for_aislpc() {
        // v3.1.0 and earlier: only the R36S images.
        let names = &RELEASE_3_1_1[..4];
        for board in AISLPC_BOARDS {
            assert_eq!(pick(names, board), None);
        }
    }

    #[test]
    fn v1_names_still_match() {
        let names = ["ArchR-R36S-20250101.img.gz", "ArchR-R36S-clone-20250101.img.gz"];
        assert_eq!(pick(&names, "original"), Some("ArchR-R36S-20250101.img.gz"));
        assert_eq!(pick(&names, "clone"), Some("ArchR-R36S-clone-20250101.img.gz"));
    }

    #[test]
    fn unknown_console_has_no_family() {
        assert_eq!(image_family("rg35xx"), None);
        assert!(!is_known_console("rg35xx"));
        assert!(!is_known_console("aislpc"), "the family is not a console");
        assert!(!is_known_console("rg43v-pro-1024x600"), "no such official model");
        assert!(is_known_console("g350"));
        assert!(is_known_console("r36ultra"));
        assert!(is_known_console("xf35h"));
        assert_eq!(image_family("xf35h"), Some(FAMILY_CLONE));
        assert!(is_known_console("rg43h-pro"));
        assert_eq!(image_family("rg43h-pro"), Some(FAMILY_AISLPC));
    }

    #[test]
    fn extlinux_switch_per_console() {
        assert!(extlinux_switch("original").is_none());
        assert!(extlinux_switch("clone").is_none());
        let s = extlinux_switch("soysauce").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.soysauce", false, true));
        let s = extlinux_switch("rg52-mini").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.rg52-mini", true, false));
        let s = extlinux_switch("rg43h-pro").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.rg43h-pro", true, false));
        let s = extlinux_switch("g350").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.g350", true, true));
        let s = extlinux_switch("r36ultra").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.eeclone", true, true));
        let s = extlinux_switch("xf35h").unwrap();
        assert_eq!((s.source.as_str(), s.required, s.backup), ("extlinux.conf.xf35h", true, true));
        assert!(extlinux_switch("rg43v-pro-1024x600").is_none(), "no such official model");
    }

    #[test]
    fn aislpc_flash_refuses_an_overlay() {
        assert!(check_flash_request("rg52-mini", "").is_ok());
        assert!(check_flash_request("rg52-mini", "  ").is_ok());
        assert!(check_flash_request("rg52-mini", "/home/u/mipi-panel.dtbo").is_err());
        assert!(check_flash_request("original", "/home/u/mipi-panel.dtbo").is_ok());
        assert!(check_flash_request("aislpc", "").is_err());
    }

    #[test]
    fn xf35h_takes_no_overlay_but_writes_the_variant_marker() {
        assert!(!takes_overlay("xf35h"));
        assert!(check_flash_request("xf35h", "").is_ok());
        assert!(check_flash_request("xf35h", "/home/u/mipi-panel.dtbo").is_err());
        assert!(writes_variant_file("xf35h"));
        for console in ["original", "clone", "soysauce", "g350", "r36ultra"] {
            assert!(takes_overlay(console), "{console}");
        }
        for board in AISLPC_BOARDS {
            assert!(!takes_overlay(board));
        }
    }

    #[test]
    fn only_game_consoles_write_the_variant_marker() {
        assert!(writes_variant_file("original"));
        assert!(writes_variant_file("soysauce"));
        assert!(writes_variant_file("g350"));
        assert!(writes_variant_file("r36ultra"));
        for board in AISLPC_BOARDS {
            assert!(!writes_variant_file(board));
        }
    }

    #[test]
    fn only_r36ultra_and_xf35h_bundle_boot_files() {
        let files = bundled_boot_files("r36ultra");
        let paths: Vec<_> = files.iter().map(|f| f.path).collect();
        assert_eq!(paths, ["dtbs/rk3326-gameconsole-eeclone.dtb", "extlinux/extlinux.conf.eeclone"]);
        // The switch reads the bundled config, which boots the eeclone DTB
        // with the panel overlay.
        let conf = std::str::from_utf8(files[1].bytes).unwrap();
        assert!(conf.contains("\n  FDT /dtbs/rk3326-gameconsole-eeclone.dtb\n"), "{conf}");
        assert!(conf.contains("FDTOVERLAYS /overlays/mipi-panel.dtbo"), "{conf}");
        assert!(!conf.contains("@EXTRA_CMDLINE@"), "{conf}");
        assert_eq!(&files[0].bytes[..4], &[0xd0, 0x0d, 0xfe, 0xed], "not a DTB");
        for console in ["original", "clone", "soysauce", "g350", "rg43v-pro", "rg43h-pro", "rg52-mini"] {
            assert!(bundled_boot_files(console).is_empty(), "{console}");
        }
    }

    #[test]
    fn xf35h_bundles_its_dtb_and_a_config_with_only_that_dtb() {
        let files = bundled_boot_files("xf35h");
        let paths: Vec<_> = files.iter().map(|f| f.path).collect();
        assert_eq!(paths, ["dtbs/rk3326-gameconsole-xf35h.dtb", "extlinux/extlinux.conf.xf35h"]);
        // U-Boot must load exactly this DTB: no FDTDIR to fall back on and
        // no panel overlay on top of it.
        let conf = std::str::from_utf8(files[1].bytes).unwrap();
        assert!(conf.contains("\n  FDT /dtbs/rk3326-gameconsole-xf35h.dtb\n"), "{conf}");
        assert!(!conf.contains("FDTDIR"), "{conf}");
        assert!(!conf.contains("FDTOVERLAYS"), "{conf}");
        assert!(!conf.contains("@EXTRA_CMDLINE@"), "{conf}");
        assert!(conf.contains("uboot.hwid_adc=${hwid_adc}"), "{conf}");
        let dtb = files[0].bytes;
        assert_eq!(&dtb[..4], &[0xd0, 0x0d, 0xfe, 0xed], "not a DTB");
        assert!(dtb.windows(11).any(|w| w == b"XiFan XF35H"), "not the XF35H device tree");
    }
}
