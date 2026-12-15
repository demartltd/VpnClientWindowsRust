//! Discord Rich Presence prefs — default ON; free users cannot disable (effective always on).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::paths;
use crate::run_at_startup;
use crate::tun_settings;

static ENABLED: AtomicBool = AtomicBool::new(true);

fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Free plan always shows presence; premium follows prefs.
pub fn effectively_enabled() -> bool {
    tun_settings::is_free() || enabled()
}

/// Load prefs; missing file keeps default ON.
pub fn init() {
    if let Ok(raw) = paths::read_text(&paths::discord_rpc_path()) {
        ENABLED.store(
            run_at_startup::pref_means_enabled(Some(raw.as_str())),
            Ordering::SeqCst,
        );
    }
}

pub fn set(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    let _ = paths::write_text(
        &paths::discord_rpc_path(),
        if enabled { "1" } else { "0" },
    );
}
