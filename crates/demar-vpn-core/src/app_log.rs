//! Ring journal — parity C# `AppLog` (512 lines, UTF-8, async flush).

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use chrono::Utc;

use crate::paths;
use crate::sync_util::lock_recover;

pub const MAX_LINES: usize = 512;
const TRIM_EVERY: usize = 64;
const NOTIFY_MS: u64 = 300;

struct State {
    lines: VecDeque<String>,
    pending: Vec<String>,
    path: Option<PathBuf>,
    appends_since_trim: usize,
    flush_scheduled: bool,
    notify_gen: u64,
    listeners: Vec<Arc<dyn Fn() + Send + Sync>>,
}

static GATE: OnceLock<Mutex<State>> = OnceLock::new();

fn state() -> &'static Mutex<State> {
    GATE.get_or_init(|| {
        Mutex::new(State {
            lines: VecDeque::with_capacity(MAX_LINES),
            pending: Vec::new(),
            path: None,
            appends_since_trim: 0,
            flush_scheduled: false,
            notify_gen: 0,
            listeners: Vec::new(),
        })
    })
}

fn stamp(msg: &str) -> String {
    format!("{} {msg}", Utc::now().format("%Y-%m-%d-%H-%M-%S"))
}

/// sing-box access noise — same predicates as C#.
pub fn is_vpn_traffic_access_noise(line: &str) -> bool {
    let s = line.trim();
    if !(s.contains(" accepted ") && s.contains(" from ") && s.contains("->") && s.contains(']')) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    lower.contains("tcp:") || lower.contains("udp:")
}

pub fn init() {
    let _ = fs::create_dir_all(paths::journal_dir());
    bind(paths::log_path());
    append("[app] Demar VPN Windows started");
}

pub fn subscribe(cb: Arc<dyn Fn() + Send + Sync>) {
    lock_recover(state()).listeners.push(cb);
}

pub fn snapshot() -> Vec<String> {
    lock_recover(state()).lines.iter().cloned().collect()
}

pub fn append(line: &str) {
    let t = line.trim();
    if t.is_empty() || is_vpn_traffic_access_noise(t) {
        return;
    }
    push_rows([stamp(t)].into_iter().collect(), true);
}

/// Success journal line — silent background refresh stays quiet.
pub fn append_ok(verbose: bool, line: &str) {
    if verbose {
        append(line);
    }
}

pub fn append_crash(line: &str) {
    let t = line.trim();
    if t.is_empty() {
        return;
    }
    push_rows([stamp(t)].into_iter().collect(), false);
}

pub fn clear() {
    flush_sync();
    let mut g = lock_recover(state());
    g.lines.clear();
    g.pending.clear();
    if let Some(p) = g.path.clone() {
        let _ = fs::write(p, "");
    }
    let listeners = g.listeners.clone();
    drop(g);
    for cb in listeners {
        cb();
    }
}

pub fn read_persisted_utf8() -> String {
    flush_sync();
    let path = lock_recover(state()).path.clone();
    path.and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default()
}

fn bind(path: PathBuf) {
    flush_sync();
    let loaded = read_file_lines(&path);
    let capped = capped(loaded);
    {
        let mut g = lock_recover(state());
        g.path = Some(path.clone());
        g.lines.clear();
        g.pending.clear();
        g.appends_since_trim = 0;
        for line in &capped {
            g.lines.push_back(line.clone());
        }
    }
    trim_disk(&path);
    notify_now();
}

fn push_rows(rows: Vec<String>, notify: bool) {
    {
        let mut g = lock_recover(state());
        for row in rows {
            g.lines.push_back(row.clone());
            g.pending.push(row);
        }
        while g.lines.len() > MAX_LINES {
            g.lines.pop_front();
        }
        if !g.flush_scheduled {
            g.flush_scheduled = true;
            drop(g);
            thread::spawn(flush_loop);
        }
    }
    if notify {
        schedule_notify();
    }
}

fn flush_loop() {
    loop {
        let (batch, trim, path) = {
            let mut g = lock_recover(state());
            if g.pending.is_empty() {
                g.flush_scheduled = false;
                if g.pending.is_empty() {
                    return;
                }
                g.flush_scheduled = true;
                continue;
            }
            let batch = std::mem::take(&mut g.pending);
            let trim = g.lines.len() >= MAX_LINES || {
                g.appends_since_trim += 1;
                if g.appends_since_trim >= TRIM_EVERY {
                    g.appends_since_trim = 0;
                    true
                } else {
                    false
                }
            };
            let path = g.path.clone().unwrap_or_else(paths::log_path);
            (batch, trim, path)
        };
        write_disk(&path, &batch, trim);
    }
}

fn write_disk(path: &Path, batch: &[String], trim: bool) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", batch.join("\n"));
    }
    if trim {
        trim_disk(path);
    }
}

fn trim_disk(path: &Path) {
    if !path.exists() {
        return;
    }
    let all = read_file_lines(path);
    if all.len() <= MAX_LINES {
        return;
    }
    let capped = capped(all);
    let body = format!("{}\n", capped.join("\n"));
    let _ = fs::write(path, body);
    let mut g = lock_recover(state());
    g.lines.clear();
    for line in capped {
        g.lines.push_back(line);
    }
}

fn read_file_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn capped(all: Vec<String>) -> Vec<String> {
    if all.len() > MAX_LINES {
        all[all.len() - MAX_LINES..].to_vec()
    } else {
        all
    }
}

