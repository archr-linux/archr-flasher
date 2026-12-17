// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg(any(target_os = "android", test))]
#![allow(dead_code)]
mod boot;
mod console;
mod mobile;
mod preflight;
#[cfg(any(
    test,
    all(
        target_os = "android",
        any(debug_assertions, feature = "android-pilot")
    )
))]
mod test_support;

#[cfg(target_os = "android")]
mod github;

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run() {
    mobile::android::run()
}
