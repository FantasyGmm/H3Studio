#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod engine;
mod export;
mod extensions;
mod mcp;
mod monitor;
mod queue;
#[cfg(test)]
mod tests;
mod worker;
use engine::*;
use queue::Studio;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
type Shared<'a> = tauri::State<'a, Arc<Studio>>;

#[tauri::command]
fn snapshot(studio: Shared<'_>) -> queue::State {
    studio.lock().clone()
}
#[tauri::command]
fn ready(studio: Shared<'_>) -> bool {
    studio.lock().paths.check().is_ok()
}
#[derive(Default, serde::Serialize)]
struct Accelerators {
    nvidia: bool,
    amd: bool,
    nvdec: bool,
    nvenc: bool,
    vulkan: bool,
}

// Probe driver presence without allocating GPU memory during inference.
#[tauri::command]
fn accelerators() -> Accelerators {
    #[cfg(windows)]
    {
        let vendors = monitor::adapter_vendors();
        let nvidia = vendors.contains(&0x10de);
        let installed = |dll: &str| {
            std::env::var_os("SystemRoot").is_some_and(|p| {
                let root = PathBuf::from(p);
                // The x86 frontend launches a 64-bit FFmpeg under WOW64.
                let system = if cfg!(target_arch = "x86") && root.join("Sysnative").is_dir() {
                    "Sysnative"
                } else {
                    "System32"
                };
                root.join(system).join(dll).is_file()
            })
        };
        Accelerators {
            nvidia: nvidia && installed("nvofapi64.dll"),
            amd: vendors.contains(&0x1002) && installed("amfrt64.dll"),
            nvdec: nvidia && installed("nvcuda.dll"),
            nvenc: nvidia && installed("nvEncodeAPI64.dll"),
            vulkan: !vendors.is_empty() && installed("vulkan-1.dll"),
        }
    }
    #[cfg(target_os = "linux")]
    {
        let nvidia = Path::new("/dev/nvidiactl").exists();
        let amd = fs::read_dir("/sys/class/drm").is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                fs::read_to_string(entry.path().join("device/vendor"))
                    .is_ok_and(|s| s.trim() == "0x1002")
            })
        });
        Accelerators {
            nvidia,
            amd,
            nvdec: nvidia,
            nvenc: nvidia,
            vulkan: nvidia || Path::new("/dev/dri").exists(),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Accelerators {
            vulkan: cfg!(target_os = "macos"),
            ..Default::default()
        }
    }
}
#[tauri::command]
async fn export_devices(
    studio: Shared<'_>,
    refresh: bool,
    progress: tauri::ipc::Channel<serde_json::Value>,
) -> Res<export::probe::Catalog> {
    let root = studio.root.clone();
    let data = studio.data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        export::probe::probe_catalog(&root, &data, refresh, &|| true, &|catalog, stage| {
            let _ = progress.send(serde_json::json!({"catalog":catalog,"stage":stage}));
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn export_source(studio: Shared<'_>, id: u64) -> Res<serde_json::Value> {
    let src = {
        let state = studio.lock();
        let j = state
            .jobs
            .iter()
            .find(|j| j.id == id && !j.active())
            .ok_or("找不到源视频")?;
        j.master
            .as_ref()
            .filter(|p| p.is_file())
            .or_else(|| {
                if j.status == "done" {
                    Some(&j.output)
                } else {
                    j.source.as_ref()
                }
            })
            .cloned()
            .ok_or("找不到源视频")?
    };
    let exe = export::ffmpeg(&studio.root)?;
    let cache = studio.data.join("cache");
    tauri::async_runtime::spawn_blocking(move||{
        let meta=export::source::Source::read(&exe,&src,&cache,||true)?;
        Ok(serde_json::json!({"size":meta.size,"fps":meta.fps(),"duration":meta.duration,"codec":meta.codec,"depth":if meta.ten{10}else{8},"hdr":meta.hdr(),"linear":meta.transfer==8,"rgb":meta.matrix==0}))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn configure(studio: Shared<'_>, paths: Paths) -> Res<()> {
    studio.set_paths(paths)
}
#[tauri::command]
fn bundled_engine() -> Option<PathBuf> {
    Paths::bundled_engine(&project())
}
#[tauri::command]
async fn engine_features(studio: Shared<'_>) -> Res<extensions::Capabilities> {
    let paths = studio.lock().paths.clone();
    let cache = studio.data.join("cache");
    tauri::async_runtime::spawn_blocking(move || paths.capabilities(&cache))
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn add(studio: Shared<'_>, spec: Spec) -> Res<u64> {
    let studio = studio.inner().clone();
    tauri::async_runtime::spawn_blocking(move || studio.enqueue(spec))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn retry(studio: Shared<'_>, id: u64) -> Res<u64> {
    let studio = studio.inner().clone();
    tauri::async_runtime::spawn_blocking(move || studio.retry(id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn reexport(studio: Shared<'_>, id: u64, format: String, options: export::Export) -> Res<u64> {
    studio.reexport(id, format, options)
}
#[tauri::command]
fn action(studio: Shared<'_>, op: String, id: u64) -> Res<()> {
    studio.action(&op, id)
}
#[tauri::command]
fn log_text(studio: Shared<'_>, id: u64) -> String {
    let bytes = fs::read(studio.log(id)).unwrap_or_default();
    String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(65536)..]).to_string()
}

#[tauri::command]
async fn pick(app: AppHandle, kind: String, multiple: bool) -> Res<Vec<(PathBuf, bool)>> {
    let picker = rfd::AsyncFileDialog::new();
    let picked = match kind.as_str() {
        "model" | "output" | "upscaler" => picker.pick_folder().await.into_iter().collect(),
        "engine" => picker.pick_file().await.into_iter().collect(),
        _ => {
            let ext = filters(&kind);
            if ext.is_empty() {
                return Err("无效的素材类型".into());
            }
            let picker = picker.add_filter(ext.join(", "), ext);
            if multiple {
                picker.pick_files().await.unwrap_or_default()
            } else {
                picker.pick_file().await.into_iter().collect()
            }
        }
    };
    let paths: Vec<_> = picked.iter().map(|f| f.path().to_path_buf()).collect();
    if matches!(kind.as_str(), "image" | "last") {
        for p in &paths {
            grant_image(&app, p);
        }
    }
    Ok(paths
        .into_iter()
        .map(|p| {
            let audio = kind == "video" && embedded_audio(&p);
            (p, audio)
        })
        .collect())
}
fn grant_image(app: &AppHandle, p: &Path) {
    if filters("image").contains(&extension(p).as_str()) && p.is_file() {
        let _ = app.asset_protocol_scope().allow_file(p);
    }
}
#[tauri::command]
fn media(app: AppHandle, studio: Shared<'_>, id: u64, frame: bool) -> Res<PathBuf> {
    let state = studio.lock();
    let j = state.jobs.iter().find(|j| j.id == id).ok_or("没有该任务")?;
    let path = if frame {
        j.preview.clone().ok_or("预览已更新")?
    } else if j.status == "done" {
        j.output.clone()
    } else {
        return Err("视频尚未完成".into());
    };
    if !path.is_file() {
        return Err("文件已移动或删除".into());
    }
    if !(export::CONTAINERS.contains(&extension(&path).as_str())
        || frame && extension(&path) == "png")
    {
        return Err("格式不支持".into());
    }
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())?;
    Ok(path)
}
#[tauri::command]
fn reveal(studio: Shared<'_>, id: u64, play: bool) -> Res<()> {
    let state = studio.lock();
    let path = if id == 0 && !play {
        state.paths.output.clone()
    } else {
        let j = state
            .jobs
            .iter()
            .find(|j| j.id == id && j.status == "done")
            .ok_or("文件不存在")?;
        if play {
            if !export::CONTAINERS.contains(&extension(&j.output).as_str()) {
                return Err("格式不支持".into());
            }
            j.output.clone()
        } else {
            j.paths.output.clone()
        }
    };
    if !path.is_absolute() || !path.exists() {
        return Err("文件已移动或删除".into());
    }
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener)
        .arg(path)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}
#[tauri::command]
async fn estimate(studio: Shared<'_>, spec: Spec) -> Res<Progress> {
    spec.validate()?;
    let paths = studio.lock().paths.clone();
    paths.check()?;
    let cache = studio.data.join("cache");
    tauri::async_runtime::spawn_blocking(move || {
        let output = cache.join(format!("estimate.{}", spec.engine_format()));
        let caps = paths.capabilities(&cache);
        caps.validate_spec(&spec)?;
        if !caps.has("--estimate-memory") {
            return Err("当前引擎不支持内存估算".into());
        }
        let result = spec
            .command(&paths, &output, &cache, None, &caps)
            .arg("--estimate-memory")
            .output()
            .map_err(|e| e.to_string())?;
        let log = String::from_utf8_lossy(&result.stderr);
        let mut progress = Progress::default();
        for l in log.lines() {
            progress.read(l);
        }
        if !result.status.success() || progress.peak.is_empty() {
            return Err(log.lines().last().unwrap_or("估算失败").to_owned());
        }
        Ok(progress)
    })
    .await
    .map_err(|e| e.to_string())?
}
fn project() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    // A mounted DMG is read-only and writing into Contents would invalidate
    // the app signature. Keep packaged builds' data and tools in the user profile.
    #[cfg(target_os = "macos")]
    if dir.ends_with("Contents/MacOS") {
        let home = std::env::var_os("HOME").expect("Cannot locate the macOS home directory");
        return PathBuf::from(home).join("Library/Application Support/H3 Studio");
    }
    if matches!(
        dir.file_name().and_then(|n| n.to_str()),
        Some("debug" | "release")
    ) && dir.join("../../studio/Cargo.toml").is_file()
    {
        return dir.parent().unwrap().parent().unwrap().to_path_buf();
    }
    dir.to_path_buf()
}

// Only the opt-in Windows QA binary can move its own hidden window. It never switches desktops.
#[cfg(all(windows, feature = "desktop-test"))]
fn desktop_two(window: &tauri::WebviewWindow, data: &Path) -> windows::core::Result<()> {
    use windows::{
        core::GUID,
        Win32::{
            System::Com::{CoCreateInstance, CLSCTX_ALL},
            UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager},
        },
    };
    let target = GUID::from_u128(
        u128::from_str_radix(
            &std::env::var("H3_TEST_DESKTOP").unwrap().replace("-", ""),
            16,
        )
        .unwrap(),
    );
    unsafe {
        let manager: IVirtualDesktopManager =
            CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL)?;
        let hwnd = window.hwnd().unwrap();
        use windows::Win32::{
            Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK},
            UI::WindowsAndMessaging::*,
        };
        // Explorer only tracks registered top-level windows. Keep this one cloaked,
        // outside every monitor, without activating it, while Explorer registers it.
        let cloak = 1u32;
        DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&cloak as *const u32).cast(), 4)?;
        SetWindowPos(
            hwnd,
            None,
            -29000,
            -29000,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
        )?;
        manager.MoveWindowToDesktop(hwnd, &target)?;
        let actual = manager.GetWindowDesktopId(hwnd)?;
        let _ = fs::write(
            data.join("desktop.txt"),
            format!("{actual:?} matched={}", actual == target),
        );
    }
    Ok(())
}
fn main() {
    let root = project();
    let testing = cfg!(feature = "desktop-test");
    let data = root.join(if testing { "work/qa" } else { "data" });
    if std::env::args_os().nth(1).is_some_and(|a| a == "--mcp") {
        if let Err(e) = mcp::stdio(&data) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    for folder in ["logs", "cache", "webview", "tmp", "output"] {
        fs::create_dir_all(data.join(folder)).unwrap();
    }
    let instance = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join("instance.lock"))
        .unwrap();
    if instance.try_lock().is_err() {
        return;
    }
    for k in ["TMP", "TEMP", "TMPDIR"] {
        std::env::set_var(k, data.join("tmp"));
    }
    let studio = Studio::load(&root, data.clone());
    let control = mcp::Control::default();
    tauri::async_runtime::block_on(async { control.restore(&studio) });
    let worker = studio.clone();
    let app = tauri::Builder::default()
        .manage(studio.clone())
        .manage(control)
        .manage(monitor::Control::default())
        .setup(move |app| {
            for j in &worker.lock().jobs {
                for a in &j.spec.assets {
                    grant_image(app.handle(), &a.path);
                }
            }
            let builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("H3 Studio")
                    .inner_size(1280., 820.)
                    .min_inner_size(960., 660.)
                    .center()
                    .decorations(false)
                    .shadow(true)
                    .data_directory(data.join("webview"))
                    .visible(!testing)
                    .focused(!testing);
            let window = builder.build()?;
            #[cfg(all(windows, feature = "desktop-test"))]
            {
                let test_window = window.clone();
                thread::spawn(move || {
                    for _ in 0..12 {
                        thread::sleep(std::time::Duration::from_millis(350));
                        let win = test_window.clone();
                        let dir = data.clone();
                        let (tx, rx) = std::sync::mpsc::channel();
                        let _ = test_window.run_on_main_thread(move || {
                            let result = desktop_two(&win, &dir);
                            if let Err(e) = &result {
                                let _ = fs::write(dir.join("desktop-error.txt"), e.to_string());
                            }
                            let _ = tx.send(result.is_ok());
                        });
                        if rx.recv().unwrap_or(true) {
                            break;
                        }
                    }
                });
            }
            let _ = window;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            monitor::set_monitor,
            mcp::ipc::mcp_settings,
            mcp::ipc::set_mcp,
            ready,
            engine_features,
            bundled_engine,
            accelerators,
            export_devices,
            export_source,
            configure,
            add,
            retry,
            reexport,
            action,
            log_text,
            pick,
            media,
            reveal,
            estimate
        ])
        .build(tauri::generate_context!())
        .expect("H3 Studio 无法初始化");
    let runner = studio.clone();
    let mut queue_thread = Some(thread::spawn(move || runner.run()));
    app.run(move |_, event| {
        if let tauri::RunEvent::Exit = event {
            studio.close();
            // Let the queue reap the resident process and remove its private cache.
            if let Some(handle) = queue_thread.take() {
                let _ = handle.join();
            }
        }
    });
}
