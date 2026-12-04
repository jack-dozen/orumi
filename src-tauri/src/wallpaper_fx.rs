//! GPU-accelerated desktop wallpaper transition engine (Direct3D 11 on the Progman/WorkerW layer).
//!
//! Adapted from Wallpick (MIT License, Copyright (c) 2026 Tarique), whose shaders are Windows
//! ports of `diegoMalagrida/pocket-dots`.

use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use image::{
    imageops::FilterType, metadata::Orientation, DynamicImage, ImageDecoder, ImageFormat,
    ImageReader,
};
use windows::{
    core::{s, w, Interface, BOOL, HRESULT, PCSTR, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct3D::{
                Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3},
                ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_DRIVER_TYPE_HARDWARE,
                D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
            },
            Direct3D11::{
                D3D11CreateDevice, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
                ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
                ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
                D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
                D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_FLOAT32_MAX, D3D11_MAPPED_SUBRESOURCE,
                D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC, D3D11_SAMPLER_DESC,
                D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
                D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE,
                D3D11_VIEWPORT,
            },
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_SAMPLE_DESC,
                },
                IDXGIDevice, IDXGIFactory2, DXGI_PRESENT, DXGI_SCALING_STRETCH,
                DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
                DXGI_USAGE_RENDER_TARGET_OUTPUT,
            },
            Gdi::{
                ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, HDC,
                HMONITOR, MONITORINFO,
            },
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
                COINIT_MULTITHREADED,
            },
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Shell::{
                DesktopWallpaper, IDesktopWallpaper, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT,
                DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows,
                FindWindowExW, FindWindowW, GetWindow, GetWindowLongPtrW, GetWindowRect,
                IsWindowVisible, PeekMessageW, PostMessageW, RegisterClassExW,
                SendMessageTimeoutW, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                SystemParametersInfoW, TranslateMessage, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV,
                HWND_TOP, MSG, PM_REMOVE, SMTO_NORMAL, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
                SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SWP_FRAMECHANGED, SWP_NOACTIVATE,
                SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CLOSE, WM_DISPLAYCHANGE, WM_ERASEBKGND,
                WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE,
                WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
};

const FX_OVERLAY_CLASS: PCWSTR = w!("OrumiWallFxOverlayWnd");
const MAX_GPU_TEX_DIM: u32 = 4096;

const WALLFX_HLSL: &str = include_str!("../assets/wallfx/wallfx.hlsl");
pub const UPDATE_MASKS_PY: &str = include_str!("../assets/wallfx/update-masks.py");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionMode {
    Auto,
    Contagion,
    Outline,
}

impl TransitionMode {
    pub fn parse(s: &str) -> Self {
        match s {
            "contagion" => Self::Contagion,
            "outline" => Self::Outline,
            _ => Self::Auto,
        }
    }
}

/// Locate pre-generated Outline masks (`<stem>-campo.png` and `<stem>-linea.png`) for a wallpaper.
/// Checks Orumi's cache `masks/` directory first, then `<wallpaper_dir>/masks/`.
pub fn find_outline_masks(
    target: &Path,
    cache_masks_dir: Option<&Path>,
) -> Option<(PathBuf, PathBuf)> {
    let stem = target.file_stem()?.to_str()?;
    let campo_name = format!("{stem}-campo.png");
    let linea_name = format!("{stem}-linea.png");

    let mut dirs: Vec<PathBuf> = Vec::with_capacity(2);
    if let Some(d) = cache_masks_dir {
        dirs.push(d.to_path_buf());
    }
    if let Some(parent) = target.parent() {
        dirs.push(parent.join("masks"));
    }

    for dir in dirs {
        let campo = dir.join(&campo_name);
        let linea = dir.join(&linea_name);
        if campo.is_file() && linea.is_file() {
            return Some((campo, linea));
        }
    }
    None
}

const SPREAD_PAIRS: [(&[u8], &[u8]); 12] = [
    (
        include_bytes!("../assets/wallfx/spread/spread-0.png"),
        include_bytes!("../assets/wallfx/spread/spread-0-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-1.png"),
        include_bytes!("../assets/wallfx/spread/spread-1-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-2.png"),
        include_bytes!("../assets/wallfx/spread/spread-2-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-3.png"),
        include_bytes!("../assets/wallfx/spread/spread-3-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-4.png"),
        include_bytes!("../assets/wallfx/spread/spread-4-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-5.png"),
        include_bytes!("../assets/wallfx/spread/spread-5-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-6.png"),
        include_bytes!("../assets/wallfx/spread/spread-6-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-7.png"),
        include_bytes!("../assets/wallfx/spread/spread-7-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-8.png"),
        include_bytes!("../assets/wallfx/spread/spread-8-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-9.png"),
        include_bytes!("../assets/wallfx/spread/spread-9-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-10.png"),
        include_bytes!("../assets/wallfx/spread/spread-10-liso.png"),
    ),
    (
        include_bytes!("../assets/wallfx/spread/spread-11.png"),
        include_bytes!("../assets/wallfx/spread/spread-11-liso.png"),
    ),
];

static APPLY_TICKET: AtomicU64 = AtomicU64::new(0);
static FX_CANCEL: AtomicBool = AtomicBool::new(false);
static ACTIVE_OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static FX_MUTEX: Mutex<()> = Mutex::new(());

