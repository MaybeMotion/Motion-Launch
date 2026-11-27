//! System commands: lock, sleep, restart, shut down, sign out, empty the
//! Recycle Bin, and shortcuts to common Windows Settings pages.
//!
//! Restart, shut down, sign out and emptying the bin ask "are you sure?"
//! first (the launcher shows a red confirm row; press Enter again).

use std::os::windows::process::CommandExt;
use std::sync::{Arc, Mutex};

use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{ExitWindowsEx, LockWorkStation, EWX_LOGOFF, SHTDN_REASON_NONE};
use windows::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO,
};

use super::{AfterActivate, Glyph, IconSource, Provider, ResultItem, SearchContext};
use crate::shell;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Lock,
    Sleep,
    Restart,
    ShutDown,
    SignOut,
    EmptyBin,
    /// Opens an `ms-settings:` page.
    Settings(&'static str),
}

struct Command {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static [&'static str],
    glyph: Glyph,
    action: Action,
    /// Question asked before doing it (None = just do it).
    confirm: Option<&'static str>,
}

const COMMANDS: &[Command] = &[
    Command { id: "lock", title: "Lock", subtitle: "Lock your PC", keywords: &["lock", "lock screen", "lock pc"], glyph: Glyph::Lock, action: Action::Lock, confirm: None },
    Command { id: "sleep", title: "Sleep", subtitle: "Put your PC to sleep", keywords: &["sleep", "suspend", "standby"], glyph: Glyph::Moon, action: Action::Sleep, confirm: None },
    Command { id: "restart", title: "Restart", subtitle: "Restart your PC", keywords: &["restart", "reboot"], glyph: Glyph::Restart, action: Action::Restart, confirm: Some("Restart your PC now?") },
    Command { id: "shutdown", title: "Shut down", subtitle: "Turn off your PC", keywords: &["shut down", "shutdown", "power off", "turn off"], glyph: Glyph::Power, action: Action::ShutDown, confirm: Some("Shut down your PC now?") },
    Command { id: "signout", title: "Sign out", subtitle: "Sign out of Windows", keywords: &["sign out", "log off", "log out", "logout"], glyph: Glyph::SignOut, action: Action::SignOut, confirm: Some("Sign out of Windows now?") },
    Command { id: "emptybin", title: "Empty Recycle Bin", subtitle: "Permanently delete everything in the Recycle Bin", keywords: &["empty recycle bin", "recycle bin", "empty trash", "trash", "bin"], glyph: Glyph::Trash, action: Action::EmptyBin, confirm: Some("Permanently delete everything in the Recycle Bin?") },
    Command { id: "set-display", title: "Display settings", subtitle: "Resolution, scale, night light", keywords: &["display", "screen", "resolution", "monitor", "night light"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:display"), confirm: None },
    Command { id: "set-sound", title: "Sound settings", subtitle: "Output and input devices, volume", keywords: &["sound", "audio", "volume", "speakers", "microphone"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:sound"), confirm: None },
    Command { id: "set-bluetooth", title: "Bluetooth & devices", subtitle: "Pair headphones, mice and more", keywords: &["bluetooth", "devices", "pair"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:bluetooth"), confirm: None },
    Command { id: "set-wifi", title: "Wi-Fi settings", subtitle: "Networks and connections", keywords: &["wifi", "wi-fi", "network", "internet"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:network-wifi"), confirm: None },
    Command { id: "set-update", title: "Windows Update", subtitle: "Check for updates", keywords: &["windows update", "update", "updates"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:windowsupdate"), confirm: None },
    Command { id: "set-apps", title: "Installed apps", subtitle: "Uninstall or change apps", keywords: &["installed apps", "uninstall", "apps and features", "programs"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:appsfeatures"), confirm: None },
    Command { id: "set-default", title: "Default apps", subtitle: "Choose which apps open what", keywords: &["default apps", "defaults", "open with"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:defaultapps"), confirm: None },
    Command { id: "set-power", title: "Power settings", subtitle: "Sleep timers and power mode", keywords: &["power", "battery", "power mode", "energy"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:powersleep"), confirm: None },
    Command { id: "set-personal", title: "Personalisation settings", subtitle: "Background, colours, transparency", keywords: &["personalization", "personalisation", "wallpaper", "background", "colors", "colours", "transparency"], glyph: Glyph::Gear, action: Action::Settings("ms-settings:personalization"), confirm: None },
];

#[derive(Clone, Copy, Default)]
struct BinInfo {
    items: i64,
    bytes: i64,
}

pub struct SystemProvider {
    /// Recycle Bin contents, read in the background when the bar opens
    /// (asking Windows can take a moment, too slow for every keystroke).
    bin: Arc<Mutex<Option<BinInfo>>>,
}

impl SystemProvider {
    pub fn new() -> Self {
        Self {
            bin: Arc::new(Mutex::new(None)),
        }
    }
}

impl Provider for SystemProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        for cmd in COMMANDS {
            let title_score = cx.fuzzy.score(cx.pattern, cmd.title).map(|s| s as f32);
            let keyword_score = cmd
                .keywords
                .iter()
                .filter_map(|k| cx.fuzzy.score(cx.pattern, k))
                .max()
                .map(|s| s as f32 * 0.95);
            let Some(score) = [title_score, keyword_score].into_iter().flatten().reduce(f32::max) else {
                continue;
            };

            let mut subtitle = cmd.subtitle.to_string();
            let mut confirm = cmd.confirm.map(str::to_string);
            if cmd.action == Action::EmptyBin {
                match *self.bin.lock().unwrap() {
                    Some(BinInfo { items: 0, .. }) => {
                        subtitle = "The Recycle Bin is already empty".into();
                        confirm = None;
                    }
                    Some(info) => {
                        let summary = bin_summary(info);
                        subtitle = format!("{summary} · deleted permanently");
                        confirm = Some(format!("Permanently delete {summary}?"));
                    }
                    None => {}
                }
            }

            out.push(ResultItem {
                id: format!("sys:{}", cmd.id),
                title: cmd.title.into(),
                subtitle,
                kind: if matches!(cmd.action, Action::Settings(_)) { "Settings" } else { "System" },
                action_label: if matches!(cmd.action, Action::Settings(_)) { "Open" } else { "Run" },
                icon: IconSource::Glyph(cmd.glyph),
                score,
                data: cmd.id.into(),
                fallback: false,
                confirm,
                provider: 0,
            });
        }
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        let Some(cmd) = COMMANDS.iter().find(|c| c.id == item.data) else {
            return AfterActivate::Hide;
        };
        // For testing: set MOTIONLAUNCH_DRY_RUN=1 and nothing actually happens.
        if std::env::var_os("MOTIONLAUNCH_DRY_RUN").is_some() && !matches!(cmd.action, Action::Settings(_)) {
            return AfterActivate::Confirm(format!("Dry run: would {}", cmd.title.to_lowercase()));
        }
        match cmd.action {
            Action::Lock => {
                // Let the bar disappear first so it isn't on screen when you come back.
                after_hide(|| unsafe {
                    let _ = LockWorkStation();
                });
            }
            Action::Sleep => after_hide(|| unsafe {
                let _ = SetSuspendState(false, false, false);
            }),
            Action::Restart => run_hidden("shutdown.exe", &["/r", "/t", "0"]),
            Action::ShutDown => run_hidden("shutdown.exe", &["/s", "/t", "0"]),
            Action::SignOut => after_hide(|| unsafe {
                let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_NONE);
            }),
            Action::EmptyBin => {
                if matches!(*self.bin.lock().unwrap(), Some(BinInfo { items: 0, .. })) {
                    return AfterActivate::Confirm("Already empty".into());
                }
                let bin = self.bin.clone();
                std::thread::spawn(move || unsafe {
                    let _ = SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND);
                    *bin.lock().unwrap() = Some(BinInfo::default());
                });
                return AfterActivate::Confirm("Emptying the Recycle Bin".into());
            }
            Action::Settings(uri) => shell::open(uri.to_string()),
        }
        AfterActivate::Hide
    }

    fn on_show(&mut self) {
        let bin = self.bin.clone();
        std::thread::spawn(move || {
            *bin.lock().unwrap() = query_bin();
        });
    }
}

/// Runs `f` shortly after the bar has closed.
fn after_hide(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(350));
        f();
    });
}

/// Runs a Windows tool with no console window.
fn run_hidden(program: &str, args: &[&str]) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system32 = std::env::var("WINDIR").map(|w| format!("{w}\\System32\\{program}")).unwrap_or(program.into());
    let _ = std::process::Command::new(system32)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

fn query_bin() -> Option<BinInfo> {
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(None, &mut info).ok()? };
    Some(BinInfo {
        items: info.i64NumItems,
        bytes: info.i64Size,
    })
}

/// "12 items (340 MB)"
fn bin_summary(info: BinInfo) -> String {
    let items = if info.items == 1 { "1 item".to_string() } else { format!("{} items", info.items) };
    format!("{items} ({})", human_size(info.bytes))
}

fn human_size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = b;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} bytes", b as i64)
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[unit])
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(human_size(500), "500 bytes");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(340 * 1024 * 1024), "340 MB");
        assert_eq!(bin_summary(BinInfo { items: 1, bytes: 2048 }), "1 item (2.0 KB)");
    }

    #[test]
    fn dangerous_commands_confirm() {
        for id in ["restart", "shutdown", "signout", "emptybin"] {
            let cmd = COMMANDS.iter().find(|c| c.id == id).unwrap();
            assert!(cmd.confirm.is_some(), "{id} must ask first");
        }
        for id in ["lock", "sleep"] {
            assert!(COMMANDS.iter().find(|c| c.id == id).unwrap().confirm.is_none());
        }
    }
}
