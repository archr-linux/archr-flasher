// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod diaglog;
mod disk;
mod flash;
mod console;
mod github;
mod overlay;
mod preflight;
mod tailwipe;
mod image_cache;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod brand_tests;
#[cfg(all(test, unix))]
mod flash_tests;
// Privileged disk-write helper, run as the hidden `__flash-write`
// subcommand (see main()). Linux-only: it relies on O_DIRECT /
// posix_fadvise. Folding it in here keeps the crate at a single binary
// so the Tauri bundler always ships the GUI as the app.
#[cfg(target_os = "linux")]
mod flashwrite;
// Per-OS flash orchestration, split out of flash.rs so each platform owns
// its own logic. flash.rs keeps the shared helpers and re-exports the right
// flash_image_privileged per target.
#[cfg(target_os = "linux")]
mod flash_linux;
#[cfg(target_os = "macos")]
mod flash_macos;
// Helper-fd handoff (SCM_RIGHTS) + raw streaming writer used by the macOS
// path; kept OS-generic unix so the Linux host build type-checks it too.
#[cfg(unix)]
#[allow(dead_code)]
mod rawwrite_unix;
// Native Windows raw-disk writer (ported from rpi-imager) + its orchestration.
// Replaces the fragile PowerShell Clear-Disk + FileStream write that surfaced
// as "write-protected" errors.
#[cfg(target_os = "windows")]
mod flash_windows;
#[cfg(any(windows, test))]
mod windows_boot;
#[cfg(any(windows, test))]
mod windows_write;

use disk::DiskInfo;
use github::{DownloadResult, ReleaseInfo};
use tauri::Manager;
use tauri_plugin_updater::UpdaterExt;

/// Returns the OS locale (e.g. "pt-BR", "en-US") for i18n.
#[tauri::command]
fn get_locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en".to_string())
}

#[tauri::command]
fn get_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn get_flash_log() -> String {
    // Tail of the universal flash log for the error-report dialog. 16KB
    // keeps the dialog and the prefilled GitHub issue manageable while
    // preserving the failing end of the story.
    const TAIL: usize = 16 * 1024;
    match std::fs::read(diaglog::log_path()) {
        Ok(bytes) => {
            let start = bytes.len().saturating_sub(TAIL);
            let mut text = String::from_utf8_lossy(&bytes[start..]).into_owned();
            if start > 0 {
                text = format!("[... {} earlier bytes omitted ...]\n{}", start, text);
            }
            text
        }
        Err(_) => String::new(),
    }
}

#[tauri::command]
fn list_disks() -> Vec<DiskInfo> {
    disk::list_removable_disks()
}

#[tauri::command]
async fn check_latest_release(variant: String) -> Result<ReleaseInfo, String> {
    github::get_latest_release(&variant).await
}

/// Download the latest image to local cache (or return cached path).
#[tauri::command]
async fn download_image(app: tauri::AppHandle, variant: String) -> Result<DownloadResult, String> {
    let release = github::get_latest_release(&variant).await?;

    let cache_dir = app.path().app_cache_dir()
        .map_err(|e| format!("Cache dir error: {}", e))?;

    let (path, cached) = github::download_image(&app, &release, &cache_dir).await?;

    Ok(DownloadResult {
        path: path.to_string_lossy().to_string(),
        version: release.version,
        image_name: release.image_name,
        cached,
    })
}

/// Download the latest image for a console and save a copy where the user
/// chose, without flashing: for writing it with another tool, or keeping
/// it for later. Reuses the download cache, so a later flash (or a second
/// save) does not download again. The .sha256 goes next to the copy when
/// the release has one.
#[tauri::command]
async fn save_image(app: tauri::AppHandle, variant: String, dest: String) -> Result<DownloadResult, String> {
    let release = github::get_latest_release(&variant).await?;
    let cache_dir = app.path().app_cache_dir()
        .map_err(|e| format!("Cache dir error: {}", e))?;
    let (cached_path, cached) = github::download_image(&app, &release, &cache_dir).await?;

    let dest_path = std::path::PathBuf::from(&dest);
    let sha = release.expected_sha256.clone();
    let image_name = release.image_name.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        if dest_path != cached_path {
            std::fs::copy(&cached_path, &dest_path)
                .map_err(|e| format!("Cannot save image to {}: {}", dest_path.display(), e))?;
        }
        if let Some(sha) = sha {
            let file = dest_path.file_name().map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(image_name);
            let mut sum = dest_path.into_os_string();
            sum.push(".sha256");
            let _ = std::fs::write(sum, format!("{}  {}\n", sha, file));
        }
        Ok(())
    }).await.map_err(|e| format!("Task error: {}", e))??;

    Ok(DownloadResult {
        path: dest,
        version: release.version,
        image_name: release.image_name,
        cached,
    })
}