const HR_DXGI_STATUS_OCCLUDED: HRESULT = HRESULT(0x087A_0001u32 as i32);
const HR_DXGI_ERROR_DEVICE_REMOVED: HRESULT = HRESULT(0x887A_0005u32 as i32);
const HR_DXGI_ERROR_DEVICE_HUNG: HRESULT = HRESULT(0x887A_0006u32 as i32);
const HR_DXGI_ERROR_DEVICE_RESET: HRESULT = HRESULT(0x887A_0007u32 as i32);
const HR_DXGI_ERROR_DRIVER_INTERNAL: HRESULT = HRESULT(0x887A_0020u32 as i32);

fn is_occluded(hr: HRESULT) -> bool {
    hr == HR_DXGI_STATUS_OCCLUDED
}

fn is_device_lost(hr: HRESULT) -> bool {
    hr == HR_DXGI_ERROR_DEVICE_REMOVED
        || hr == HR_DXGI_ERROR_DEVICE_HUNG
        || hr == HR_DXGI_ERROR_DEVICE_RESET
        || hr == HR_DXGI_ERROR_DRIVER_INTERNAL
}

fn is_superseded(ticket: u64) -> bool {
    APPLY_TICKET.load(Ordering::SeqCst) != ticket
}

fn cancel_active_transition() {
    FX_CANCEL.store(true, Ordering::SeqCst);
    let raw = ACTIVE_OVERLAY_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WallpaperFit {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    Span,
}

#[derive(Clone, Copy, Debug)]
struct WallpaperStyle {
    fit: WallpaperFit,
    bg_rgb: [f32; 3],
}

impl Default for WallpaperStyle {
    fn default() -> Self {
        Self {
            fit: WallpaperFit::Fill,
            bg_rgb: [0.0, 0.0, 0.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FxUniforms {
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
    crop_old: [f32; 4],
    crop_new: [f32; 4],
    ember: [f32; 4],
    ink: [f32; 4],
    bg_color: [f32; 4],
}

struct DesktopHost {
    parent: HWND,
    def_view: Option<HWND>,
    rect: RECT,
    kind: &'static str,
}

struct MonitorView {
    vp: D3D11_VIEWPORT,
    scissor: RECT,
    w: f32,
    h: f32,
    old_idx: usize,
    crop_old: [f32; 4],
    crop_new: [f32; 4],
}

struct D3dCore {
    factory: IDXGIFactory2,
    ctx: ID3D11DeviceContext,
    device: ID3D11Device,
}

// ---------- D3D11 helpers ----------

fn create_d3d_device() -> Result<D3dCore, String> {
    unsafe {
        let mut device: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;

        let hw_res = D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        );

        if hw_res.is_err() {
            device = None;
            ctx = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .map_err(|e| format!("D3D11CreateDevice(HW+WARP): {e}"))?;
        }

        let device = device.ok_or_else(|| "D3D11CreateDevice returned null device".to_string())?;
        let ctx = ctx.ok_or_else(|| "D3D11CreateDevice returned null context".to_string())?;
        let dxgi_dev: IDXGIDevice = device.cast().map_err(|e| format!("cast IDXGIDevice: {e}"))?;
        let adapter = dxgi_dev.GetAdapter().map_err(|e| format!("GetAdapter: {e}"))?;
        let factory: IDXGIFactory2 = adapter
            .GetParent()
            .map_err(|e| format!("GetParent IDXGIFactory2: {e}"))?;
        Ok(D3dCore {
            device,
            ctx,
            factory,
        })
    }
}

fn compile_shader(src: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut err: Option<ID3DBlob> = None;
        let res = D3DCompile(
            src.as_ptr() as *const c_void,
            src.len(),
            None,
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut err),
        );
        if let Err(e) = res {
            let msg = err
                .map(|b| {
                    let s = std::slice::from_raw_parts(
                        b.GetBufferPointer() as *const u8,
                        b.GetBufferSize(),
                    );
                    String::from_utf8_lossy(s).into_owned()
                })
                .unwrap_or_default();
            return Err(format!("D3DCompile ({e}): {msg}"));
        }
        let blob = blob.ok_or_else(|| "D3DCompile returned empty blob".to_string())?;
        let bytes = std::slice::from_raw_parts(
            blob.GetBufferPointer() as *const u8,
            blob.GetBufferSize(),
        );
        Ok(bytes.to_vec())
    }
}

fn create_texture_srv(
    device: &ID3D11Device,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<ID3D11ShaderResourceView, String> {
    if w == 0 || h == 0 {
        return Err("invalid zero-dimension texture".into());
    }
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "texture dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err(format!(
            "texture buffer too small: got {}, need {}",
            rgba.len(),
            expected
        ));
    }

    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: rgba.as_ptr() as *const c_void,
        SysMemPitch: w * 4,
        SysMemSlicePitch: 0,
    };
    unsafe {
        let mut tex: Option<ID3D11Texture2D> = None;
        device
            .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
            .map_err(|e| format!("CreateTexture2D({w}x{h}): {e}"))?;
        let tex = tex.ok_or_else(|| "CreateTexture2D returned null".to_string())?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        device
            .CreateShaderResourceView(&tex, None, Some(&mut srv))
            .map_err(|e| format!("CreateShaderResourceView: {e}"))?;
        srv.ok_or_else(|| "CreateShaderResourceView returned null".to_string())
    }
}

fn create_constant_buffer<T>(device: &ID3D11Device) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    unsafe {
        let mut cb: Option<ID3D11Buffer> = None;
        device
            .CreateBuffer(&desc, None, Some(&mut cb))
            .map_err(|e| format!("CreateBuffer: {e}"))?;
        cb.ok_or_else(|| "CreateBuffer returned null".to_string())
    }
}

