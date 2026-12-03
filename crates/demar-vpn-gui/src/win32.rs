//! Single-instance, DWM shadow, center, window size persist (parity C# DemarVpn).
//! No WndProc subclass — it broke WindowMoveArea drag.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{PhysicalPosition, PhysicalSize, Window, WindowPosition, WindowSize};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HGLOBAL, HWND, LPARAM, RECT,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMNCRP_ENABLED, DWMWA_NCRENDERING_POLICY,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentProcessId, GetCurrentThreadId,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ActivateKeyboardLayout, GetKeyboardLayout, LoadKeyboardLayoutW, ACTIVATE_KEYBOARD_LAYOUT_FLAGS,
    HKL, KLF_ACTIVATE,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, GW_OWNER, GWL_STYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, SPI_GETWORKAREA, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_MAXIMIZEBOX,
};
use windows::core::PWSTR;

const MUTEX_NAME: PCWSTR = windows::core::w!("Local\\DemarVpn");
const EN_US_KLID: PCWSTR = windows::core::w!("00000409");

/// Previous HKL while promo (or similar) forces US English — parity C# `KeyboardLayout`.
static PREV_HKL: Mutex<Option<isize>> = Mutex::new(None);

/// Switch to EN-US and remember the prior layout (promo input).
pub fn keyboard_prefer_us_english() {
    let cur = unsafe { GetKeyboardLayout(0) };
    if let Ok(mut g) = PREV_HKL.lock() {
        if g.is_none() {
            *g = Some(cur.0 as isize);
        }
    }
    if let Ok(hkl) = unsafe { LoadKeyboardLayoutW(EN_US_KLID, KLF_ACTIVATE) } {
        let _ = unsafe { ActivateKeyboardLayout(hkl, ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)) };
    }
}

/// Restore layout saved by [`keyboard_prefer_us_english`].
pub fn keyboard_restore() {
    let prev = PREV_HKL.lock().ok().and_then(|mut g| g.take());
    let Some(raw) = prev.filter(|&h| h != 0) else {
        return;
    };
    let _ = unsafe { ActivateKeyboardLayout(HKL(raw as *mut _), ACTIVATE_KEYBOARD_LAYOUT_FLAGS(0)) };
}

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

fn remember_bounds(window: &Window, w: u32, h: u32) {
    LAST_W.store(w, Ordering::Relaxed);
    LAST_H.store(h, Ordering::Relaxed);
    let p = window.position();
    LAST_X.store(p.x, Ordering::Relaxed);
    LAST_Y.store(p.y, Ordering::Relaxed);
    HAS_POS.store(true, Ordering::Relaxed);
}

pub struct InstanceGuard(windows::Win32::Foundation::HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn claim_or_activate() -> InstanceGuard {
    let handle = unsafe { CreateMutexW(None, false, MUTEX_NAME) }.expect("CreateMutexW");
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(uri) =
            demar_vpn_core::protocol::find_demar_uri(args.iter().map(String::as_str))
        {
            demar_vpn_core::protocol::write_pending_uri(&uri);
        }
        if let Some(hwnd) = find_peer_hwnd() {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 {
                let _ = unsafe { AllowSetForegroundWindow(pid) };
            }
            bring_to_front(hwnd);
        }
        std::process::exit(0);
    }
    InstanceGuard(handle)
}

fn find_peer_hwnd() -> Option<HWND> {
    let self_pid = unsafe { GetCurrentProcessId() };
    static FOUND: AtomicIsize = AtomicIsize::new(0);
    FOUND.store(0, Ordering::SeqCst);

    unsafe extern "system" fn proc(hwnd: HWND, self_pid: LPARAM) -> BOOL {
        let self_pid = self_pid.0 as u32;
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == self_pid {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        if unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or_default() != HWND::default() {
            return BOOL(1);
        }
        let mut buf = [0u16; 96];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if n <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title.starts_with("Demar VPN") {
            FOUND.store(hwnd.0 as isize, Ordering::SeqCst);
            return BOOL(0);
        }
        BOOL(1)
    }

    let _ = unsafe { EnumWindows(Some(proc), LPARAM(self_pid as isize)) };
    let v = FOUND.load(Ordering::SeqCst);
    (v != 0).then_some(HWND(v as *mut _))
}

fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let cur = GetCurrentThreadId();
        let attached = fg_thread != 0
            && fg_thread != cur
            && AttachThreadInput(cur, fg_thread, true).as_bool();
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(cur, fg_thread, false);
        }
    }
}

