//! The global shortcut (Alt+Space by default). Can be changed while running.

use std::sync::atomic::{AtomicU32, Ordering};

use eframe::egui;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::window;

/// Id of the shortcut currently registered (0 = none). The event handler can
/// only be installed once, so it checks this instead of capturing an id.
static ACTIVE_ID: AtomicU32 = AtomicU32::new(0);

/// Turns "Alt+Space" / "Win+Shift+K" into a HotKey.
pub fn parse(text: &str) -> Option<HotKey> {
    let normalized = text
        .split('+')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "win" | "windows" | "meta" => "super".to_string(),
            "ctrl" => "control".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+");
    normalized.parse().ok()
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    current: Option<HotKey>,
}

impl Hotkeys {
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let manager = GlobalHotKeyManager::new().ok()?;
        let ctx = ctx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed && event.id == ACTIVE_ID.load(Ordering::SeqCst) {
                window::toggle(&ctx);
            }
        }));
        Some(Self { manager, current: None })
    }

    /// Switches to a new shortcut. On failure the previous one stays active.
    pub fn set(&mut self, text: &str) -> Result<(), String> {
        let hotkey = parse(text).ok_or_else(|| format!("\"{text}\" isn't a shortcut MotionLaunch understands."))?;
        if self.current.is_some_and(|c| c.id() == hotkey.id()) {
            return Ok(());
        }
        if let Some(old) = self.current.take() {
            let _ = self.manager.unregister(old);
        }
        match self.manager.register(hotkey) {
            Ok(()) => {
                ACTIVE_ID.store(hotkey.id(), Ordering::SeqCst);
                self.current = Some(hotkey);
                Ok(())
            }
            Err(_) => {
                // Put the old one back so the launcher stays reachable.
                ACTIVE_ID.store(0, Ordering::SeqCst);
                Err(format!("{text} is already used by Windows or another app."))
            }
        }
    }

    /// Registers `text`, warning with a message box if it can't be used.
    pub fn set_or_warn(&mut self, text: &str) {
        if let Err(e) = self.set(text) {
            window::warn(
                "MotionLaunch",
                &format!(
                    "{e}\n\nYou can still open MotionLaunch from the tray icon, and pick another \
                     shortcut in Settings."
                ),
            );
        }
    }
}

/// Used by the Settings window: is this shortcut free to use?
/// (`current` is the shortcut the launcher already holds, which is "free" for us.)
pub fn check_available(text: &str, current: &str) -> Result<(), String> {
    let hotkey = parse(text).ok_or_else(|| format!("\"{text}\" can't be used as a shortcut."))?;
    if parse(current).is_some_and(|c| c.id() == hotkey.id()) {
        return Ok(());
    }
    let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
    match manager.register(hotkey) {
        Ok(()) => {
            let _ = manager.unregister(hotkey);
            Ok(())
        }
        Err(_) => Err(format!("{text} is already used by Windows or another app. Try another.")),
    }
}
