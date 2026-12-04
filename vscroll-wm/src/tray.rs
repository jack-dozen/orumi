//! Session-end watcher (`WM_QUERYENDSESSION`/`WM_ENDSESSION`) and autostart helpers
//! for the `vscroll-wm` sidecar.
//!
//! When running under ORUMI (`--no-tray`), ORUMI owns the system tray icon, while the
//! hidden session watcher window here ensures all tiled/parked windows are restored
//! synchronously on Windows logoff or shutdown.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Sent to the main thread: toggle the paused state.
pub const WM_TRAY_PAUSE: u32 = WM_APP + 5;
/// Sent to the main thread: reload the configuration file.
pub const WM_TRAY_RELOAD: u32 = WM_APP + 6;
/// Sent to the main thread: open / close the cheatsheet.
pub const WM_TRAY_HELP: u32 = WM_APP + 12;
/// Sent to the main thread on logoff / shutdown (`wParam`: 0 = query, 1 = ending, 2 = cancelled).
pub const WM_TRAY_SESSION_END: u32 = WM_APP + 27;
/// Sent to the main thread: exit cleanly and relaunch elevated via UAC (`runas`).
pub const WM_TRAY_ELEVATE: u32 = WM_APP + 28;

/// True = the app is paused: windows are restored to their original positions
/// and all hotkeys are passed through to Windows as usual.
pub static PAUSED: AtomicBool = AtomicBool::new(false);

static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);
static SESSION_HWND: AtomicIsize = AtomicIsize::new(0);
static SESSION_WAS_PAUSED: AtomicBool = AtomicBool::new(false);

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("vscroll-wm");

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// ---------------------------------------------------------------- autostart

#[allow(dead_code)]
pub fn autostart_enabled() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
        .is_ok()
    }
}

#[allow(dead_code)]
pub fn set_autostart(on: bool) -> bool {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let data = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(data.as_ptr() as *const c_void),
                (data.len() * std::mem::size_of::<u16>()) as u32,
            )
            .is_ok()
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_SUBKEY, RUN_VALUE).is_ok()
        }
    }
}

pub fn sync_state() {}

pub unsafe fn set_tip(_text: &str) {}

pub unsafe fn remove() {
    let raw = SESSION_HWND.swap(0, Ordering::AcqRel);
    if raw != 0 {
        let _ = DestroyWindow(HWND(raw as *mut c_void));
    }
}

// ---------------------------------------------------------------- session watcher

unsafe extern "system" fn session_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_QUERYENDSESSION {
        // Restore all windows synchronously before other apps save their positions.
        let was_paused = PAUSED.swap(true, Ordering::Relaxed);
        SESSION_WAS_PAUSED.store(was_paused, Ordering::Relaxed);
        crate::safety::restore_all();
        crate::taskbar::show_all();
        let _ = PostThreadMessageW(
            MAIN_THREAD.load(Ordering::Relaxed),
            WM_TRAY_SESSION_END,
            WPARAM(0),
            LPARAM(0),
        );
        return LRESULT(1); // TRUE: allow logoff / shutdown
    }
    if msg == WM_ENDSESSION {
        if wparam.0 != 0 {
            crate::safety::restore_all();
            crate::taskbar::shutdown();
            let _ = PostThreadMessageW(
                MAIN_THREAD.load(Ordering::Relaxed),
                WM_TRAY_SESSION_END,
                WPARAM(1),
                LPARAM(0),
            );
        } else if !SESSION_WAS_PAUSED.load(Ordering::Relaxed) {
            // Shutdown cancelled: re-enable tiling.
            PAUSED.store(false, Ordering::Relaxed);
            let _ = PostThreadMessageW(
                MAIN_THREAD.load(Ordering::Relaxed),
                WM_TRAY_SESSION_END,
                WPARAM(2),
                LPARAM(0),
            );
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Create a lightweight hidden top-level window to receive `WM_QUERYENDSESSION` / `WM_ENDSESSION`.
pub unsafe fn create_session_watcher(main_thread: u32) -> bool {
    MAIN_THREAD.store(main_thread, Ordering::Relaxed);
    let Ok(hmod) = GetModuleHandleW(None) else {
        return false;
    };
    let hinst = HINSTANCE(hmod.0);
    let class = w!("VScrollWmSessionWnd");

    let wc = WNDCLASSW {
        lpfnWndProc: Some(session_proc),
        hInstance: hinst,
        lpszClassName: class,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return false;
    }
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class,
        w!("vscroll-wm"),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(hinst),
        None,
    ) else {
        return false;
    };
    SESSION_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    true
}
