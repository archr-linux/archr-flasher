// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, Emitter, Manager, Wry, plugin::PluginHandle};

struct Android(PluginHandle<Wry>);
const PILOT: bool = cfg!(debug_assertions);
const USB: bool = cfg!(feature = "android-usb");
static ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
pub(super) fn poll() -> Result<(), String> {
    if CANCEL.load(Ordering::Acquire) {
        Err("cancel".into())
    } else {
        Ok(())
    }
}
fn call(app: &AppHandle, name: &str, args: Value) -> Result<Value, String> {
    app.state::<Android>()
        .0
        .run_mobile_plugin(name, args)
        .map_err(|e| e.to_string())
}
fn cache(app: &AppHandle) -> Result<PathBuf, String> {
    let path = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("flasher");
    fs::create_dir_all(&path).map_err(io_error)?;
    Ok(path)
}

#[tauri::command]
async fn native(app: AppHandle, action: String, arg: String) -> Result<Value, String> {
    match action.as_str() {
        "cancel" => {
            CANCEL.store(true, Ordering::Release);
            Ok(Value::Null)
        }
        "restart" if PILOT && !ACTIVE.load(Ordering::Acquire) => {
            let marker = cache(&app)?.join("resume.json");
            if marker.exists() {
                fs::remove_file(marker).map_err(io_error)?;
            }
            Ok(Value::Null)
        }
        "readers" | "permission" | "pick" | "guide" | "generator" | "finish" => {
            if ACTIVE.load(Ordering::Acquire) {
                return Err("busy".into());
            }
            let root = cache(&app)?;
            tauri::async_runtime::spawn_blocking(move || {
                call(
                    &app,
                    &action,
                    json!({"arg":arg,"root":root,"pilot":PILOT,"usb":USB}),
                )
            })
            .await
            .map_err(|e| e.to_string())?
        }
        _ => Err("invalid".into()),
    }
}

#[tauri::command]
async fn latest(
    app: AppHandle,
    console: String,
    wifi: bool,
) -> Result<crate::github::ReleaseInfo, String> {
    if wifi && call(&app, "wifi", json!({}))?.as_bool() != Some(true) {
        return Err("wifi".into());
    }
    crate::github::get_latest_release(&console).await
}

fn progress(app: &AppHandle, stage: u8, n: u64, total: u64) {
    let _ = app.emit("progress", json!({"stage":stage,"done":n,"total":total}));
}

#[derive(Clone, serde::Deserialize)]
struct Request {
    card: String,
    #[serde(default)]
    confirmed: bool,
    digest: Option<String>,
    console: String,
    source: String,
    panel: bool,
    only_panel: bool,
    verify: bool,
    wifi: bool,
}

