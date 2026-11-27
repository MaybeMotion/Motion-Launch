//! The Settings window runs as its own short-lived process (so it costs no
//! memory when closed). After saving, it pulses a named Windows event; the
//! launcher waits on that event on a sleeping thread and reloads its config.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};

static CONFIG_CHANGED: AtomicBool = AtomicBool::new(false);

/// Launcher side: start listening. Uses no CPU while waiting.
pub fn listen(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("config-listener".into())
        .spawn(move || unsafe {
            let Ok(event) = CreateEventW(None, false, false, w!("Local\\MotionLaunch.ConfigChanged")) else {
                return;
            };
            loop {
                if WaitForSingleObject(event, INFINITE) != WAIT_OBJECT_0 {
                    break;
                }
                CONFIG_CHANGED.store(true, Ordering::SeqCst);
                ctx.request_repaint();
            }
        })
        .ok();
}

/// Launcher side: true (once) after Settings saved something.
pub fn take_config_changed() -> bool {
    CONFIG_CHANGED.swap(false, Ordering::SeqCst)
}

/// Settings side: tell a running launcher to reload. Harmless if it isn't running.
pub fn notify_config_changed() {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\MotionLaunch.ConfigChanged")) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// Opens the Settings window (a second copy of this exe with `--settings`).
pub fn open_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}