fn create_cull_none_scissor_rasterizer(
    device: &ID3D11Device,
) -> Result<ID3D11RasterizerState, String> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: BOOL(0),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: BOOL(1),
        ScissorEnable: BOOL(1),
        MultisampleEnable: BOOL(0),
        AntialiasedLineEnable: BOOL(0),
    };
    unsafe {
        let mut rs: Option<ID3D11RasterizerState> = None;
        device
            .CreateRasterizerState(&desc, Some(&mut rs))
            .map_err(|e| format!("CreateRasterizerState: {e}"))?;
        rs.ok_or_else(|| "CreateRasterizerState returned null".to_string())
    }
}

fn create_sampler(device: &ID3D11Device, filter: D3D11_FILTER) -> Result<ID3D11SamplerState, String> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: D3D11_FLOAT32_MAX,
    };
    unsafe {
        let mut samp: Option<ID3D11SamplerState> = None;
        device
            .CreateSamplerState(&desc, Some(&mut samp))
            .map_err(|e| format!("CreateSamplerState: {e}"))?;
        samp.ok_or_else(|| "CreateSamplerState returned null".to_string())
    }
}

// ---------- Wallpaper style, monitors & images ----------

fn get_desktop_wallpaper_style() -> WallpaperStyle {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let res = unsafe {
        let wp: Result<IDesktopWallpaper, _> = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL);
        wp.map(|w| {
            let fit = match w.GetPosition() {
                Ok(p) if p == DWPOS_FIT => WallpaperFit::Fit,
                Ok(p) if p == DWPOS_STRETCH => WallpaperFit::Stretch,
                Ok(p) if p == DWPOS_CENTER => WallpaperFit::Center,
                Ok(p) if p == DWPOS_TILE => WallpaperFit::Tile,
                Ok(p) if p == DWPOS_SPAN => WallpaperFit::Span,
                Ok(p) if p == DWPOS_FILL => WallpaperFit::Fill,
                _ => WallpaperFit::Fill,
            };
            let bg_rgb = match w.GetBackgroundColor() {
                Ok(c) => {
                    let v = c.0;
                    [
                        (v & 0xFF) as f32 / 255.0,
                        ((v >> 8) & 0xFF) as f32 / 255.0,
                        ((v >> 16) & 0xFF) as f32 / 255.0,
                    ]
                }
                Err(_) => [0.0, 0.0, 0.0],
            };
            WallpaperStyle { fit, bg_rgb }
        })
    };
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    res.unwrap_or_default()
}

fn get_monitor_wallpapers() -> Vec<(RECT, PathBuf)> {
    let mut out = Vec::new();
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    unsafe {
        let wp: Result<IDesktopWallpaper, _> = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL);
        if let Ok(w) = wp {
            if let Ok(count) = w.GetMonitorDevicePathCount() {
                for idx in 0..count {
                    let Ok(id_pw) = w.GetMonitorDevicePathAt(idx) else {
                        continue;
                    };
                    if !id_pw.0.is_null() {
                        let id_pcw = PCWSTR(id_pw.0);
                        if let Ok(rect) = w.GetMonitorRECT(id_pcw) {
                            if let Ok(wp_pw) = w.GetWallpaper(id_pcw) {
                                if !wp_pw.0.is_null() {
                                    if let Ok(s) = wp_pw.to_string() {
                                        let trimmed = s.trim();
                                        if !trimmed.is_empty() {
                                            let p = PathBuf::from(trimmed);
                                            if p.is_file() {
                                                out.push((rect, p));
                                            }
                                        }
                                    }
                                    CoTaskMemFree(Some(wp_pw.0 as *const c_void));
                                }
                            }
                        }
                        CoTaskMemFree(Some(id_pw.0 as *const c_void));
                    }
                }
            }
        }
    }
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    out
}

fn get_registry_wallpaper_path() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
    }
    None
}

fn resolve_old_wallpaper(last_wallpaper: Option<&str>) -> Option<PathBuf> {
    if let Some(rp) = get_registry_wallpaper_path() {
        if rp.is_file() {
            return Some(rp);
        }
    }
    if let Some(last) = last_wallpaper {
        let p = PathBuf::from(last);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let tw = PathBuf::from(appdata).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        if tw.is_file() {
            return Some(tw);
        }
    }
    None
}

pub fn set_desktop_wallpaper_spi(path: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let cleaned = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let mut wide: Vec<u16> = cleaned.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_mut_ptr().cast::<c_void>()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .map_err(|e| format!("SPI_SETDESKWALLPAPER({cleaned}): {e}"))
    }
}