/// Verify integrity of a local image file by computing its SHA256.
/// If expected_hash is provided, compares against it.
#[tauri::command]
async fn verify_image(
    app: tauri::AppHandle,
    image_path: String,
    expected_hash: Option<String>,
) -> Result<String, String> {
    let path = std::path::Path::new(&image_path);
    if !path.exists() {
        return Err("Image file not found".into());
    }

    let app_clone = app.clone();
    let path_clone = image_path.clone();
    let hash = tokio::task::spawn_blocking(move || {
        github::verify_sha256_with_progress(&app_clone, std::path::Path::new(&path_clone))
    }).await
        .map_err(|e| format!("Task error: {}", e))??;

    if let Some(expected) = expected_hash
        && hash != expected {
            return Err(format!(
                "SHA256 mismatch\nExpected: {}\nGot: {}",
                expected, hash
            ));
        }

    Ok(hash)
}

/// Flash an image to the SD card with privilege escalation.
///
/// `overlay_path` is either an absolute path to a `mipi-panel.dtbo`
/// generated by the website (https://arch-r.io/overlay-generator) or an
/// empty string. Empty means the user skipped: the image ships no panel
/// overlay (only a README), so flash_image_privileged leaves
/// /flash/overlays/ untouched and the user copies their own later.
/// When a path is provided, the file is copied verbatim into
/// /flash/overlays/mipi-panel.dtbo after the image is written.
///
/// The flasher no longer generates or customizes DTBOs in-process:
/// that responsibility lives entirely in the web generator. Keeping
/// this command thin removes a big chunk of optional code paths (DTB
/// parsing, panel lookup, panel_config patching) from the desktop
/// binary.
#[tauri::command]
async fn flash_image(
    app: tauri::AppHandle,
    image_path: String,
    device: String,
    overlay_path: String,
    variant: String,
    verify: bool,
) -> Result<String, String> {
    console::check_flash_request(&variant, &overlay_path)?;
    let app_clone = app.clone();

    // Cache dir lives on the user's data disk, not /tmp (which is OS
    // disk and often too small for a decompressed 4+ GB image).
    let cache_dir = app.path().app_cache_dir()
        .map_err(|e| format!("Cache dir error: {}", e))?;

    tokio::task::spawn_blocking(move || {
        let inputs = preflight::validate_flash_inputs(&image_path, overlay_path.trim())?;
        // Stage from the descriptor that was validated, not from its pathname.
        let staged_overlay = preflight::stage_overlay(inputs.overlay)?;
        let overlay = staged_overlay.as_ref()
            .map(|file| file.path().to_str().ok_or("Overlay staging path is not UTF-8"))
            .transpose()?.unwrap_or("");
        let source_path = std::path::Path::new(&image_path);
        let image = if image_path.ends_with(".gz") || image_path.ends_with(".xz") {
            image_cache::prepare(inputs.image, source_path, &cache_dir)?
        } else {
            preflight::PreparedImage::from_file(inputs.image, source_path.to_path_buf())?
        };
        flash::flash_image_privileged(&app_clone, image, &device, overlay, &variant, verify)?;

        Ok("Flash complete".into())
    })
    .await
    .map_err(|e| format!("Task error: {}", e))?
}

// ---- Overlay Tab Commands ----

#[tauri::command]
fn find_archr_sd() -> Vec<String> {
    overlay::find_archr_partitions()
}

#[tauri::command]
fn read_overlay(boot_path: &str) -> overlay::OverlayStatus {
    overlay::read_overlay_status(boot_path)
}

