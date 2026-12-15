//! Discord Rich Presence — background IPC worker.

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use discord_rich_presence::{
    activity::{Activity, Button},
    DiscordIpc, DiscordIpcClient,
};
use slint::ComponentHandle;

use crate::AppWindow;

static TX: OnceLock<Sender<()>> = OnceLock::new();
static DETAIL_IDX: AtomicUsize = AtomicUsize::new(0);
/// 0/1 = last want; 255 = unset (first [`apply_ui`]).
static LAST_WANT: AtomicU8 = AtomicU8::new(255);

const SITE: &str = "https://demarfast.space/";
const RETRY: Duration = Duration::from_secs(20);
const DETAIL_KEYS: [&str; 8] = [
    "Discord_rpc_text_1",
    "Discord_rpc_text_2",
    "Discord_rpc_text_3",
    "Discord_rpc_text_4",
    "Discord_rpc_text_5",
    "Discord_rpc_text_6",
    "Discord_rpc_text_7",
    "Discord_rpc_text_8",
];

fn roll_detail() {
    let mut b = [0u8; 1];
    let _ = getrandom::fill(&mut b);
    DETAIL_IDX.store((b[0] as usize) % DETAIL_KEYS.len(), Ordering::SeqCst);
}

fn detail_key() -> &'static str {
    DETAIL_KEYS[DETAIL_IDX.load(Ordering::SeqCst) % DETAIL_KEYS.len()]
}

pub fn start() {
    roll_detail();
    let (tx, rx) = mpsc::channel();
    let _ = TX.set(tx);
    thread::spawn(move || worker(rx));
    refresh();
}

pub fn refresh() {
    if let Some(tx) = TX.get() {
        let _ = tx.send(());
    }
}

pub fn apply_ui(ui: &AppWindow) {
    let free = demar_vpn_core::tun_settings::is_free();
    let on = demar_vpn_core::discord_rpc::effectively_enabled();
    ui.set_discord_rpc_locked(free);
    ui.set_discord_rpc_enabled(on);
    let bit = u8::from(on);
    let prev = LAST_WANT.swap(bit, Ordering::SeqCst);
    if prev == 255 || prev != bit {
        refresh();
    }
}

pub fn wire(ui: &AppWindow) {
    let ui_weak = ui.as_weak();
    ui.on_discord_rpc_toggled(move |v| {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if demar_vpn_core::tun_settings::is_free() {
            ui.set_discord_rpc_enabled(true);
            return;
        }
        demar_vpn_core::discord_rpc::set(v);
        LAST_WANT.store(u8::from(v), Ordering::SeqCst);
        if v {
            roll_detail();
        }
        refresh();
    });
}

fn worker(rx: mpsc::Receiver<()>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut want = false;
    let mut connect_logged = false;
    loop {
        if want {
            match rx.recv_timeout(RETRY) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else if rx.recv().is_err() {
            break;
        }
        want = demar_vpn_core::discord_rpc::effectively_enabled();
        let Some(id) = demar_vpn_core::http::env()
            .discord_rpc_client_id
            .clone()
        else {
            clear(&mut client);
            want = false;
            continue;
        };
        if !want {
            clear(&mut client);
            connect_logged = false;
            continue;
        }
        if ensure_connected(&mut client, &id, &mut connect_logged) {
            set_presence(&mut client);
        }
    }
}

fn ensure_connected(
    client: &mut Option<DiscordIpcClient>,
    id: &str,
    connect_logged: &mut bool,
) -> bool {
    if client.is_some() {
        return true;
    }
    let mut c = DiscordIpcClient::new(id);
    match c.connect() {
        Ok(()) => {
            *client = Some(c);
            *connect_logged = false;
            true
        }
        Err(e) => {
            if !*connect_logged {
                demar_vpn_core::app_log::append(&format!("discord-rpc connect: {e}"));
                *connect_logged = true;
            }
            false
        }
    }
}

fn set_presence(client: &mut Option<DiscordIpcClient>) {
    let Some(c) = client.as_mut() else {
        return;
    };
    let details = demar_vpn_core::i18n::t(detail_key());
    let activity = Activity::new().details(details).buttons(vec![
        Button::new("Download Demar VPN", SITE),
        Button::new("Use Promo #DEMAR10", SITE),
    ]);
    if let Err(e) = c.set_activity(activity) {
        demar_vpn_core::app_log::append(&format!("discord-rpc set: {e}"));
        clear(client);
    }
}

fn clear(client: &mut Option<DiscordIpcClient>) {
    if let Some(mut c) = client.take() {
        let _ = c.clear_activity();
        let _ = c.close();
    }
}