fn decode_oriented_image(path: &Path) -> Result<DynamicImage, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
    if meta.len() == 0 {
        return Err(format!("empty image file: {}", path.display()));
    }

    let mut decoder = ImageReader::open(path)
        .map_err(|e| format!("open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("guess format {}: {e}", path.display()))?
        .into_decoder()
        .map_err(|e| format!("decoder {}: {e}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("decode {}: {e}", path.display()))?;
    img.apply_orientation(orientation);

    if img.width() == 0 || img.height() == 0 {
        return Err(format!("zero-dimension image: {}", path.display()));
    }
    Ok(img)
}

fn load_rgba_with_orig_size(path: &Path) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
    let mut img = decode_oriented_image(path)?;
    let (orig_w, orig_h) = (img.width(), img.height());
    if orig_w > MAX_GPU_TEX_DIM || orig_h > MAX_GPU_TEX_DIM {
        img = img.resize(MAX_GPU_TEX_DIM, MAX_GPU_TEX_DIM, FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err(format!("invalid decoded dimensions: {}", path.display()));
    }
    Ok((w, h, orig_w, orig_h, rgba.into_raw()))
}

fn load_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, _, _, rgba) = load_rgba_with_orig_size(path)?;
    Ok((w, h, rgba))
}

fn decode_embedded_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .map_err(|e| format!("decode spread png: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

fn windows_transcoded_dims(iw: u32, ih: u32, max_cap: u32) -> (u32, u32) {
    let min_side = iw.min(ih);
    if max_cap > 0 && min_side > max_cap {
        let scale = max_cap as f32 / min_side as f32;
        let tw = ((iw as f32) * scale).floor().max(1.0) as u32;
        let th = ((ih as f32) * scale).floor().max(1.0) as u32;
        (tw, th)
    } else {
        (iw.max(1), ih.max(1))
    }
}

fn cover_crop(iw: u32, ih: u32, sw: u32, sh: u32) -> [f32; 4] {
    let (iw, ih, sw, sh) = (
        iw.max(1) as f32,
        ih.max(1) as f32,
        sw.max(1) as f32,
        sh.max(1) as f32,
    );
    let s = (sw / iw).max(sh / ih);
    let w = sw / (iw * s);
    let h = sh / (ih * s);
    [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
}

fn fit_crop_at(
    iw: u32,
    ih: u32,
    mr_left: i32,
    mr_top: i32,
    sw: u32,
    sh: u32,
    fit: WallpaperFit,
) -> [f32; 4] {
    let (iw_f, ih_f, sw_f, sh_f) = (
        iw.max(1) as f32,
        ih.max(1) as f32,
        sw.max(1) as f32,
        sh.max(1) as f32,
    );
    match fit {
        WallpaperFit::Fill | WallpaperFit::Span => cover_crop(iw, ih, sw, sh),
        WallpaperFit::Stretch => [0.0, 0.0, 1.0, 1.0],
        WallpaperFit::Fit => {
            let s = (sw_f / iw_f).min(sh_f / ih_f);
            let w = sw_f / (iw_f * s);
            let h = sh_f / (ih_f * s);
            [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
        }
        WallpaperFit::Center => {
            let w = sw_f / iw_f;
            let h = sh_f / ih_f;
            [(1.0 - w) * 0.5, (1.0 - h) * 0.5, w, h]
        }
        WallpaperFit::Tile => [
            mr_left as f32 / iw_f,
            mr_top as f32 / ih_f,
            sw_f / iw_f,
            sh_f / ih_f,
        ],
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match (h * 6.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        (r + m).clamp(0.0, 1.0),
        (g + m).clamp(0.0, 1.0),
        (b + m).clamp(0.0, 1.0),
    ]
}

fn extract_ember_ink(w: u32, h: u32, rgba: &[u8]) -> ([f32; 4], [f32; 4]) {
    let needed = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .unwrap_or(usize::MAX);
    if w == 0 || h == 0 || rgba.len() < needed {
        return ([0.95, 0.55, 0.25, 1.0], [0.95, 0.95, 0.95, 1.0]);
    }

    let step_x = (w / 96).max(1);
    let step_y = (h / 54).max(1);
    let mut best_chroma = -1.0f32;
    let mut best_hsl = (0.08f32, 0.8f32, 0.65f32);
    let mut best_luma = -1.0f32;
    let mut best_ink = [0.95f32, 0.95, 0.95];

    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let idx = ((y * w + x) * 4) as usize;
            let r = rgba[idx] as f32 / 255.0;
            let g = rgba[idx + 1] as f32 / 255.0;
            let b = rgba[idx + 2] as f32 / 255.0;
            let (hh, ss, ll) = rgb_to_hsl(r, g, b);
            let chroma = ss * (1.0 - (2.0 * ll - 1.0).abs());
            if chroma > best_chroma {
                best_chroma = chroma;
                best_hsl = (hh, ss, ll);
            }
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            if lum > best_luma {
                best_luma = lum;
                best_ink = [r, g, b];
            }
            x += step_x;
        }
        y += step_y;
    }

    let lifted = hsl_to_rgb(
        best_hsl.0,
        best_hsl.1.max(0.55),
        best_hsl.2.clamp(0.62, 0.82),
    );
    (
        [lifted[0], lifted[1], lifted[2], 1.0],
        [best_ink[0], best_ink[1], best_ink[2], 1.0],
    )
}

// ---------- Desktop host (Progman / WorkerW) ----------

unsafe extern "system" fn fx_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE | WM_DISPLAYCHANGE => {
            FX_CANCEL.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn pump_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn ensure_z_order(hwnd: HWND, def_view: Option<HWND>) {
    if let Some(dv) = def_view {
        unsafe {
            if GetWindow(hwnd, GW_HWNDPREV).ok() != Some(dv) {
                let _ = SetWindowPos(
                    hwnd,
                    Some(dv),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

struct WorkerSearch {
    progman: HWND,
    workerw: Option<HWND>,
}

unsafe extern "system" fn find_workerw_behind_defview(top: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam.0 as *mut WorkerSearch);
        if top == ctx.progman {
            return BOOL(1);
        }
        if let Ok(dv) = FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
            if !dv.0.is_null() {
                if let Ok(ww) = FindWindowExW(None, Some(top), w!("WorkerW"), PCWSTR::null()) {
                    if !ww.0.is_null() {
                        ctx.workerw = Some(ww);
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }
}

fn resolve_desktop_host() -> Result<DesktopHost, String> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null())
            .map_err(|e| format!("FindWindowW(Progman): {e}"))?;

        let mut msg_res: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(1),
            SMTO_NORMAL,
            1000,
            Some(&mut msg_res),
        );

        // 1. Classic Win10 / Win11 23H2 path: SHELLDLL_DefView sits in a top-level WorkerW,
        //    and an empty WorkerW sibling immediately follows it behind the desktop icons.
        let mut search = WorkerSearch {
            progman,
            workerw: None,
        };
        let _ = EnumWindows(
            Some(find_workerw_behind_defview),
            LPARAM(&mut search as *mut WorkerSearch as isize),
        );

        if search.workerw.is_none() {
            let progman_has_child_ww =
                FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null())
                    .map(|h| !h.0.is_null())
                    .unwrap_or(false);
            if !progman_has_child_ww {
                let _ = SendMessageTimeoutW(
                    progman,
                    0x052C,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_NORMAL,
                    1000,
                    Some(&mut msg_res),
                );
                let _ = EnumWindows(
                    Some(find_workerw_behind_defview),
                    LPARAM(&mut search as *mut WorkerSearch as isize),
                );
            }
        }

        if let Some(workerw) = search.workerw {
            if !IsWindowVisible(workerw).as_bool() {
                let _ = ShowWindow(workerw, SW_SHOWNOACTIVATE);
            }
            let mut wr = RECT::default();
            if GetWindowRect(workerw, &mut wr).is_ok() && wr.right > wr.left && wr.bottom > wr.top {
                return Ok(DesktopHost {
                    parent: workerw,
                    def_view: None,
                    rect: wr,
                    kind: "workerw",
                });
            }
        }

        // 2. Win11 24H2+ raised desktop (and Win10 without animations): SHELLDLL_DefView stays in Progman.
        let def_view = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null())
            .map_err(|e| format!("FindWindowExW(SHELLDLL_DefView): {e}"))?;
        let mut pr = RECT::default();
        GetWindowRect(progman, &mut pr).map_err(|e| format!("GetWindowRect(Progman): {e}"))?;
        Ok(DesktopHost {
            parent: progman,
            def_view: Some(def_view),
            rect: pr,
            kind: "progman",
        })
    }
}

unsafe extern "system" fn enum_monitor_rects(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    unsafe {
        let list = &mut *(lparam.0 as *mut Vec<RECT>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            list.push(mi.rcMonitor);
        }
        BOOL(1)
    }
}

fn get_monitor_rects(fallback: RECT) -> Vec<RECT> {
    let mut rects: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_rects),
            LPARAM(&mut rects as *mut Vec<RECT> as isize),
        );
    }
    if rects.is_empty() {
        rects.push(fallback);
    }
    rects
}

fn rect_eq(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

fn span_slice(base: [f32; 4], lx: i32, ly: i32, mw: u32, mh: u32, sw: u32, sh: u32) -> [f32; 4] {
    let sw_f = sw.max(1) as f32;
    let sh_f = sh.max(1) as f32;
    let u0 = lx as f32 / sw_f;
    let v0 = ly as f32 / sh_f;
    let us = mw as f32 / sw_f;
    let vs = mh as f32 / sh_f;
    [
        base[0] + u0 * base[2],
        base[1] + v0 * base[3],
        us * base[2],
        vs * base[3],
    ]
}

fn build_monitor_views(
    host_hwnd: HWND,
    host_rect: RECT,
    sw: u32,
    sh: u32,
    rects: &[RECT],
    rect_old_idx: &[usize],
    old_orig_dims: &[(u32, u32)],
    nw: u32,
    nh: u32,
    fit: WallpaperFit,
) -> Vec<MonitorView> {
    let mut origin = POINT { x: 0, y: 0 };
    if unsafe { !ClientToScreen(host_hwnd, &mut origin).as_bool() } {
        origin = POINT {
            x: host_rect.left,
            y: host_rect.top,
        };
    }

    let span_new = cover_crop(nw, nh, sw, sh);
    let mut views = Vec::with_capacity(rects.len());

    for (i, &mr) in rects.iter().enumerate() {
        let lx = (mr.left - origin.x).clamp(0, sw as i32);
        let ly = (mr.top - origin.y).clamp(0, sh as i32);
        let rx = (mr.right - origin.x).clamp(lx, sw as i32);
        let ry = (mr.bottom - origin.y).clamp(ly, sh as i32);
        let mw = (rx - lx) as u32;
        let mh = (ry - ly) as u32;
        if mw == 0 || mh == 0 {
            continue;
        }
        let old_idx = rect_old_idx.get(i).copied().unwrap_or(0);
        let (ow, oh) = old_orig_dims.get(old_idx).copied().unwrap_or((sw, sh));
        let (crop_old, crop_new) = if fit == WallpaperFit::Span {
            let span_old = cover_crop(ow, oh, sw, sh);
            (
                span_slice(span_old, lx, ly, mw, mh, sw, sh),
                span_slice(span_new, lx, ly, mw, mh, sw, sh),
            )
        } else {
            let max_cap = sw.max(sh);
            let (eff_ow, eff_oh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                windows_transcoded_dims(ow, oh, max_cap)
            } else {
                (ow, oh)
            };
            let (eff_nw, eff_nh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                windows_transcoded_dims(nw, nh, max_cap)
            } else {
                (nw, nh)
            };
            (
                fit_crop_at(eff_ow, eff_oh, mr.left, mr.top, mw, mh, fit),
                fit_crop_at(eff_nw, eff_nh, mr.left, mr.top, mw, mh, fit),
            )
        };
        views.push(MonitorView {
            vp: D3D11_VIEWPORT {
                TopLeftX: lx as f32,
                TopLeftY: ly as f32,
                Width: mw as f32,
                Height: mh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            },
            scissor: RECT {
                left: lx,
                top: ly,
                right: rx,
                bottom: ry,
            },
            w: mw as f32,
            h: mh as f32,
            old_idx,
            crop_old,
            crop_new,
        });
    }

    if views.is_empty() {
        let (ow, oh) = old_orig_dims.first().copied().unwrap_or((sw, sh));
        views.push(MonitorView {
            vp: D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: sw as f32,
                Height: sh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            },
            scissor: RECT {
                left: 0,
                top: 0,
                right: sw as i32,
                bottom: sh as i32,
            },
            w: sw as f32,
            h: sh as f32,
            old_idx: 0,
            crop_old: {
                let (ew, eh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                    windows_transcoded_dims(ow, oh, sw.max(sh))
                } else {
                    (ow, oh)
                };
                fit_crop_at(ew, eh, 0, 0, sw, sh, fit)
            },
            crop_new: {
                let (ew, eh) = if matches!(fit, WallpaperFit::Center | WallpaperFit::Tile) {
                    windows_transcoded_dims(nw, nh, sw.max(sh))
                } else {
                    (nw, nh)
                };
                fit_crop_at(ew, eh, 0, 0, sw, sh, fit)
            },
        });
    }

    views
}

// ---------- GPU transition runner ----------

fn run_gpu_transition(
    old_path: &Path,
    new_path: &Path,
    cache_masks_dir: Option<&Path>,
    mode: TransitionMode,
    duration_ms: u32,
    ticket: u64,
) -> Result<bool, String> {
    FX_CANCEL.store(false, Ordering::SeqCst);
    if is_superseded(ticket) {
        return Ok(false);
    }

    let style = get_desktop_wallpaper_style();
    let host = resolve_desktop_host()?;
    let sw = (host.rect.right - host.rect.left).max(1) as u32;
    let sh = (host.rect.bottom - host.rect.top).max(1) as u32;
    let mon_rects = get_monitor_rects(host.rect);

    let outline_masks = if mode != TransitionMode::Contagion {
        find_outline_masks(new_path, cache_masks_dir)
    } else {
        None
    };
    let is_outline = outline_masks.is_some();

    // Resolve per-monitor old wallpapers (deduplicated so identical monitors decode once)
    let per_mon_wps = if mon_rects.len() > 1 {
        get_monitor_wallpapers()
    } else {
        Vec::new()
    };
    let mut unique_old_paths: Vec<PathBuf> = vec![old_path.to_path_buf()];
    let mut rect_old_idx: Vec<usize> = Vec::with_capacity(mon_rects.len());
    for &mr in &mon_rects {
        let matched = per_mon_wps
            .iter()
            .find(|(r, _)| rect_eq(*r, mr))
            .map(|(_, p)| p);
        if let Some(mp) = matched {
            if let Some(pos) = unique_old_paths.iter().position(|u| u == mp) {
                rect_old_idx.push(pos);
            } else {
                unique_old_paths.push(mp.clone());
                rect_old_idx.push(unique_old_paths.len() - 1);
            }
        } else {
            rect_old_idx.push(0);
        }
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let (spread_field, spread_line) = SPREAD_PAIRS[nanos % SPREAD_PAIRS.len()];

    let (old_decoded, new_res, field_res, line_res) = std::thread::scope(|s| {
        let old_handles: Vec<_> = unique_old_paths
            .iter()
            .map(|p| s.spawn(move || load_rgba_with_orig_size(p)))
            .collect();
        let h_new = s.spawn(|| load_rgba_with_orig_size(new_path));
        let masks_ref = &outline_masks;
        let h_field = s.spawn(move || match masks_ref {
            Some((campo, _)) => load_rgba(campo),
            None => decode_embedded_png(spread_field),
        });
        let h_line = s.spawn(move || match masks_ref {
            Some((_, linea)) => load_rgba(linea),
            None => decode_embedded_png(spread_line),
        });
        let olds: Vec<_> = old_handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("old decode panicked".into())))
            .collect();
        (
            olds,
            h_new.join().unwrap_or_else(|_| Err("new decode panicked".into())),
            h_field
                .join()
                .unwrap_or_else(|_| Err("field decode panicked".into())),
            h_line
                .join()
                .unwrap_or_else(|_| Err("line decode panicked".into())),
        )
    });

    let mut old_imgs = Vec::with_capacity(old_decoded.len());
    let mut old_orig_dims = Vec::with_capacity(old_decoded.len());
    for (idx, res) in old_decoded.into_iter().enumerate() {
        match res {
            Ok((w, h, ow, oh, rgba)) => {
                old_orig_dims.push((ow, oh));
                old_imgs.push(Some((w, h, rgba)));
            }
            Err(e) => {
                if idx == 0 {
                    return Err(e);
                }
                eprintln!("[wallfx] per-monitor old decode fallback: {e}");
                old_orig_dims.push(old_orig_dims[0]);
                old_imgs.push(None);
            }
        }
    }

    let (nw, nh, orig_nw, orig_nh, new_rgba) = new_res?;
    let (fw, fh, field_rgba) = field_res?;
    let (lw, lh, line_rgba) = line_res?;
    let (ember, ink) = extract_ember_ink(nw, nh, &new_rgba);

    if is_superseded(ticket) {
        return Ok(false);
    }

    let seed = (SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() % 100_000) as f32)
        .unwrap_or(17.0))
        / 1000.0;

    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(fx_wnd_proc),
            hInstance: HINSTANCE(hinst.0),
            lpszClassName: FX_OVERLAY_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let parent_ex = GetWindowLongPtrW(host.parent, GWL_EXSTYLE) as u32;
        let mut ex_style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
        if (parent_ex & WS_EX_NOREDIRECTIONBITMAP.0) != 0 {
            ex_style |= WS_EX_NOREDIRECTIONBITMAP;
        }

        let hwnd = CreateWindowExW(
            ex_style,
            FX_OVERLAY_CLASS,
            w!("orumi_wallfx"),
            WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            0,
            0,
            sw as i32,
            sh as i32,
            None,
            None,
            Some(HINSTANCE(hinst.0)),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        ACTIVE_OVERLAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

        struct HwndGuard {
            hwnd: HWND,
            parent: HWND,
        }
        impl Drop for HwndGuard {
            fn drop(&mut self) {
                ACTIVE_OVERLAY_HWND.store(0, Ordering::SeqCst);
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                    let _ = InvalidateRect(Some(self.parent), None, true);
                }
            }
        }
        let _guard = HwndGuard {
            hwnd,
            parent: host.parent,
        };

        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize,
        );
        SetParent(hwnd, Some(host.parent)).map_err(|e| format!("SetParent({}): {e}", host.kind))?;
        let insert_after = host.def_view.unwrap_or(HWND_TOP);
        SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            sw as i32,
            sh as i32,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        )
        .map_err(|e| format!("SetWindowPos({}): {e}", host.kind))?;

        let core = create_d3d_device()?;
        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: sw,
            Height: sh,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let swap_chain = core
            .factory
            .CreateSwapChainForHwnd(&core.device, hwnd, &sc_desc, None, None)
            .map_err(|e| format!("CreateSwapChainForHwnd: {e}"))?;

        let backbuf: ID3D11Texture2D = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer: {e}"))?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        core.device
            .CreateRenderTargetView(&backbuf, None, Some(&mut rtv))
            .map_err(|e| format!("CreateRenderTargetView: {e}"))?;
        let rtv = rtv.ok_or_else(|| "CreateRenderTargetView returned null".to_string())?;

        let vs_bytes = compile_shader(WALLFX_HLSL, s!("VSMain"), s!("vs_5_0"))?;
        let ps_bytes = compile_shader(WALLFX_HLSL, s!("PSMain"), s!("ps_5_0"))?;
        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps: Option<ID3D11PixelShader> = None;
        core.device
            .CreateVertexShader(&vs_bytes, None, Some(&mut vs))
            .map_err(|e| format!("CreateVS: {e}"))?;
        core.device
            .CreatePixelShader(&ps_bytes, None, Some(&mut ps))
            .map_err(|e| format!("CreatePS: {e}"))?;
        let vs = vs.ok_or_else(|| "CreateVertexShader returned null".to_string())?;
        let ps = ps.ok_or_else(|| "CreatePixelShader returned null".to_string())?;

        let cb = create_constant_buffer::<FxUniforms>(&core.device)?;
        let rs = create_cull_none_scissor_rasterizer(&core.device)?;
        let samp_lin = create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
        let samp_pt = create_sampler(&core.device, D3D11_FILTER_MIN_MAG_MIP_POINT)?;

        let mut old_srvs: Vec<ID3D11ShaderResourceView> = Vec::with_capacity(old_imgs.len());
        for (idx, opt_img) in old_imgs.iter().enumerate() {
            if let Some((w, h, rgba)) = opt_img {
                old_srvs.push(create_texture_srv(&core.device, *w, *h, rgba)?);
            } else if idx > 0 {
                old_srvs.push(old_srvs[0].clone());
            }
        }
        let new_srv = create_texture_srv(&core.device, nw, nh, &new_rgba)?;
        let field_srv = create_texture_srv(&core.device, fw, fh, &field_rgba)?;
        let line_srv = create_texture_srv(&core.device, lw, lh, &line_rgba)?;

        struct D3dFlushGuard(ID3D11DeviceContext);
        impl Drop for D3dFlushGuard {
            fn drop(&mut self) {
                unsafe {
                    self.0.ClearState();
                    self.0.Flush();
                }
            }
        }
        let _flush_guard = D3dFlushGuard(core.ctx.clone());

        let views = build_monitor_views(
            host.parent,
            host.rect,
            sw,
            sh,
            &mon_rects,
            &rect_old_idx,
            &old_orig_dims,
            orig_nw,
            orig_nh,
            style.fit,
        );
        let bg_color = [
            style.bg_rgb[0],
            style.bg_rgb[1],
            style.bg_rgb[2],
            if style.fit == WallpaperFit::Tile {
                1.0
            } else {
                0.0
            },
        ];
        let clear_rgba = [style.bg_rgb[0], style.bg_rgb[1], style.bg_rgb[2], 1.0];

        let mode_f = if is_outline { 1.0 } else { 0.0 };
        let draw_frame = |t: f32| -> Result<(), String> {
            core.ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            core.ctx.ClearRenderTargetView(&rtv, &clear_rgba);
            core.ctx.RSSetState(&rs);
            core.ctx.VSSetShader(&vs, None);
            core.ctx.PSSetShader(&ps, None);
            core.ctx
                .PSSetSamplers(0, Some(&[Some(samp_lin.clone()), Some(samp_pt.clone())]));
            core.ctx
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            for mv in &views {
                let old_srv = old_srvs.get(mv.old_idx).unwrap_or(&old_srvs[0]);
                let uniforms = FxUniforms {
                    p0: [t, mode_f, mv.w, mv.h], // 0.0 = contagion, 1.0 = outline
                    p1: [fw as f32, fh as f32, lw as f32, lh as f32],
                    p2: [0.9, 1.5, 16.0, seed],
                    crop_old: mv.crop_old,
                    crop_new: mv.crop_new,
                    ember,
                    ink,
                    bg_color,
                };
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                core.ctx
                    .Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| format!("Map CB: {e}"))?;
                std::ptr::copy_nonoverlapping(&uniforms, mapped.pData as *mut FxUniforms, 1);
                core.ctx.Unmap(&cb, 0);

                core.ctx.RSSetViewports(Some(&[mv.vp]));
                core.ctx.RSSetScissorRects(Some(&[mv.scissor]));
                core.ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
                core.ctx.PSSetShaderResources(
                    0,
                    Some(&[
                        Some(old_srv.clone()),
                        Some(new_srv.clone()),
                        Some(field_srv.clone()),
                        Some(line_srv.clone()),
                    ]),
                );
                core.ctx.Draw(3, 0);
            }

            let hr = swap_chain.Present(1, DXGI_PRESENT(0));
            if is_occluded(hr) {
                std::thread::sleep(Duration::from_millis(16));
                return Ok(());
            }
            if is_device_lost(hr) {
                return Err(format!("GPU device lost/reset during Present: {hr:?}"));
            }
            hr.ok().map_err(|e| format!("Present: {e}"))
        };

        if is_superseded(ticket) {
            return Ok(false);
        }

        // 1. Commit two opaque t=0.0 frames (exact old wallpaper) to DWM before SPI changes it underneath.
        draw_frame(0.0)?;
        draw_frame(0.0)?;

        // 2. Apply SPI_SETDESKWALLPAPER concurrently while the animation plays.
        let spi_done = Arc::new(AtomicBool::new(false));
        let spi_flag = spi_done.clone();
        let bg_new = new_path.to_path_buf();
        let spi_t0 = Instant::now();
        let spi_handle = std::thread::spawn(move || {
            let res = if is_superseded(ticket) {
                Ok(false)
            } else {
                set_desktop_wallpaper_spi(&bg_new).map(|()| true)
            };
            spi_flag.store(true, Ordering::SeqCst);
            res
        });

        // 3. Play the shader smoothly at vsync rate.
        let eff_ms = if is_outline && duration_ms == 1800 {
            2000
        } else {
            duration_ms
        };
        let duration = Duration::from_millis(eff_ms.clamp(300, 6000) as u64);
        let t_start = Instant::now();
        let mut spi_done_at: Option<Instant> = None;

        loop {
            pump_messages();
            if FX_CANCEL.load(Ordering::SeqCst) || is_superseded(ticket) {
                break;
            }
            if spi_done_at.is_none() && spi_done.load(Ordering::SeqCst) {
                spi_done_at = Some(Instant::now());
            }

            ensure_z_order(hwnd, host.def_view);

            let t =
                ((Instant::now() - t_start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
            if let Err(e) = draw_frame(t) {
                eprintln!("[wallfx] frame interrupted: {e}");
                break;
            }
            ensure_z_order(hwnd, host.def_view);

            if t >= 1.0 {
                let settled = spi_done_at
                    .map(|done| done.elapsed() >= Duration::from_millis(900))
                    .unwrap_or(false);
                if settled || spi_t0.elapsed() >= Duration::from_secs(6) {
                    break;
                }
            }
        }

        let spi_ok = match spi_handle.join() {
            Ok(Ok(ok)) => ok,
            Ok(Err(e)) => {
                eprintln!("[wallfx] background SPI failed: {e}");
                false
            }
            Err(_) => {
                eprintln!("[wallfx] background SPI thread panicked");
                false
            }
        };

        Ok(spi_ok)
    }
}