fn file_hash(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(io_error)?;
    let mut buf = vec![0; CHUNK];
    let mut h = Sha256::new();
    loop {
        poll()?;
        let n = file.read(&mut buf).map_err(io_error)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

async fn download(app: &AppHandle, req: &Request, root: &Path) -> Result<PathBuf, String> {
    let release = crate::github::get_latest_release(&req.console).await?;
    let hash = release
        .expected_sha256
        .ok_or("checksum")?
        .to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("checksum".into());
    }
    if req
        .digest
        .as_ref()
        .is_some_and(|expected| !expected.eq_ignore_ascii_case(&hash))
    {
        return Err("checksum".into());
    }
    let ext = if release.image_name.ends_with(".xz") {
        "xz"
    } else {
        "gz"
    };
    let path = root.join(format!("{hash}.{ext}"));
    let part = root.join(format!("{hash}.part"));
    let size = release.size_bytes;
    if path.is_file() && file_hash(&path)? == hash {
        return Ok(path);
    }
    let prior = part.metadata().map(|m| m.len()).unwrap_or(0);
    let offset = if prior < size { prior } else { 0 };
    space(
        fs2::available_space(root).map_err(io_error)?,
        size - offset,
        8 << 20,
    )?;
    let client = reqwest::Client::builder()
        .user_agent("ArcherOS-Flasher")
        .connect_timeout(std::time::Duration::from_secs(12))
        .read_timeout(std::time::Duration::from_secs(40))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(&release.download_url);
    if offset > 0 {
        request = request.header("Range", format!("bytes={offset}-"));
    }
    let mut response = request.send().await.map_err(|_| "network")?;
    let status = response.status().as_u16();
    let append = append_range(
        status,
        response
            .headers()
            .get("content-range")
            .and_then(|h| h.to_str().ok()),
        offset,
        size,
        part.is_file(),
    );
    if status != 200 && !append {
        return Err("network".into());
    }
    let mut count = if append { offset } else { 0 };
    space(
        fs2::available_space(root).map_err(io_error)?,
        size - count,
        8 << 20,
    )?;
    let mut output = File::options()
        .write(true)
        .create(true)
        .append(append)
        .truncate(!append)
        .open(&part)
        .map_err(io_error)?;
    let mut last = count;
    while let Some(bytes) = response.chunk().await.map_err(|_| "network")? {
        poll()?;
        count += bytes.len() as u64;
        if count > size {
            return Err("checksum".into());
        }
        output.write_all(&bytes).map_err(io_error)?;
        if count - last >= CHUNK as u64 {
            progress(app, 0, count, size);
            last = count;
        }
    }
    output.sync_all().map_err(io_error)?;
    if count != size || file_hash(&part)? != hash {
        let _ = fs::remove_file(part);
        return Err("checksum".into());
    }
    fs::rename(part, &path).map_err(io_error)?;
    Ok(path)
}

#[cfg(debug_assertions)]
fn demo(root: &Path) -> Result<PathBuf, String> {
    let path = root.join("sample.img");
    space(
        fs2::available_space(root).map_err(io_error)?,
        16 << 20,
        8 << 20,
    )?;
    crate::test_support::valid_image(&path, 16 << 20);
    let mut file = File::options()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(io_error)?;
    crate::test_support::format_archr_fat32(&mut file, 1 << 20, 16384);
    let slice = fscommon::StreamSlice::new(file, 1 << 20, 9 << 20).map_err(io_error)?;
    let fat = fatfs::FileSystem::new(slice, image_options()).map_err(io_error)?;
    {
        let dir = fat.root_dir().create_dir("extlinux").map_err(io_error)?;
        for name in [
            "extlinux.conf",
            "extlinux.conf.soysauce",
            "extlinux.conf.g350",
            "extlinux.conf.rg43v-pro",
            "extlinux.conf.rg43h-pro",
            "extlinux.conf.rg52-mini",
        ] {
            dir.create_file(name)
                .map_err(io_error)?
                .write_all(name.as_bytes())
                .map_err(io_error)?;
        }
    }
    fat.unmount().map_err(io_error)?;
    Ok(path)
}

// Keep the private simulator and its checkpoints isolated from hardware.
#[cfg(debug_assertions)]
fn simulate(app: &AppHandle, req: &Request, root: &Path, path: &Path) -> Result<(), String> {
    if !PILOT || req.card != "sim" {
        return Err("readonly".into());
    }
    let card_path = root.join("simulated.card");
    let panel = root.join("selected.dtbo");
    if req.only_panel {
        progress(app, 1, 0, 1);
        let mut file = File::options()
            .read(true)
            .write(true)
            .open(&card_path)
            .map_err(|_| "noCard")?;
        return change_panel(&mut file, &panel);
    }
    let capacity = 32_000_000_000;
    progress(app, 1, 0, 1);
    let mut prepared = prepare(
        path,
        if req.panel { &panel } else { Path::new("") },
        &req.console,
        capacity,
        fs2::available_space(root).map_err(io_error)?,
        poll,
    )?;
    let size = prepared.size;
    let identity = format!("{}:{}", file_hash(path)?, file_hash(prepared.boot.path())?);
    let marker = root.join("resume.json");
    let mut cp = Checkpoint {
        card: req.card.clone(),
        source: identity.clone(),
        done: 0,
    };
    if let Ok(data) = fs::read(&marker) {
        let prev: Checkpoint = serde_json::from_slice(&data).map_err(|_| "changed")?;
        if prev.source == identity {
            cp = prev;
        }
    }
    // The simulated card grows only to bytes actually written.
    space(
        fs2::available_space(root).map_err(io_error)?,
        size.saturating_sub(card_path.metadata().map_or(0, |m| m.len())),
        8 << 20,
    )?;
    let mut stream = prepared.stream()?;
    let mut card = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&card_path)
        .map_err(io_error)?;
    resume(&mut card, &mut stream, &cp, &req.card, &identity, size)?;
    card.set_len(size).map_err(io_error)?;
    copy_verified(
        &mut card,
        &mut stream,
        size,
        &mut cp,
        req.verify,
        |stage, n| {
            if stage == 2 {
                let saved = Checkpoint {
                    card: req.card.clone(),
                    source: identity.clone(),
                    done: n,
                };
                let tmp = root.join("resume.tmp");
                fs::write(&tmp, serde_json::to_vec(&saved).map_err(|_| "changed")?)
                    .map_err(io_error)?;
                fs::rename(tmp, &marker).map_err(io_error)?;
            }
            progress(app, stage, n, size);
            // Make cancellation observable even for the tiny synthetic image.
            if req.source == "sample" {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            poll()
        },
    )?;
    let _ = fs::remove_file(marker);
    Ok(())
}

fn physical(app: &AppHandle, req: &Request, root: &Path, path: &Path) -> Result<u8, String> {
    progress(app, 1, 0, 1);
    let panel = root.join("selected.dtbo");
    let mut prepared = prepare(
        path,
        if req.panel { &panel } else { Path::new("") },
        &req.console,
        u32::MAX as u64 * 512,
        fs2::available_space(root).map_err(io_error)?,
        poll,
    )?;
    let size = prepared.size;
    let mut stream = prepared.stream()?;
    poll()?;
    let report = call(app, "openCard", json!({"token":req.card})).map_err(|e| {
        if e.contains("replaced") {
            "replaced"
        } else {
            "phase:OPEN"
        }
    })?;
    let mut io: connection::Connection =
        serde_json::from_value(report.clone()).map_err(|_| "phase:CONNECTION")?;
    let target: usb::Target = serde_json::from_value(report).map_err(|_| "phase:TARGET")?;
    let mut last = std::time::Instant::now();
    usb::flash(&mut io, &target, &mut stream, size, |stage, n| {
        poll()?;
        if n == 0 || n == size || last.elapsed().as_millis() >= 200 {
            progress(app, stage, n, size);
            last = std::time::Instant::now();
        }
        Ok(())
    })
}

async fn job(app: &AppHandle, req: &Request) -> Result<u8, String> {
    let root = cache(app)?;
    if req.card != "sim" {
        usb::authorize(USB, req.confirmed, req.verify, &req.source, req.only_panel)?;
    } else if !PILOT {
        return Err("readonly".into());
    }
    let path = match req.source.as_str() {
        _ if req.only_panel => PathBuf::new(),
        #[cfg(debug_assertions)]
        "sample" => demo(&root)?,
        "latest" => download(app, req, &root).await?,
        "gz" | "xz" | "img" => root.join(format!("selected.{}", req.source)),
        _ => return Err("invalid".into()),
    };
    poll()?;
    let handle = app.clone();
    let input = path.clone();
    let request = req.clone();
    let recoveries = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(debug_assertions)]
        if request.card == "sim" {
            return simulate(&handle, &request, &root, &input).map(|()| 0);
        }
        physical(&handle, &request, &root, &input)
    })
    .await
    .map_err(|e| e.to_string())??;
    if !req.only_panel {
        let _ = fs::remove_file(path);
    }
    Ok(recoveries)
}

#[tauri::command]
async fn start(app: AppHandle, request: Request) -> Result<u8, String> {
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err("busy".into());
    }
    CANCEL.store(false, Ordering::Release);
    let wifi = request.wifi && request.source == "latest" && !request.only_panel;
    let result = match call(&app, "begin", json!({"wifi":wifi})) {
        Ok(_) => job(&app, &request).await,
        Err(e) if e.contains("phase:POWER") => Err("phase:POWER".into()),
        Err(e) => Err(e),
    };
    let _ = call(&app, "end", json!({}));
    ACTIVE.store(false, Ordering::Release);
    result
}

pub(crate) fn run() {
    let plugin = tauri::plugin::Builder::<Wry>::new("reader")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.archr.flasher", "ReaderPlugin")?;
            app.manage(Android(handle));
            Ok(())
        })
        .build();
    tauri::Builder::default()
        .plugin(plugin)
        .invoke_handler(tauri::generate_handler![native, latest, start])
        .run(tauri::generate_context!())
        .expect("Android runtime");
}
