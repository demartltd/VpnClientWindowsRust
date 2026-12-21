//! Chip wrap packing + group label merge — parity C# TunChipWrapPanel.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, TunChip, TunChipRow};

pub(super) static LAST_PACK_W: AtomicU32 = AtomicU32::new(0);
/// Chip wrap content width from Slint (`body.width − pad`); 0 → window estimate.
pub(super) static WRAP_CONTENT_W: AtomicU32 = AtomicU32::new(0);

pub(super) static EXPANDED_APPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
pub(super) static EXPANDED_SITES: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
pub(super) static EXPANDED_LABELS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn plain_chip(label: impl Into<SharedString>) -> TunChip {
    TunChip {
        label: label.into(),
        key: SharedString::default(),
        show_chevron: false,
        open: false,
    }
}

fn label_chip(key: String, label: String, open: bool, has_details: bool) -> TunChip {
    TunChip {
        label: label.into(),
        key: key.into(),
        show_chevron: has_details,
        open,
    }
}

/// Estimate chip width (px) for wrap packing — parity C# TunChipWrapPanel.
fn chip_width(label: &str, show_chevron: bool, can_remove: bool) -> f32 {
    let chars = label.chars().count().min(22) as f32;
    20.0 + chars * 7.2 + if show_chevron { 16.0 } else { 0.0 } + if can_remove { 26.0 } else { 0.0 }
}

pub(super) fn row_max_width(ui: &AppWindow) -> f32 {
    let from_layout = WRAP_CONTENT_W.load(Ordering::Relaxed);
    if from_layout >= 120 {
        return from_layout as f32;
    }
    let phys = ui.window().size();
    let scale = ui.window().scale_factor().max(0.5);
    let logical = phys.width as f32 / scale;
    // page pad 32 + card pad 32 + margin
    (logical - 80.0).clamp(180.0, 900.0)
}

pub(super) fn pack_rows(chips: Vec<TunChip>, can_remove: bool, max_w: f32) -> ModelRc<TunChipRow> {
    const GAP: f32 = 6.0;
    let mut rows: Vec<TunChipRow> = Vec::new();
    let mut cur: Vec<TunChip> = Vec::new();
    let mut used = 0.0f32;
    for c in chips {
        let w = chip_width(c.label.as_str(), c.show_chevron, can_remove);
        if !cur.is_empty() && used + GAP + w > max_w {
            rows.push(TunChipRow {
                chips: ModelRc::new(VecModel::from(std::mem::take(&mut cur))),
            });
            used = 0.0;
        }
        if !cur.is_empty() {
            used += GAP;
        }
        used += w;
        cur.push(c);
    }
    if !cur.is_empty() {
        rows.push(TunChipRow {
            chips: ModelRc::new(VecModel::from(cur)),
        });
    }
    ModelRc::new(VecModel::from(rows))
}

pub(super) fn pack_plain(
    labels: impl IntoIterator<Item = String>,
    max_w: f32,
) -> ModelRc<TunChipRow> {
    pack_rows(labels.into_iter().map(plain_chip).collect(), true, max_w)
}

fn display_name(name: &str, id: &str) -> String {
    let n = name.trim();
    if n.is_empty() || n.eq_ignore_ascii_case(id) {
        id.to_string()
    } else {
        n.to_string()
    }
}

pub(super) struct MergedLabel {
    pub key: String,
    pub label: String,
    pub open: bool,
    pub details: Vec<String>,
}

pub(super) fn merge_app_labels(
    group_id: &str,
    apps: &[demar_vpn_core::domain::vpn::tun::TunAppRef],
) -> Vec<MergedLabel> {
    let open = EXPANDED_LABELS.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for a in apps {
        let dn = display_name(&a.name, &a.id);
        map.entry(dn.to_lowercase())
            .or_default()
            .push((dn, a.id.clone()));
    }
    map.into_iter()
        .enumerate()
        .map(|(i, (_, mut items))| {
            items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            items.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
            let label = items[0].0.clone();
            let key = format!("a|{group_id}|{i}");
            let details: Vec<String> = items.into_iter().map(|(_, id)| id).collect();
            MergedLabel {
                open: open.contains(&key),
                key,
                label,
                details,
            }
        })
        .collect()
}

pub(super) fn merge_site_labels(
    group_id: &str,
    sites: &[demar_vpn_core::domain::vpn::tun::TunSiteRef],
) -> Vec<MergedLabel> {
    let open = EXPANDED_LABELS.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for s in sites {
        let dn = display_name(&s.name, &s.host);
        map.entry(dn.to_lowercase())
            .or_default()
            .push((dn, s.host.clone()));
    }
    map.into_iter()
        .enumerate()
        .map(|(i, (_, mut items))| {
            items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
            items.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
            let label = items[0].0.clone();
            let key = format!("s|{group_id}|{i}");
            let details: Vec<String> = items.into_iter().map(|(_, host)| host).collect();
            MergedLabel {
                open: open.contains(&key),
                key,
                label,
                details,
            }
        })
        .collect()
}

/// Flatten label (+ open details) into one wrap stream — parity C# TunChipWrapPanel.
/// Chevron always shown (C# always adds FontIcon), even when the only detail equals the label.
pub(super) fn flatten_wrap(labels: &[MergedLabel], max_w: f32) -> ModelRc<TunChipRow> {
    let mut chips = Vec::new();
    for lab in labels {
        chips.push(label_chip(
            lab.key.clone(),
            lab.label.clone(),
            lab.open,
            !lab.details.is_empty(),
        ));
        if lab.open {
            for d in &lab.details {
                chips.push(plain_chip(d.clone()));
            }
        }
    }
    pack_rows(chips, false, max_w)
}
