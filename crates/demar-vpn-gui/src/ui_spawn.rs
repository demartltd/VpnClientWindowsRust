//! Background work → UI thread helpers (Slint `Weak::upgrade_in_event_loop`).

use slint::Weak;

use crate::AppWindow;

/// Run `work` off the UI thread, then apply `on_ui` on the event loop if the window lives.
pub fn spawn_bg<T, W, U>(ui_weak: Weak<AppWindow>, work: W, on_ui: U)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    U: FnOnce(&AppWindow, T) + Send + 'static,
{
    std::thread::spawn(move || {
        let result = work();
        let _ = ui_weak.upgrade_in_event_loop(move |ui| on_ui(&ui, result));
    });
}
