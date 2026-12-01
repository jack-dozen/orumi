//! Wallpaper picker: image list and thumbnails (cached on disk and loaded through the asset protocol),
//! and desktop wallpaper changes. The cache and asset protocol approach was inspired by the
//! "carousel" project (rewritten, not copied).

use std::{
    collections::hash_map::DefaultHasher,
    ffi::c_void,
    fs,
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, Cursor},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, UNIX_EPOCH},
};

use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_ITEMS: usize = 400;
/// Images larger than this are skipped (they may use too much memory when decoded).
const MAX_FILE_BYTES: u64 = 80_000_000;
const THUMB_W: u32 = 400;
const THUMB_H: u32 = 225;

#[derive(Serialize)]
pub struct WallpaperItem {
    name: String,
    path: String,
    /// Thumbnail file path on disk (loaded by the frontend through the asset protocol). Empty = not available.
    thumb: String,
}

#[derive(Serialize)]
pub struct WallpaperList {
    dir: String,
    items: Vec<WallpaperItem>,
    /// Index of the active wallpaper (if it is in this folder).
    start: Option<usize>,
    error: Option<String>,
}

fn failed(dir: String, msg: &str) -> WallpaperList {
    WallpaperList { dir, items: Vec::new(), start: None, error: Some(msg.to_string()) }
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp"))
        .unwrap_or(false)
}

/// Normalize path format for comparison (\\?\ prefix, slash direction, case).
fn norm(p: &str) -> String {
    p.trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase()
}

fn cores() -> usize {
    thread::available_parallelism().map(|n| n.get()).unwrap_or(2)
}

fn resolve_dir(app: &AppHandle, configured: &str) -> Option<PathBuf> {
    if configured.is_empty() {
        app.path().picture_dir().ok()
    } else {
        Some(PathBuf::from(configured))
    }
}

fn scan_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !dir.is_absolute() {
        return Err("Use a full path, e.g. D:\\Wallpapers".into());
    }
    let entries = fs::read_dir(dir)
        .map_err(|_| "Folder not found or cannot be read".to_string())?;

    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_image(p))
        .collect();
    files.sort_by_key(|p| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    files.truncate(MAX_ITEMS);
    Ok(files)
}

// ---------- Thumbnail ----------

/// Thumbnail location in the cache. Keyed by path + size + modification time, so a changed image
/// is automatically regenerated.
fn thumb_target(cache_dir: &Path, path: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hasher = DefaultHasher::new();
    (path.to_string_lossy().as_ref(), meta.len(), secs).hash(&mut hasher);
    Some(cache_dir.join(format!("{:016x}.jpg", hasher.finish())))
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Create a thumbnail if none exists. true = the thumbnail file is ready to use.
fn ensure_thumb(path: &Path, target: &Path) -> bool {
    if fs::metadata(target).map(|m| m.len() > 0).unwrap_or(false) {
        return true;
    }
    let Some(img) = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.decode().ok())
    else {
        return false;
    };
    let thumb = image::DynamicImage::ImageRgb8(img.thumbnail(THUMB_W, THUMB_H).to_rgb8());
    let mut buf = Vec::new();
    if thumb
        .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Jpeg)
        .is_err()
    {
        return false;
    }
    // Write through a temporary file so the cache never contains an incomplete file.
    let tmp = target.with_extension(format!("{}.tmp", TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    fs::write(&tmp, &buf).is_ok() && fs::rename(&tmp, target).is_ok()
}

/// Create all missing thumbnails in parallel using the capped global Rayon pool
/// without decoding already-cached files or allocating extra thread pools.
fn make_thumbs(files: &[PathBuf], cache_dir: &Path, _threads: usize) -> Vec<Option<PathBuf>> {
    let _ = fs::create_dir_all(cache_dir);
    let mut results: Vec<Option<PathBuf>> = vec![None; files.len()];
    let mut missing: Vec<(usize, &PathBuf, PathBuf)> = Vec::new();

    for (i, p) in files.iter().enumerate() {
        let Some(target) = thumb_target(cache_dir, p) else {
            continue;
        };
        if fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
            results[i] = Some(target);
        } else {
            missing.push((i, p, target));
        }
    }

    if !missing.is_empty() {
        let built: Vec<(usize, Option<PathBuf>)> = missing
            .into_par_iter()
            .map(|(i, p, target)| (i, ensure_thumb(p, &target).then_some(target)))
            .collect();
        for (i, t) in built {
            results[i] = t;
        }
        crate::trim_working_set();
    }
    results
}