/// Apply a user-generated overlay (`mipi-panel.dtbo` from the web
/// generator) to an existing ArchR SD card. Replaces the file at
/// /flash/overlays/mipi-panel.dtbo verbatim; no customisation knobs:
/// the user is expected to have configured everything on the website.
#[tauri::command]
fn apply_custom_overlay(
    boot_path: &str,
    dtbo_path: &str,
) -> Result<String, String> {
    let boot = std::path::Path::new(boot_path);
    let source = std::path::Path::new(dtbo_path);
    let target = boot.join("overlays/mipi-panel.dtbo");

    if !source.exists() {
        return Err("Custom overlay file not found.".into());
    }

    std::fs::copy(source, &target)
        .map_err(|e| format!("Failed to copy overlay: {}", e))?;

    // fsync the file and parent directory
    if let Ok(f) = std::fs::File::open(&target) {
        let _ = f.sync_all();
    }
    if let Ok(d) = std::fs::File::open(target.parent().unwrap()) {
        let _ = d.sync_all();
    }

    Ok("Custom overlay applied.".into())
}

/// Check if a new version of the Flasher app is available.
///
/// Offline-safe: the updater builder runs with a tight timeout so a
/// missing network surfaces in a few seconds. The frontend wraps this
/// call in try/catch silently, so a failure here is fully invisible.
#[tauri::command]
async fn check_app_update(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let update = app.updater_builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| format!("{}", e))?
        .check()
        .await
        .map_err(|e| format!("{}", e))?;

    match update {
        Some(u) => Ok(Some(format!("{}|{}", u.version, u.body.unwrap_or_default()))),
        None => Ok(None),
    }
}

/// Download and install the app update, then restart.
#[tauri::command]
async fn install_app_update(app: tauri::AppHandle) -> Result<(), String> {
    let update = app.updater_builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("{}", e))?
        .check()
        .await
        .map_err(|e| format!("{}", e))?;

    if let Some(update) = update {
        update.download_and_install(|_, _| {}, || {})
            .await
            .map_err(|e| format!("{}", e))?;
        app.restart();
    }

    Ok(())
}

fn main() {
    // Privileged write helper. When invoked as `archr-flasher
    // __flash-write ...` (from the Linux flash script, under pkexec),
    // run the disk writer and exit before Tauri initializes. This must
    // be the very first thing main() does so the GUI/Wayland re-exec
    // below never runs for the helper path.
    #[cfg(target_os = "linux")]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(|s| s == "__flash-write").unwrap_or(false) {
            std::process::exit(flashwrite::entry(&args[2..]));
        }
    }

    // WebKitGTK EGL workaround for AppImage on Wayland.
    // The AppImage bundles an older libwayland-client.so that conflicts with
    // the system Mesa driver, causing "Could not create default EGL display:
    // EGL_BAD_PARAMETER". Fix: preload the system's libwayland-client.so.
    // LD_PRELOAD must be set before process start, so we re-exec ourselves.
    #[cfg(target_os = "linux")]
    {
        if std::env::var("ARCHR_FLASHER_REEXEC").is_err()
            && std::env::var("APPIMAGE").is_ok()
        {
            let wayland_libs = [
                "/usr/lib/libwayland-client.so",
                "/usr/lib64/libwayland-client.so",
                "/usr/lib/x86_64-linux-gnu/libwayland-client.so",
            ];
            for lib in &wayland_libs {
                if std::path::Path::new(lib).exists() {
                    let current_preload = std::env::var("LD_PRELOAD").unwrap_or_default();
                    if !current_preload.contains("libwayland-client") {
                        let new_preload = if current_preload.is_empty() {
                            lib.to_string()
                        } else {
                            format!("{}:{}", lib, current_preload)
                        };
                        // SAFETY: this runs before any threads are spawned,
                        // and we immediately re-exec the process.
                        unsafe {
                            std::env::set_var("LD_PRELOAD", &new_preload);
                            std::env::set_var("ARCHR_FLASHER_REEXEC", "1");
                        }
                        use std::os::unix::process::CommandExt;
                        let exe = std::env::current_exe().expect("Cannot get exe path");
                        let args: Vec<String> = std::env::args().skip(1).collect();
                        let err = std::process::Command::new(&exe)
                            .args(&args)
                            .exec();
                        eprintln!("Re-exec failed: {}", err);
                    }
                    break;
                }
            }
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle().plugin(
                tauri_plugin_updater::Builder::new().build()
            )?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_locale,
            get_version,
            get_flash_log,
            list_disks,
            check_latest_release,
            download_image,
            save_image,
            verify_image,
            flash_image,
            find_archr_sd,
            read_overlay,
            apply_custom_overlay,
            check_app_update,
            install_app_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}