fn hwnd(window: &Window) -> Option<HWND> {
    let holder = window.window_handle();
    let handle = holder.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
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

/// Persist physical size (parity C# Closed→window_size). Never write snapped/fullscreen sizes.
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

pub fn apply_saved_size_and_center(window: &Window) {
    window.set_maximized(false);
    let (w, h) = load_window_size();
    window.set_size(WindowSize::Physical(PhysicalSize::new(w, h)));
    center_at(window, w, h);
    remember_bounds(window, w, h);
}

/// Copy UTF-16 text to the Windows clipboard (snackbar / document copy).
pub fn set_clipboard_text(text: &str) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * 2;
    unsafe {
        let _ = OpenClipboard(None);
        let _ = EmptyClipboard();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let ptr = GlobalLock(h);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
                let _ = GlobalUnlock(h);
                let handle = windows::Win32::Foundation::HANDLE(h.0);
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(handle));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Read UTF-16 text from the Windows clipboard (empty if none / unavailable).
pub fn get_clipboard_text() -> String {
    unsafe {
        if OpenClipboard(None).is_err() {
            return String::new();
        }
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32);
        let text = match handle {
            Ok(h) if !h.is_invalid() => {
                let hg = HGLOBAL(h.0);
                let ptr = GlobalLock(hg);
                if ptr.is_null() {
                    String::new()
                } else {
                    let slice = std::slice::from_raw_parts(ptr as *const u16, 1_048_576);
                    let len = slice.iter().position(|&c| c == 0).unwrap_or(0);
                    let s = String::from_utf16_lossy(&slice[..len]);
                    let _ = GlobalUnlock(hg);
                    s
                }
            }
            _ => String::new(),
        };
        let _ = CloseClipboard();
        text
    }
}

/// After Slint `StyledText.copy()`, push via Win32 (fallback to `plain` if selection empty).
pub fn ensure_clipboard_text(plain: &str) {
    let got = get_clipboard_text();
    let text = if got.trim().is_empty() { plain } else { got.as_str() };
    if !text.is_empty() {
        set_clipboard_text(text);
    }
}

pub fn open_url(url: &str) {
    if url.is_empty() {
        return;
    }
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    // Direct shell open — no `cmd /C start` (avoids console flash).
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        demar_vpn_core::app_log::append(&format!(
            "link open failed: {url} — ShellExecute={ret:?}"
        ));
    }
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

#[derive(Debug, Clone)]
pub struct RunningExe {
    pub name: String,
    pub path: String,
}

