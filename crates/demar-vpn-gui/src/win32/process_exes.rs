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
