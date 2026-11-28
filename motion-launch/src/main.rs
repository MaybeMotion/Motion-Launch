// No console window, ever.
#![windows_subsystem = "windows"]

mod app;
mod brand;
mod brand_draw;
mod config;
mod hotkey;
mod icons;
mod ipc;
mod keyrec;
mod media;
mod providers;
mod ranking;
mod settings;
mod shell;
mod startup;
mod suite_sync;
mod tray;
mod ui;
mod window;
mod winprefs;

use eframe::egui;
use ui::style::{PANEL_WIDTH, SEARCH_HEIGHT, SHADOW_MARGIN};

fn main() -> eframe::Result {
    // `MotionLaunch.exe --settings` is the Settings window, a separate short-lived process.
    if std::env::args().any(|a| a == "--settings") {
        return settings::run();
    }
    // Helper started by Settings while it records a new shortcut.
    if std::env::args().any(|a| a == "--record-shortcut") {
        keyrec::run_helper();
        return Ok(());
    }

    // Only one launcher may run. A second launch just pops up the first one.
    if !window::claim_single_instance("MotionLaunch.SingleInstance", window::WINDOW_TITLE) {
        return Ok(());
    }

    let config = config::Config::load();
    // `--background` is how Windows starts us at sign-in: stay quietly in the tray.
    let start_hidden = std::env::args().any(|a| a == "--background") || !config.show_on_launch;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window::WINDOW_TITLE)
            .with_inner_size([PANEL_WIDTH + SHADOW_MARGIN * 2.0, SEARCH_HEIGHT + SHADOW_MARGIN * 2.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_visible(false)
            // eframe always shows the window after its first frame; starting
            // off-screen means that never flashes. `window::show` moves it into place.
            .with_position([-20000.0, -20000.0])
            .with_icon(brand::icon_data(64)),
        ..Default::default()
    };

    eframe::run_native(
        "MotionLaunch",
        options,
        Box::new(move |cc| Ok(Box::new(app::LaunchApp::new(cc, config, !start_hidden)))),
    )
}