fn schedule_notify() {
    let gen = {
        let mut g = lock_recover(state());
        g.notify_gen += 1;
        g.notify_gen
    };
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(NOTIFY_MS));
        let listeners = {
            let g = lock_recover(state());
            if g.notify_gen != gen {
                return;
            }
            g.listeners.clone()
        };
        for cb in listeners {
            cb();
        }
    });
}

fn notify_now() {
    let listeners = lock_recover(state()).listeners.clone();
    for cb in listeners {
        cb();
    }
}

fn flush_sync() {
    for _ in 0..100 {
        let (batch, trim, path) = {
            let mut g = lock_recover(state());
            if !g.pending.is_empty() {
                let batch = std::mem::take(&mut g.pending);
                let trim = g.lines.len() >= MAX_LINES || {
                    g.appends_since_trim += 1;
                    if g.appends_since_trim >= TRIM_EVERY {
                        g.appends_since_trim = 0;
                        true
                    } else {
                        false
                    }
                };
                let path = g.path.clone().unwrap_or_else(paths::log_path);
                (Some(batch), trim, path)
            } else if g.flush_scheduled {
                (None, false, PathBuf::new())
            } else {
                return;
            }
        };
        if let Some(batch) = batch {
            write_disk(&path, &batch, trim);
            continue;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
pub fn bind_for_test(path: impl Into<PathBuf>) {
    bind(path.into());
}

#[cfg(test)]
pub fn flush_for_test() {
    flush_sync();
}

#[cfg(test)]
pub fn reset_for_test() {
    flush_sync();
    let mut g = lock_recover(state());
    g.path = None;
    g.lines.clear();
    g.pending.clear();
    g.appends_since_trim = 0;
    g.flush_scheduled = false;
    // Invalidate in-flight debounce threads (do not reset to 0).
    g.notify_gen = g.notify_gen.wrapping_add(1_000_000);
    g.listeners.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex as StdMutex;

    static TEST_LOCK: StdMutex<()> = StdMutex::new(());

    fn lock_tests() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn temp_log() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("demar-applog-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(format!(
            "{}.log",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_file(&path);
        path
    }

    /// `yyyy-MM-dd-HH-mm-ss probe`
    fn stamp_ok(s: &str) -> bool {
        let b = s.as_bytes();
        b.len() == 25
            && b[4] == b'-'
            && b[7] == b'-'
            && b[10] == b'-'
            && b[13] == b'-'
            && b[16] == b'-'
            && b[19] == b' '
            && &s[20..] == "probe"
            && s[..19].bytes().filter(|c| c.is_ascii_digit()).count() == 14
    }

    #[test]
    fn append_keeps_only_last_max_lines() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        bind_for_test(&path);
        for i in 0..MAX_LINES + 40 {
            append(&format!("line-{i}"));
        }
        flush_for_test();
        let lines = snapshot();
        assert_eq!(lines.len(), MAX_LINES);
        assert!(lines
            .last()
            .unwrap()
            .contains(&format!("line-{}", MAX_LINES + 39)));
        assert!(!lines.iter().any(|l| l.contains("line-0")));
        reset_for_test();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn append_trims_persisted_file() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        bind_for_test(&path);
        for i in 0..MAX_LINES + 10 {
            append(&format!("disk-{i}"));
        }
        flush_for_test();
        let body = read_persisted_utf8();
        let persisted: Vec<_> = body.trim().lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(persisted.len(), MAX_LINES);
        assert!(persisted
            .last()
            .unwrap()
            .contains(&format!("disk-{}", MAX_LINES + 9)));
        reset_for_test();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn bind_trims_preexisting_oversized() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        let body: String = (1..=600)
            .map(|i| format!("seed-{i:04}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(&path, body).unwrap();
        bind_for_test(&path);
        let lines = snapshot();
        assert_eq!(lines.len(), MAX_LINES);
        assert_eq!(
            fs::read_to_string(&path).unwrap().lines().count(),
            MAX_LINES
        );
        assert!(lines.last().unwrap().contains("seed-0600"));
        assert!(!lines.iter().any(|l| l.contains("seed-0001")));
        reset_for_test();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn bind_loads_across_restart() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        bind_for_test(&path);
        append("before-restart");
        flush_for_test();
        reset_for_test();
        bind_for_test(&path);
        assert_eq!(snapshot().len(), 1);
        assert!(snapshot()[0].contains("before-restart"));
        reset_for_test();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn append_prepends_second_precision_stamp() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        bind_for_test(&path);
        append("probe");
        assert!(stamp_ok(&snapshot()[0]));
        reset_for_test();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn noise_filter() {
        let noise =
            "[tcp] 127.0.0.1:1234 accepted tcp:1.1.1.1:443 from 10.0.0.1:5555 -> 1.1.1.1:443";
        assert!(is_vpn_traffic_access_noise(noise));
        assert!(!is_vpn_traffic_access_noise("[app] connect started"));
    }

    #[test]
    fn subscribe_debounced() {
        let _lock = lock_tests();
        reset_for_test();
        let path = temp_log();
        bind_for_test(&path);
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        subscribe(Arc::new(move || {
            h.fetch_add(1, Ordering::SeqCst);
        }));
        thread::sleep(Duration::from_millis(50));
        hits.store(0, Ordering::SeqCst);
        append("a");
        append("b");
        thread::sleep(Duration::from_millis(450));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        reset_for_test();
        let _ = fs::remove_file(path);
    }
}
