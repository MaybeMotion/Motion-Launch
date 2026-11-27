//! Records a keyboard shortcut for the Settings window.
//!
//! Windows grabs some combinations before an app ever sees them (Alt+Space
//! opens the window menu, Win+ combos go to the shell, and MotionLaunch's own
//! shortcut goes to the launcher). So while "Listening…" is showing, a
//! low-level keyboard hook sees every key first and swallows the presses.
//!
//! The hook runs in a tiny helper process (`MotionLaunch.exe --record-shortcut`):
//! a hook inside the Settings window's own process is never called by Windows
//! while that window has focus, but one in another process is. The helper
//! prints what it recorded and exits; Settings kills it on cancel, so the
//! keyboard can never be left captured.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::egui;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, MSG, PM_REMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Recorded {
    /// A key with modifiers, e.g. ctrl+shift + "K".
    Combo {
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
        key: String,
    },
    /// Esc on its own.
    Cancelled,
    /// A key MotionLaunch can't use (media keys etc.).
    Unsupported,
}

impl Recorded {
    fn to_line(&self) -> String {
        match self {
            Recorded::Combo { ctrl, alt, shift, win, key } => {
                format!("combo {} {} {} {} {key}", *ctrl as u8, *alt as u8, *shift as u8, *win as u8)
            }
            Recorded::Cancelled => "cancel".into(),
            Recorded::Unsupported => "unsupported".into(),
        }
    }

    fn from_line(line: &str) -> Option<Self> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["combo", c, a, s, w, key] => Some(Recorded::Combo {
                ctrl: *c == "1",
                alt: *a == "1",
                shift: *s == "1",
                win: *w == "1",
                key: key.to_string(),
            }),
            ["cancel"] => Some(Recorded::Cancelled),
            ["unsupported"] => Some(Recorded::Unsupported),
            _ => None,
        }
    }
}

// ================================================================ Settings side

struct Client {
    child: Child,
}

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
static RESULT: Mutex<Option<Recorded>> = Mutex::new(None);

/// Starts listening (launches the helper).
pub fn start(ctx: &egui::Context) {
    stop();
    let Ok(exe) = std::env::current_exe() else { return };
    let Ok(mut child) = Command::new(exe)
        .arg("--record-shortcut")
        .stdout(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
    else {
        return;
    };
    let stdout = child.stdout.take();
    *RESULT.lock().unwrap() = None;
    *CLIENT.lock().unwrap() = Some(Client { child });

    let ctx = ctx.clone();
    if let Some(stdout) = stdout {
        std::thread::spawn(move || {
            let mut line = String::new();
            if BufReader::new(stdout).read_line(&mut line).is_ok() {
                if let Some(rec) = Recorded::from_line(line.trim()) {
                    *RESULT.lock().unwrap() = Some(rec);
                    ctx.request_repaint();
                }
            }
        });
    }
}

/// Keep listening after a combination was rejected (e.g. already in use).
pub fn start_again(ctx: &egui::Context) {
    start(ctx);
}

/// Stops listening and makes sure the helper is gone.
pub fn stop() {
    if let Some(mut client) = CLIENT.lock().unwrap().take() {
        let _ = client.child.kill();
        let _ = client.child.wait();
    }
}

/// The recorded combination, once there is one.
pub fn take() -> Option<Recorded> {
    RESULT.lock().unwrap().take()
}

// ================================================================ helper side

#[derive(Default)]
struct Mods {
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
}

struct HookState {
    mods: Mods,
    result: Option<Recorded>,
}

static HOOK_STATE: Mutex<HookState> = Mutex::new(HookState {
    mods: Mods {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
    },
    result: None,
});
static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);

/// `MotionLaunch.exe --record-shortcut`: hook the keyboard until one
/// combination is pressed (or 60 s pass), print it, exit.
pub fn run_helper() {
    unsafe {
        MAIN_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let module = GetModuleHandleW(None).ok();
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0) else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut msg = MSG::default();
        let result = 'outer: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'outer None;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if let Some(r) = HOOK_STATE.lock().unwrap().result.take() {
                break Some(r);
            }
            if Instant::now() > deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let _ = UnhookWindowsHookEx(hook);
        if let Some(r) = result {
            let mut out = std::io::stdout();
            let _ = writeln!(out, "{}", r.to_line());
            let _ = out.flush();
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let vk = info.vkCode;
        if let Ok(mut state) = HOOK_STATE.try_lock() {
            match vk {
                0x10 | 0xA0 | 0xA1 => state.mods.shift = down,
                0x11 | 0xA2 | 0xA3 => state.mods.ctrl = down,
                0x12 | 0xA4 | 0xA5 => state.mods.alt = down,
                0x5B | 0x5C => state.mods.win = down,
                _ if down && state.result.is_none() => {
                    let m = &state.mods;
                    let rec = if vk == 0x1B && !(m.ctrl || m.alt || m.shift || m.win) {
                        Recorded::Cancelled
                    } else {
                        match key_name(vk) {
                            Some(key) => Recorded::Combo {
                                ctrl: m.ctrl,
                                alt: m.alt,
                                shift: m.shift,
                                win: m.win,
                                key,
                            },
                            None => Recorded::Unsupported,
                        }
                    };
                    state.result = Some(rec);
                    let _ = PostThreadMessageW(MAIN_THREAD.load(Ordering::SeqCst), 0x0400, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
        }
        // Swallow key presses so they don't open menus or trigger other
        // shortcuts. Key releases pass through so nothing gets "stuck".
        if down {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Windows virtual-key code -> the name used in MotionLaunch's config.
fn key_name(vk: u32) -> Option<String> {
    let name = match vk {
        0x41..=0x5A | 0x30..=0x39 => return Some(char::from_u32(vk)?.to_string()),
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        0x60..=0x69 => return Some(format!("Num{}", vk - 0x60)),
        0x20 => "Space",
        0x0D => "Enter",
        0x09 => "Tab",
        0x08 => "Backspace",
        0x2E => "Delete",
        0x2D => "Insert",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x91 => "ScrollLock",
        0x13 => "Pause",
        0x6A => "NumMultiply",
        0x6B => "NumAdd",
        0x6D => "NumSubtract",
        0x6E => "NumDecimal",
        0x6F => "NumDivide",
        0xBA => "Semicolon",
        0xBB => "Equal",
        0xBC => "Comma",
        0xBD => "Minus",
        0xBE => "Period",
        0xBF => "Slash",
        0xC0 => "Backquote",
        0xDB => "BracketLeft",
        0xDC => "Backslash",
        0xDD => "BracketRight",
        0xDE => "Quote",
        _ => return None,
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let r = Recorded::Combo {
            ctrl: true,
            alt: false,
            shift: true,
            win: false,
            key: "K".into(),
        };
        assert_eq!(Recorded::from_line(&r.to_line()), Some(r));
        assert_eq!(Recorded::from_line("cancel"), Some(Recorded::Cancelled));
        assert_eq!(key_name(0x20).as_deref(), Some("Space"));
        assert_eq!(key_name(0x71).as_deref(), Some("F2"));
    }
}