/// Prepare thumbnails in the background a few seconds after the app starts (and after the folder
/// changes) so the wallpaper picker is usually ready as soon as it opens.
pub fn warm(app: AppHandle) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(4));
        let cfg = crate::config::current(&app);
        let Some(dir) = resolve_dir(&app, &cfg.wallpaper_dir) else { return };
        let Some(cache) = app.path().app_cache_dir().ok().map(|d| d.join("thumbs")) else {
            return;
        };
        let Ok(files) = scan_files(&dir) else { return };
        let _ = make_thumbs(&files, &cache, (cores() / 4).max(1));
    });
}

// ---------- List ----------

/// List images in the wallpaper folder. thumbs = false only counts them (for settings status)
/// without creating thumbnails.
#[tauri::command]
pub async fn list_wallpapers(thumbs: bool, app: AppHandle) -> Result<WallpaperList, String> {
    let cfg = crate::config::current(&app);
    let dir = resolve_dir(&app, &cfg.wallpaper_dir);
    let cache = app.path().app_cache_dir().ok().map(|d| d.join("thumbs"));
    let current = crate::theme::current_wallpaper_path();
    let last = cfg.last_wallpaper.clone();
    let scope_app = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let Some(dir) = dir else {
            return failed(String::new(), "Pictures folder not found");
        };
        let shown = dir.to_string_lossy().into_owned();
        let files = match scan_files(&dir) {
            Ok(f) => f,
            Err(e) => return failed(shown, &e),
        };

        let thumb_paths: Vec<Option<PathBuf>> = match (&cache, thumbs) {
            (Some(c), true) => make_thumbs(&files, c, (cores() / 2).max(1)),
            _ => vec![None; files.len()],
        };

        // Allow the WebView to read thumbnail files through the asset protocol, one at a time.
        let scope = scope_app.asset_protocol_scope();
        for t in thumb_paths.iter().flatten() {
            let _ = scope.allow_file(t);
        }

        // Initial selection: wallpaper active according to Windows, or the last one applied through this app.
        let normalized: Vec<String> = files.iter().map(|p| norm(&p.to_string_lossy())).collect();
        let find = |target: &str| {
            let t = norm(target);
            normalized.iter().position(|p| *p == t)
        };
        let start = current
            .as_deref()
            .and_then(find)
            .or_else(|| if last.is_empty() { None } else { find(&last) });

        let items = files
            .iter()
            .zip(thumb_paths.iter())
            .map(|(p, t)| WallpaperItem {
                name: p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: p.to_string_lossy().into_owned(),
                thumb: t
                    .as_ref()
                    .map(|t| t.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
            .collect();

        WallpaperList { dir: shown, items, start, error: None }
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------- Change wallpaper ----------

#[tauri::command]
pub fn set_wallpaper(path: String, app: AppHandle) -> Result<(), String> {
    let p = Path::new(&path);
    if !is_image(p) || !p.is_file() {
        return Err("Invalid wallpaper file".into());
    }

    let cfg = crate::config::current(&app);
    let last = if cfg.last_wallpaper.is_empty() {
        None
    } else {
        Some(cfg.last_wallpaper.clone())
    };

    // Remember immediately so reopening the picker right away selects the new wallpaper.
    crate::config::remember_wallpaper(&app, &path);

    if cfg.wallpaper_transition {
        let dur_ms = cfg.wallpaper_transition_ms;
        let mode = crate::wallpaper_fx::TransitionMode::parse(&cfg.wallpaper_transition_mode);
        let masks_dir = app.path().app_cache_dir().ok().map(|d| d.join("masks"));
        thread::spawn(move || {
            let target = PathBuf::from(&path);
            match crate::wallpaper_fx::apply_with_transition(
                &target,
                last.as_deref(),
                masks_dir.as_deref(),
                mode,
                dur_ms,
            ) {
                Ok(true) => {
                    let _ = app.emit("theme-refresh", ());
                    crate::quick::sync_windows_theme_from_wallpaper(&app);
                    crate::trim_working_set();
                }
                Ok(false) => {}
                Err(e) => {
                    eprintln!("[wallpaper] transition apply failed: {e}");
                }
            }
        });
        return Ok(());
    }

    let mut wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_mut_ptr().cast::<c_void>()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .map_err(|e| e.to_string())?;
    }

    // Windows updates the wallpaper file asynchronously: wait before recalculating colors.
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(1200));
        let _ = app.emit("theme-refresh", ());
        crate::quick::sync_windows_theme_from_wallpaper(&app);
    });
    Ok(())
}