/// Apply `target_path` as the desktop wallpaper with a GPU transition (Outline or Contagion).
/// Returns `Ok(true)` if this call applied the wallpaper, `Ok(false)` if superseded by a newer call.
pub fn apply_with_transition(
    target_path: &Path,
    last_wallpaper: Option<&str>,
    cache_masks_dir: Option<&Path>,
    mode: TransitionMode,
    duration_ms: u32,
) -> Result<bool, String> {
    let my_ticket = APPLY_TICKET.fetch_add(1, Ordering::SeqCst) + 1;
    cancel_active_transition();

    let _guard = FX_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    if is_superseded(my_ticket) {
        return Ok(false);
    }

    let old_path = resolve_old_wallpaper(last_wallpaper);
    let mut desktop_applied = false;

    if let Some(old) = old_path {
        // Skip animation if switching to the exact same file.
        let same = std::fs::canonicalize(&old)
            .ok()
            .zip(std::fs::canonicalize(target_path).ok())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if !same {
            match run_gpu_transition(
                &old,
                target_path,
                cache_masks_dir,
                mode,
                duration_ms,
                my_ticket,
            ) {
                Ok(applied) => desktop_applied = applied,
                Err(e) => eprintln!("[wallfx] GPU transition failed (falling back): {e}"),
            }
        }
    }

    if is_superseded(my_ticket) {
        return Ok(false);
    }

    if !desktop_applied {
        set_desktop_wallpaper_spi(target_path)?;
    }
    Ok(true)
}
