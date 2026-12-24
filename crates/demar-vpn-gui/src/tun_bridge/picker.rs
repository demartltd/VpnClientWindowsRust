//! Running-exe picker for custom bypass apps.

use slint::{
    ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use crate::ui_spawn;
use crate::win32;
use crate::{AppWindow, TunExeRow};

struct PickItem {
    header: bool,
    label: String,
    icon: Option<(u32, u32, Vec<u8>)>,
}

pub(super) fn close_picker(ui: &AppWindow) {
    ui.set_tun_picker_open(false);
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
}

fn header_item(label: &str) -> PickItem {
    PickItem {
        header: true,
        label: label.into(),
        icon: None,
    }
}

fn exe_item(exe: win32::RunningExe, with_icon: bool) -> PickItem {
    let icon = with_icon
        .then(|| win32::exe_icon_rgba(&exe.path, 40))
        .flatten();
    PickItem {
        header: false,
        label: exe.name,
        icon,
    }
}

fn to_row(item: PickItem) -> TunExeRow {
    let (icon, has_icon) = match item.icon {
        Some((w, h, rgba)) => {
            let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
            (Image::from_rgba8(buf), true)
        }
        None => (Image::default(), false),
    };
    TunExeRow {
        label: item.label.into(),
        icon,
        has_icon,
        is_header: item.header,
    }
}

fn load_rows() -> Vec<PickItem> {
    let (windowed, rest) = win32::running_picker_exes();
    let mut running = Vec::with_capacity(windowed.len() + rest.len() + 2);
    if !windowed.is_empty() {
        running.push(header_item("Apps"));
        running.extend(windowed.into_iter().map(|e| exe_item(e, true)));
    }
    if !rest.is_empty() {
        running.push(header_item("Processes"));
        // Skip icons for the long process list — keep picker open snappy.
        running.extend(rest.into_iter().map(|e| exe_item(e, false)));
    }
    running
}

pub(super) fn open_picker(ui: &AppWindow) {
    ui.set_tun_picker_running(ModelRc::new(VecModel::from(Vec::<TunExeRow>::new())));
    ui.set_tun_picker_mode(0);
    ui.set_tun_picker_type_text(SharedString::default());
    ui.set_tun_picker_open(true);
    ui_spawn::spawn_bg(ui.as_weak(), load_rows, |ui, rows| {
        if !ui.get_tun_picker_open() {
            return;
        }
        let model: Vec<TunExeRow> = rows.into_iter().map(to_row).collect();
        ui.set_tun_picker_running(ModelRc::new(VecModel::from(model)));
    });
}