/// "external" mode: run the user's chosen wallpaper-picker command (from config).
#[tauri::command]
pub fn run_wallpaper_command(app: AppHandle) -> Result<(), String> {
    let cmd = crate::config::current(&app).wallpaper_command;
    if cmd.trim().is_empty() {
        return Err("Wallpaper command is empty (set it in Settings → General)".into());
    }
    Command::new("cmd")
        .args(["/C", cmd.as_str()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------- Outline masks ----------

static MASK_GEN_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize)]
pub struct MaskStatus {
    total: usize,
    masked: usize,
    skipped: usize,
    masks_dir: String,
    running: bool,
}

fn cache_masks_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_cache_dir().ok().map(|d| d.join("masks"))
}

#[tauri::command]
pub async fn wallpaper_mask_status(app: AppHandle) -> Result<MaskStatus, String> {
    let cfg = crate::config::current(&app);
    let wall_dir = resolve_dir(&app, &cfg.wallpaper_dir);
    let masks_dir = cache_masks_dir(&app);

    tauri::async_runtime::spawn_blocking(move || {
        let running = MASK_GEN_RUNNING.load(Ordering::SeqCst);
        let masks_str = masks_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(wall_dir) = wall_dir else {
            return MaskStatus {
                total: 0,
                masked: 0,
                skipped: 0,
                masks_dir: masks_str,
                running,
            };
        };
        let files = scan_files(&wall_dir).unwrap_or_default();
        let mut skipped_set = std::collections::HashSet::new();
        if let Some(ref md) = masks_dir {
            if let Ok(txt) = fs::read_to_string(md.join("skipped.txt")) {
                for line in txt.lines() {
                    let t = line.trim().trim_start_matches('\u{feff}');
                    if !t.is_empty() {
                        skipped_set.insert(t.to_ascii_lowercase());
                    }
                }
            }
        }
        let mut masked = 0usize;
        let mut skipped = 0usize;
        for f in &files {
            if crate::wallpaper_fx::find_outline_masks(f, masks_dir.as_deref()).is_some() {
                masked += 1;
            } else if let Some(name) = f.file_name().and_then(|n| n.to_str()) {
                if skipped_set.contains(&name.to_ascii_lowercase()) {
                    skipped += 1;
                }
            }
        }
        MaskStatus {
            total: files.len(),
            masked,
            skipped,
            masks_dir: masks_str,
            running,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Generate Outline cutout masks (`<stem>-campo.png` and `<stem>-linea.png`) in the background
/// using an isolated `uv` + `rembg` (`birefnet-general-lite`) environment.
#[tauri::command]
pub fn generate_wallpaper_masks(force: bool, app: AppHandle) -> Result<(), String> {
    if MASK_GEN_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Mask generation is already running".into());
    }

    let cfg = crate::config::current(&app);
    let Some(wall_dir) = resolve_dir(&app, &cfg.wallpaper_dir) else {
        MASK_GEN_RUNNING.store(false, Ordering::SeqCst);
        return Err("Wallpaper folder not found".into());
    };
    let Some(masks_dir) = cache_masks_dir(&app) else {
        MASK_GEN_RUNNING.store(false, Ordering::SeqCst);
        return Err("App cache folder not found".into());
    };
    if let Err(e) = fs::create_dir_all(&masks_dir) {
        MASK_GEN_RUNNING.store(false, Ordering::SeqCst);
        return Err(format!("Cannot create masks dir: {e}"));
    }

    let script_path = masks_dir.join("update-masks.py");
    if let Err(e) = fs::write(&script_path, crate::wallpaper_fx::UPDATE_MASKS_PY) {
        MASK_GEN_RUNNING.store(false, Ordering::SeqCst);
        return Err(format!("Cannot write update-masks.py: {e}"));
    }

    thread::spawn(move || {
        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                MASK_GEN_RUNNING.store(false, Ordering::SeqCst);
            }
        }
        let _reset = ResetGuard;

        let ps_escape = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let force_flag = if force { "'--force'" } else { "" };
        let ps_script = format!(
            r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$tempRoot = Join-Path $env:TEMP 'orumi-maskgen'
$uvBin = Join-Path $tempRoot 'uvbin'
try {{
    New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
    $uv = Get-Command uv -ErrorAction SilentlyContinue
    if ($uv) {{
        $uvExe = $uv.Source
    }} else {{
        $uvExe = Join-Path $uvBin 'uv.exe'
        if (-not (Test-Path $uvExe)) {{
            Write-Output 'Downloading portable uv...'
            New-Item -ItemType Directory -Path $uvBin -Force | Out-Null
            $zip = Join-Path $tempRoot 'uv.zip'
            Invoke-WebRequest -Uri 'https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip' -OutFile $zip
            Expand-Archive -Path $zip -DestinationPath $uvBin -Force
            Remove-Item $zip -Force -ErrorAction SilentlyContinue
            $found = Get-ChildItem $uvBin -Filter 'uv.exe' -Recurse | Select-Object -First 1
            if (-not $found) {{ throw 'uv.exe not found in archive' }}
            $uvExe = $found.FullName
        }}
    }}
    $env:UV_CACHE_DIR = Join-Path $tempRoot 'cache'
    Write-Output 'Preparing Python + rembg environment...'
    $argsList = @('run', '--python', '3.12', '--with', 'rembg', '--with', 'onnxruntime', '--with', 'opencv-python-headless', '--with', 'pillow', '--with', 'numpy', '{script}', '--wallpaper-dir', '{wall}', '--masks-dir', '{masks}')
    if ('{force}' -ne '') {{ $argsList += '--force' }}
    & $uvExe @argsList
    exit $LASTEXITCODE
}} finally {{
    if (Test-Path $tempRoot) {{
        Remove-Item $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }}
}}"#,
            script = ps_escape(&script_path),
            wall = ps_escape(&wall_dir),
            masks = ps_escape(&masks_dir),
            force = force_flag,
        );

        let _ = app.emit("wallpaper-masks-progress", "Starting Outline mask generator...");
        let child = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &ps_script,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        match child {
            Ok(mut c) => {
                if let Some(stdout) = c.stdout.take() {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines().map_while(Result::ok) {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            let _ = app.emit("wallpaper-masks-progress", trimmed);
                        }
                    }
                }
                let ok = c.wait().map(|s| s.success()).unwrap_or(false);
                let _ = app.emit("wallpaper-masks-done", ok);
            }
            Err(e) => {
                let _ = app.emit("wallpaper-masks-progress", format!("Failed to start: {e}"));
                let _ = app.emit("wallpaper-masks-done", false);
            }
        }
    });

    Ok(())
}
