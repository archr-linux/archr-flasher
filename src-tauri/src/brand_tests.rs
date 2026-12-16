// SPDX-License-Identifier: GPL-2.0-or-later
//! The name people read is ArcherOS: the window, the page, every locale,
//! the file dialog and the errors the app shows. What installs and updates
//! the app stays as it was: productName (the Windows install folder, its
//! uninstall key, the MSI upgrade code, the deb package and the .app name
//! all come from it, so changing it would leave 1.5.x installs behind) and
//! the bundle identifier. Image names keep their ArchR- prefix (console.rs).

const CONF: &str = include_str!("../tauri.conf.json");
const HTML: &str = include_str!("../../src/index.html");
const MAIN_JS: &str = include_str!("../../src/main.js");
const PREFLIGHT: &str = include_str!("preflight.rs");
const FLASH_LINUX: &str = include_str!("flash_linux.rs");
const LOCALES: [(&str, &str); 5] = [
    ("en", include_str!("../../src/i18n/en.json")),
    ("es", include_str!("../../src/i18n/es.json")),
    ("pt-BR", include_str!("../../src/i18n/pt-BR.json")),
    ("ru", include_str!("../../src/i18n/ru.json")),
    ("zh", include_str!("../../src/i18n/zh.json")),
];

/// The string value of the first `"KEY": "..."` in TEXT (no JSON crate,
/// so this file also runs alone: `rustc --test brand_tests.rs`).
fn value<'a>(text: &'a str, key: &str) -> &'a str {
    let pat = format!("\"{key}\": \"");
    let at = text.find(&pat).unwrap_or_else(|| panic!("no {key}")) + pat.len();
    let rest = &text[at..];
    &rest[..rest.find('"').expect("closing quote")]
}

/// "Arch R" or "ArchR" as a word in TEXT, the identifiers taken out.
fn old_name(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| {
            let l = l.replace("overlay_not_archr", "").replace("ArchR-", "");
            l.contains("Arch R") || l.split(|c: char| !c.is_alphanumeric()).any(|w| w == "ArchR")
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn window_title_says_archeros() {
    assert_eq!(value(CONF, "title"), "ArcherOS Flasher");
}

#[test]
fn install_identity_unchanged() {
    assert_eq!(value(CONF, "productName"), "Arch R Flasher", "productName names the install folder and keys");
    assert_eq!(value(CONF, "identifier"), "com.archr.flasher");
}

#[test]
fn page_says_archeros() {
    assert!(HTML.contains("<title>ArcherOS Flasher</title>"));
    assert_eq!(old_name(HTML), Vec::<String>::new());
}

#[test]
fn locales_say_archeros() {
    for (lang, text) in LOCALES {
        assert_eq!(old_name(text), Vec::<String>::new(), "locale {lang}");
        for key in ["confirm_text", "overlay_no_sd", "overlay_not_archr"] {
            let s = value(text, key);
            assert!(s.contains("ArcherOS"), "locale {lang} key {key}: {s}");
        }
    }
}

#[test]
fn file_dialog_says_archeros() {
    assert!(!MAIN_JS.contains("'Arch R Image'"));
    assert_eq!(MAIN_JS.matches("name: 'ArcherOS Image'").count(), 2);
}

#[test]
fn errors_and_inhibit_lock_say_archeros() {
    assert!(PREFLIGHT.contains("expected ArcherOS FAT32 boot"));
    assert!(!FLASH_LINUX.contains("--who=ArchR Flasher"));
    assert_eq!(FLASH_LINUX.matches("--who=ArcherOS Flasher").count(), 2);
}
