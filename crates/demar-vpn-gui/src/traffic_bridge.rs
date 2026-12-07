//! Traffic sheet + donut chart binding.

use std::cell::RefCell;
use std::rc::Rc;

use demar_vpn_core::{auth_session, i18n, vpn_account};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::snackbar::Snackbar;
use crate::{AppWindow, TrafficSlice};

/// Filled annular sector — avoids stroked-arc join artifacts in Slint Path.
fn donut_sector(start_deg: f64, sweep_deg: f64) -> String {
    const SIZE: f64 = 192.0;
    const STROKE: f64 = 34.0;
    const CX: f64 = SIZE / 2.0;
    const CY: f64 = SIZE / 2.0;
    let r_out = SIZE / 2.0 - 1.0;
    let r_in = r_out - STROKE;
    let sweep = (sweep_deg + 0.35).clamp(0.5, 359.99);
    let polar = |r: f64, deg: f64| {
        let rad = deg.to_radians();
        (CX + r * rad.cos(), CY + r * rad.sin())
    };
    let (ox0, oy0) = polar(r_out, start_deg);
    let (ox1, oy1) = polar(r_out, start_deg + sweep);
    let (ix1, iy1) = polar(r_in, start_deg + sweep);
    let (ix0, iy0) = polar(r_in, start_deg);
    let large = if sweep > 180.0 { 1 } else { 0 };
    format!(
        "M {ox0:.3},{oy0:.3} A {r_out},{r_out} 0 {large} 1 {ox1:.3},{oy1:.3} \
         L {ix1:.3},{iy1:.3} A {r_in},{r_in} 0 {large} 0 {ix0:.3},{iy0:.3} Z"
    )
}

fn bind_traffic_sheet(ui: &AppWindow) {
    let loading = vpn_account::loading();
    let Some(traffic) = vpn_account::traffic() else {
        ui.set_traffic_has_data(false);
        ui.set_traffic_loading(loading);
        ui.set_traffic_status(
            if loading {
                i18n::t("Loading…")
            } else {
                i18n::t("Traffic unavailable")
            }
            .into(),
        );
        ui.set_traffic_slices(ModelRc::new(VecModel::<TrafficSlice>::default()));
        return;
    };

    let remaining = (traffic.limit_bytes - traffic.total).max(0);
    let title = i18n::t("Traffic remaining: {0}")
        .replace("{0}", &vpn_account::format_bytes(remaining));
    let other = i18n::t("Other");
    let slices_src = vpn_account::pie_slices(&traffic.servers, &other);
    let sum: i64 = slices_src.iter().map(|(_, b)| *b).sum::<i64>().max(1);
    let mut start = -90.0_f64;
    let mut items = Vec::new();
    for (i, (name, bytes)) in slices_src.into_iter().enumerate() {
        let sweep = bytes as f64 / sum as f64 * 360.0;
        let arc = if bytes > 0 && sweep > 0.01 {
            donut_sector(start, sweep)
        } else {
            String::new()
        };
        items.push(TrafficSlice {
            name: name.into(),
            bytes: vpn_account::format_bytes(bytes).into(),
            share: bytes as f32 / sum as f32,
            color: (i % 6) as i32,
            arc: arc.into(),
        });
        start += sweep;
    }

    ui.set_traffic_has_data(true);
    ui.set_traffic_loading(false);
    ui.set_traffic_title(title.into());
    ui.set_traffic_account(
        auth_session::current()
            .map(|s| s.username)
            .unwrap_or_default()
            .into(),
    );
    ui.set_traffic_total(vpn_account::format_bytes(traffic.total).into());
    ui.set_traffic_status(SharedString::default());
    ui.set_traffic_slices(ModelRc::new(VecModel::from(items)));
}

pub fn open_traffic_sheet(ui: &AppWindow) {
    bind_traffic_sheet(ui);
    ui.set_traffic_open(true);
}

pub fn wire(ui: &AppWindow, _snacks: Rc<RefCell<Snackbar>>) {
    {
        let ui_weak = ui.as_weak();
        ui.on_account_traffic(move || {
            if let Some(ui) = ui_weak.upgrade() {
                open_traffic_sheet(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_traffic_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_traffic_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_traffic_increase(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_traffic_open(false);
                crate::pay_bridge::open_checkout(
                    &ui,
                    demar_vpn_core::pay::CheckoutIntent::UpgradeTraffic,
                );
            }
        });
    }
}