fn process_image_path(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return None;
    }
    unsafe {
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(proc);
        if ok.is_err() || size == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

fn insert_exe(map: &mut std::collections::HashMap<String, String>, path: String) {
    let id = demar_vpn_core::domain::vpn::tun::exe::normalize(&path);
    if demar_vpn_core::domain::vpn::tun::exe::is_exe_name(&id)
        && !demar_vpn_core::domain::vpn::tun::exe::is_self(&id)
    {
        map.entry(id).or_insert(path);
    }
}

fn sorted_exes(map: std::collections::HashMap<String, String>) -> Vec<RunningExe> {
    let mut out: Vec<RunningExe> = map
        .into_iter()
        .map(|(name, path)| RunningExe { name, path })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Visible top-level windowed process exes — parity C# `RunningExes`.
pub fn running_window_exes() -> Vec<RunningExe> {
    use std::collections::HashMap;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    struct Ctx {
        pids: HashMap<u32, ()>,
    }
    let mut ctx = Ctx {
        pids: HashMap::new(),
    };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            if GetWindow(hwnd, GW_OWNER)
                .ok()
                .is_some_and(|h| !h.is_invalid())
            {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                ctx.pids.insert(pid, ());
            }
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }

    let mut map = HashMap::new();
    for pid in ctx.pids.keys().copied() {
        if let Some(path) = process_image_path(pid) {
            insert_exe(&mut map, path);
        }
    }
    sorted_exes(map)
}

/// Every accessible process image (.exe), deduped by name.
pub fn running_all_exes() -> Vec<RunningExe> {
    use std::collections::HashMap;
    use windows::Win32::System::ProcessStatus::EnumProcesses;

    let mut pids = vec![0u32; 1024];
    let map = loop {
        let mut bytes = 0u32;
        let ok = unsafe {
            EnumProcesses(
                pids.as_mut_ptr(),
                (pids.len() * std::mem::size_of::<u32>()) as u32,
                &mut bytes,
            )
        };
        if ok.is_err() {
            return Vec::new();
        }
        let count = (bytes as usize) / std::mem::size_of::<u32>();
        if count < pids.len() {
            let mut map = HashMap::new();
            for &pid in &pids[..count] {
                if let Some(path) = process_image_path(pid) {
                    insert_exe(&mut map, path);
                }
            }
            break map;
        }
        pids.resize(pids.len() * 2, 0);
    };
    sorted_exes(map)
}

/// Windowed apps first, then other processes not already listed.
pub fn running_picker_exes() -> (Vec<RunningExe>, Vec<RunningExe>) {
    use std::collections::HashSet;

    let windowed = running_window_exes();
    let names: HashSet<String> = windowed.iter().map(|e| e.name.clone()).collect();
    let rest = running_all_exes()
        .into_iter()
        .filter(|e| !names.contains(&e.name))
        .collect();
    (windowed, rest)
}

/// Extract associated exe icon as RGBA8 — parity C# `TryExeIcon`.
/// Prefers shell ExtraLarge (48px) image list for sharp downscale in UI.
pub fn exe_icon_rgba(path: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::UI::Controls::{IImageList, ILD_PRESERVEALPHA, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
        SHGFI_SYSICONINDEX, SHIL_EXTRALARGE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON};

    if path.is_empty() || !std::path::Path::new(path).is_file() {
        return None;
    }
    let wide: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let size = size.max(16);

    let icon: HICON = unsafe {
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        let from_list = if ok != 0 {
            SHGetImageList::<IImageList>(SHIL_EXTRALARGE as i32)
                .ok()
                .and_then(|list| {
                    list.GetIcon(info.iIcon, (ILD_TRANSPARENT | ILD_PRESERVEALPHA).0)
                        .ok()
                })
        } else {
            None
        };
        if let Some(h) = from_list {
            h
        } else {
            // Fallback: classic large associated icon
            let mut info = SHFILEINFOW::default();
            let ok = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut info),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if ok == 0 || info.hIcon.is_invalid() {
                return None;
            }
            info.hIcon
        }
    };

    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        if mem.is_invalid() {
            let _ = DestroyIcon(icon);
            let _ = ReleaseDC(None, screen);
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let Some(dib) = dib else {
            let _ = DeleteDC(mem);
            let _ = ReleaseDC(None, screen);
            let _ = DestroyIcon(icon);
            return None;
        };
        let byte_len = (size * size * 4) as usize;
        if !bits.is_null() {
            std::ptr::write_bytes(bits as *mut u8, 0, byte_len);
        }
        let old = SelectObject(mem, dib.into());
        let _ = DrawIconEx(mem, 0, 0, icon, size, size, 0, None, DI_NORMAL);
        let mut rgba = vec![0u8; byte_len];
        if !bits.is_null() {
            let src = std::slice::from_raw_parts(bits as *const u8, byte_len);
            // DIB is BGRA → RGBA
            for i in 0..(size * size) as usize {
                let o = i * 4;
                rgba[o] = src[o + 2];
                rgba[o + 1] = src[o + 1];
                rgba[o + 2] = src[o];
                rgba[o + 3] = src[o + 3];
            }
            // Legacy icons may leave alpha=0 — force opaque only then (keeps AA when alpha exists)
            let has_alpha = rgba.chunks_exact(4).any(|p| p[3] != 0);
            if !has_alpha {
                for px in rgba.chunks_exact_mut(4) {
                    if px[0] | px[1] | px[2] != 0 {
                        px[3] = 255;
                    }
                }
            }
        }
        let _ = SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        let _ = ReleaseDC(None, screen);
        let _ = DestroyIcon(icon);
        Some((size as u32, size as u32, rgba))
    }
}

/// Pick a `.exe` via classic open-file dialog — parity C# TunSettings Browse.
pub fn pick_exe() -> Option<String> {
    let mut buf = vec![0u16; 520];
    // "Executable\0*.exe\0All\0*.*\0\0"
    let filter: Vec<u16> = "Executable\0*.exe\0All\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]);
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}
