use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{PhysicalPosition, PhysicalSize, Window, WindowPosition, WindowSize};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMNCRP_ENABLED, DWMWA_NCRENDERING_POLICY,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongPtrW, SendMessageW, SetWindowLongPtrW, SystemParametersInfoW,
    GWL_STYLE, HICON, ICON_BIG, ICON_SMALL, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WM_SETICON, WS_MAXIMIZEBOX,
};

/// Parity C#: min 400×620, max 1300×900, default 480×700 (physical px in window_size file).
pub const MIN_W: u32 = 400;
pub const MIN_H: u32 = 620;
pub const MAX_W: u32 = 1300;
pub const MAX_H: u32 = 900;
pub const DEF_W: u32 = 480;
pub const DEF_H: u32 = 700;

/// Last in-bounds size/pos — restore after Win11 top-snap / maximize (not clamp to MAX).
static LAST_W: AtomicU32 = AtomicU32::new(DEF_W);
static LAST_H: AtomicU32 = AtomicU32::new(DEF_H);
static LAST_X: AtomicI32 = AtomicI32::new(0);
static LAST_Y: AtomicI32 = AtomicI32::new(0);
static HAS_POS: AtomicBool = AtomicBool::new(false);

/// Settle-detect for `window_size` write (~300ms idle at 50ms size-guard poll).
const SETTLE_POLLS: u32 = 6;
static SEEN_W: AtomicU32 = AtomicU32::new(0);
static SEEN_H: AtomicU32 = AtomicU32::new(0);
static SIZE_DIRTY: AtomicBool = AtomicBool::new(false);
static SIZE_IDLE: AtomicU32 = AtomicU32::new(0);

fn remember_bounds(window: &Window, w: u32, h: u32) {
    LAST_W.store(w, Ordering::Relaxed);
    LAST_H.store(h, Ordering::Relaxed);
    let p = window.position();
    LAST_X.store(p.x, Ordering::Relaxed);
    LAST_Y.store(p.y, Ordering::Relaxed);
    HAS_POS.store(true, Ordering::Relaxed);
}

pub(super) fn hwnd(window: &Window) -> Option<HWND> {
    let holder = window.window_handle();
    let handle = holder.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Parity C# `Window.Activated` — true when this HWND is the foreground window.
pub fn is_foreground(window: &Window) -> bool {
    let Some(ours) = hwnd(window) else {
        return false;
    };
    unsafe { GetForegroundWindow() == ours }
}

pub fn focus_window(window: &Window) {
    if let Some(h) = hwnd(window) {
        super::instance::bring_hwnd_to_front(h);
    }
}

/// Unminimize + foreground — cold start and every deeplink apply.
pub fn activate_window(window: &Window) {
    window.set_minimized(false);
    focus_window(window);
}

/// Taskbar / Alt+Tab via ExtractIconExW → WM_SETICON (ICON_BIG + ICON_SMALL).
pub fn apply_app_icon(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let path = HSTRING::from(exe.as_os_str());
    let mut large = HICON::default();
    let mut small = HICON::default();
    if unsafe { ExtractIconExW(&path, 0, Some(&mut large), Some(&mut small), 1) } == 0 {
        return;
    }
    unsafe {
        if !large.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(large.0 as isize)),
            );
        }
        if !small.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small.0 as isize)),
            );
        }
    }
}

/// OS drop-shadow only. Corner radius is Slint-only.
pub fn apply_dwm_shadow(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    unsafe {
        let policy = DWMNCRP_ENABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const _ as *const _,
            std::mem::size_of_val(&policy) as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

/// Drop maximize box only (no WndProc — subclass broke drag).
pub fn clear_maximize_box(window: &Window) {
    let Some(hwnd) = hwnd(window) else { return };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_MAXIMIZEBOX.0 as isize));
    }
}

fn work_area() -> RECT {
    let mut work = RECT::default();
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    work
}

fn clamp_size(w: u32, h: u32, work: RECT) -> (u32, u32) {
    let max_w = MAX_W.min((work.right - work.left).max(0) as u32);
    let max_h = MAX_H.min((work.bottom - work.top).max(0) as u32);
    (
        w.clamp(MIN_W, max_w.max(MIN_W)),
        h.clamp(MIN_H, max_h.max(MIN_H)),
    )
}

