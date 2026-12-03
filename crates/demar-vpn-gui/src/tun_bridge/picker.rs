//! Running-exe picker for custom bypass apps.

use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::win32;
use crate::{AppWindow, TunExeRow};

pub(super) fn close_picker(ui: &AppWindow) {
    ui.set_tun_picker_open(false);
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
}

fn header_row(label: &str) -> TunExeRow {
    TunExeRow {
        label: label.into(),
        icon: Image::default(),
        has_icon: false,
        is_header: true,
    }
}

fn exe_row(exe: win32::RunningExe, with_icon: bool) -> TunExeRow {
    // Extract @2x (40) — Slint scales down to 20px with better filtering than GDI@20
    let (icon, has_icon) = if with_icon {
        match win32::exe_icon_rgba(&exe.path, 40) {
            Some((w, h, rgba)) => {
                let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
                (Image::from_rgba8(buf), true)
            }
            None => (Image::default(), false),
        }
    } else {
        (Image::default(), false)
    };
    TunExeRow {
        label: exe.name.into(),
        icon,
        has_icon,
        is_header: false,
    }
}

pub(super) fn open_picker(ui: &AppWindow) {
    let (windowed, rest) = win32::running_picker_exes();
    let mut running = Vec::with_capacity(windowed.len() + rest.len() + 2);
    if !windowed.is_empty() {
        running.push(header_row("Apps"));
        running.extend(windowed.into_iter().map(|e| exe_row(e, true)));
    }
    if !rest.is_empty() {
        running.push(header_row("Processes"));
        // Skip icons for the long process list — keep picker open snappy.
        running.extend(rest.into_iter().map(|e| exe_row(e, false)));
    }
    ui.set_tun_picker_running(ModelRc::new(VecModel::from(running)));
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
    ui.set_tun_picker_open(true);
}
