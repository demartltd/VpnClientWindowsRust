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