fn center_at(window: &Window, w: u32, h: u32) {
    let work = work_area();
    let x = work.left + (work.right - work.left - w as i32) / 2;
    let y = work.top + (work.bottom - work.top - h as i32) / 2;
    window.set_position(WindowPosition::Physical(PhysicalPosition::new(x, y)));
}

/// Load `%LOCALAPPDATA%\DemarVpn\window_size` (`W,H`) — same file as C#.
pub fn load_window_size() -> (u32, u32) {
    let work = work_area();
    let raw = demar_vpn_core::paths::read_text(&demar_vpn_core::paths::window_size_path())
        .ok()
        .and_then(|s| {
            let mut p = s.trim().split(',');
            let w: u32 = p.next()?.parse().ok()?;
            let h: u32 = p.next()?.parse().ok()?;
            (w > 0 && h > 0).then_some((w, h))
        });
    let (w, h) = raw.unwrap_or((DEF_W, DEF_H));
    clamp_size(w, h, work)
}

/// Persist physical size to `%LOCALAPPDATA%\DemarVpn\window_size`. Never write snapped/fullscreen.
pub fn save_window_size(window: &Window) {
    if window.is_maximized() {
        return;
    }
    let s = window.size();
    let work = work_area();
    let ww = (work.right - work.left).max(0) as u32;
    let wh = (work.bottom - work.top).max(0) as u32;
    // Skip persist if still at (near) monitor size from a snap race.
    if s.width >= ww.saturating_sub(2) && s.height >= wh.saturating_sub(2) {
        return;
    }
    let (w, h) = clamp_size(s.width, s.height, work);
    let _ = demar_vpn_core::paths::write_text(
        &demar_vpn_core::paths::window_size_path(),
        format!("{w},{h}"),
    );
}

fn baseline_size(w: u32, h: u32) {
    SEEN_W.store(w, Ordering::Relaxed);
    SEEN_H.store(h, Ordering::Relaxed);
    SIZE_DIRTY.store(false, Ordering::Relaxed);
    SIZE_IDLE.store(0, Ordering::Relaxed);
}

/// Call after `enforce_size_limits` on the size-guard poll. Writes once size stops changing.
pub fn tick_persist_size(window: &Window) {
    let s = window.size();
    let (w, h) = (s.width, s.height);
    let changed = SEEN_W.swap(w, Ordering::Relaxed) != w || SEEN_H.swap(h, Ordering::Relaxed) != h;
    if changed {
        SIZE_DIRTY.store(true, Ordering::Relaxed);
        SIZE_IDLE.store(0, Ordering::Relaxed);
        return;
    }
    if !SIZE_DIRTY.load(Ordering::Relaxed) {
        return;
    }
    if SIZE_IDLE.fetch_add(1, Ordering::Relaxed) + 1 < SETTLE_POLLS {
        return;
    }
    SIZE_DIRTY.store(false, Ordering::Relaxed);
    save_window_size(window);
}

pub fn apply_saved_size_and_center(window: &Window) {
    window.set_maximized(false);
    let (w, h) = load_window_size();
    window.set_size(WindowSize::Physical(PhysicalSize::new(w, h)));
    center_at(window, w, h);
    remember_bounds(window, w, h);
    baseline_size(w, h);
}

pub fn enforce_size_limits(window: &Window) {
    let work = work_area();
    let (max_w, max_h) = clamp_size(MAX_W, MAX_H, work);
    let s = window.size();
    let ww = (work.right - work.left).max(0) as u32;
    let wh = (work.bottom - work.top).max(0) as u32;
    let snap = window.is_maximized()
        || (s.width >= ww.saturating_sub(2) && s.height >= wh.saturating_sub(2));
    let over = s.width > max_w || s.height > max_h;
    if !snap && !over {
        remember_bounds(window, s.width, s.height);
        return;
    }
    window.set_maximized(false);
    let (w, h) = if snap {
        clamp_size(
            LAST_W.load(Ordering::Relaxed),
            LAST_H.load(Ordering::Relaxed),
            work,
        )
    } else {
        clamp_size(s.width.min(max_w), s.height.min(max_h), work)
    };
    window.set_size(WindowSize::Physical(PhysicalSize::new(w, h)));
    if snap && HAS_POS.load(Ordering::Relaxed) {
        window.set_position(WindowPosition::Physical(PhysicalPosition::new(
            LAST_X.load(Ordering::Relaxed),
            LAST_Y.load(Ordering::Relaxed),
        )));
    }
}
