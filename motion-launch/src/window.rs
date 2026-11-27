//! Direct Win32 control of the launcher window: show/hide, positioning,
//! rounded corners, blur, and the single-instance check.
//!
//! Showing is done straight from the hotkey/tray callbacks (no waiting for a
//! frame), which is what keeps the bar appearing in well under 50 ms.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::time::Instant;

use std::num::NonZeroIsize;

use eframe::egui;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
    DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentProcess, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, MessageBoxW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GWL_STYLE, HWND_TOPMOST, MB_ICONWARNING, MB_OK, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
};

pub const WINDOW_TITLE: &str = "MotionLaunch";

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);
static HIDE_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn set_hwnd(hwnd: isize) {
    HWND_RAW.store(hwnd, Ordering::SeqCst);
}

fn hwnd() -> Option<HWND> {
    match HWND_RAW.load(Ordering::SeqCst) {
        0 => None,
        v => Some(HWND(v as *mut _)),
    }
}

pub fn is_visible() -> bool {
    hwnd().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
}

fn is_foreground() -> bool {
    hwnd().is_some_and(|h| unsafe { GetForegroundWindow() == h })
}

/// Called from the hotkey: show if hidden, hide if showing.
pub fn toggle(ctx: &egui::Context) {
    if is_visible() && is_foreground() {
        request_hide(ctx);
    } else {
        show(ctx);
    }
}

/// Shows the bar centred near the top of the monitor the mouse is on, and focuses it.
pub fn show(ctx: &egui::Context) {
    let Some(h) = hwnd() else { return };
    mark_show_started();
    let t = Instant::now();
    unsafe {
        strip_caption_styles(h);
        position_on_cursor_monitor(h);
        let a = t.elapsed();
        let _ = ShowWindow(h, SW_SHOW);
        let b = t.elapsed();
        force_foreground(h);
        debug_log(&format!(
            "show(): styles+position {:.1} ms, ShowWindow {:.1} ms, focus {:.1} ms",
            a.as_secs_f64() * 1000.0,
            (b - a).as_secs_f64() * 1000.0,
            (t.elapsed() - b).as_secs_f64() * 1000.0
        ));
    }
    OPEN_REQUESTED.store(true, Ordering::SeqCst);
    ctx.request_repaint();
}

/// Asks the UI to tidy up and hide on its next frame.
pub fn request_hide(ctx: &egui::Context) {
    HIDE_REQUESTED.store(true, Ordering::SeqCst);
    ctx.request_repaint();
}

pub fn take_open_request() -> bool {
    OPEN_REQUESTED.swap(false, Ordering::SeqCst)
}

pub fn take_hide_request() -> bool {
    HIDE_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Hides immediately. Use [`request_hide`] from outside the UI.
pub fn hide_now() {
    if let Some(h) = hwnd() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
    trim_memory_later();
}

static HIDE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Most of MotionLaunch's memory is the graphics driver. While the bar is
/// hidden nothing touches it, so a few seconds after hiding we hand those
/// pages back to Windows. They come back on demand the next time it opens.
pub fn trim_memory_later() {
    let generation = HIDE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(4));
        if HIDE_GENERATION.load(Ordering::SeqCst) == generation && !is_visible() {
            let trimmed = unsafe { EmptyWorkingSet(GetCurrentProcess()).is_ok() };
            debug_log(&format!("memory trimmed: {trimmed}"));
        }
    });
}

// ---------------------------------------------------------------- timing
// Set MOTIONLAUNCH_TIMING=1 to log how long each open takes to
// %LOCALAPPDATA%\MotionLaunch\timing.log.

static SHOW_STARTED: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

fn mark_show_started() {
    *SHOW_STARTED.lock().unwrap() = Some(Instant::now());
}

pub fn debug_log(line: &str) {
    if std::env::var_os("MOTIONLAUNCH_TIMING").is_none() {
        return;
    }
    use std::io::Write;
    let path = crate::config::cache_dir().join("timing.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Called at the end of the first frame after opening.
pub fn log_show_time() {
    let Some(start) = SHOW_STARTED.lock().unwrap().take() else { return };
    if std::env::var_os("MOTIONLAUNCH_TIMING").is_none() {
        return;
    }
    use std::io::Write;
    let path = crate::config::cache_dir().join("timing.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "open -> first frame drawn: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    }
}

/// With the blur extended over the whole window, Windows would otherwise draw
/// minimise/maximise/close buttons on top of the bar. It also stops Alt+Space
/// opening a system menu on the bar itself.
unsafe fn strip_caption_styles(h: HWND) {
    let style = GetWindowLongPtrW(h, GWL_STYLE);
    let unwanted = (WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_CAPTION.0) as isize;
    // Only touch the window when needed: re-applying styles redraws the frame (~10 ms).
    if style & unwanted != 0 {
        SetWindowLongPtrW(h, GWL_STYLE, style & !unwanted);
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

unsafe fn position_on_cursor_monitor(h: HWND) {
    let mut cursor = POINT::default();
    if GetCursorPos(&mut cursor).is_err() {
        return;
    }
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return;
    }
    let mut rect = RECT::default();
    if GetWindowRect(h, &mut rect).is_err() {
        return;
    }
    let work = info.rcWork;
    let win_w = rect.right - rect.left;
    let x = work.left + ((work.right - work.left) - win_w) / 2;
    let y = work.top + ((work.bottom - work.top) as f32 * 0.22) as i32;
    let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
}

/// Windows only lets the app that received the keypress take focus. The
/// hotkey gives us that right, but attaching to the current foreground
/// thread makes it reliable even when another app is being stubborn.
unsafe fn force_foreground(h: HWND) {
    let fg = GetForegroundWindow();
    let fg_thread = GetWindowThreadProcessId(fg, None);
    let me = GetCurrentThreadId();
    let attach = fg_thread != 0 && fg_thread != me;
    if attach {
        let _ = AttachThreadInput(me, fg_thread, true);
    }
    let _ = BringWindowToTop(h);
    let _ = SetForegroundWindow(h);
    let _ = SetFocus(Some(h));
    if attach {
        let _ = AttachThreadInput(me, fg_thread, false);
    }
}

/// Switches between the two looks:
///
/// * **glass** — Windows' acrylic blur behind the bar, with Windows drawing the
///   rounded corners and shadow. Only used when Windows "Transparency effects" is on.
/// * **solid** — no blur; the window is fully see-through and MotionLaunch draws
///   its own rounded panel and soft shadow, which also lets the whole bar fade.
///
/// Returns true if glass is actually active.
pub fn apply_glass(want_glass: bool, dark: bool) -> bool {
    let Some(h) = hwnd() else { return false };
    unsafe {
        // Dark mode only matters for tinting the blur.
        set_dwm_u32(h, DWMWA_USE_IMMERSIVE_DARK_MODE, (want_glass && dark) as u32);
    }
    // Check the blur is available, but leave it OFF: the launcher switches it
    // on only once the bar has finished animating in (see `set_backdrop`).
    // Otherwise Windows shows a full-size frosted rectangle behind the animation.
    let handle = HwndHandle(h.0 as isize);
    let supported = want_glass && window_vibrancy::apply_acrylic(&handle, Some(acrylic_tint(dark))).is_ok();
    set_backdrop(false, dark);
    supported
}

fn acrylic_tint(dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        (18, 18, 24, 150)
    } else {
        (245, 245, 250, 150)
    }
}

/// Turns Windows' blur on or off behind the bar, together with everything
/// Windows draws for it (the extended frame, rounded corners, outline and
/// shadow). When off, the window is completely see-through, so only what
/// MotionLaunch draws is visible: that's what the open/close animations need.
pub fn set_backdrop(on: bool, dark: bool) {
    let Some(h) = hwnd() else { return };
    const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
    const COLOR_NONE: u32 = 0xFFFF_FFFE;
    unsafe {
        set_dwm_u32(h, DWMWA_BORDER_COLOR, if on { COLOR_DEFAULT } else { COLOR_NONE });
        let corners = if on { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
        set_dwm_u32(h, DWMWA_WINDOW_CORNER_PREFERENCE, corners.0 as u32);
        // The blur is drawn in the window frame, so the frame covers the whole window.
        let m = if on { -1 } else { 0 };
        let margins = MARGINS {
            cxLeftWidth: m,
            cxRightWidth: m,
            cyTopHeight: m,
            cyBottomHeight: m,
        };
        let _ = DwmExtendFrameIntoClientArea(h, &margins);
    }
    let handle = HwndHandle(h.0 as isize);
    if on {
        let _ = window_vibrancy::apply_acrylic(&handle, Some(acrylic_tint(dark)));
    } else {
        let _ = window_vibrancy::clear_acrylic(&handle);
    }
}

unsafe fn set_dwm_u32(h: HWND, attr: DWMWINDOWATTRIBUTE, value: u32) {
    let _ = DwmSetWindowAttribute(h, attr, &value as *const u32 as *const _, std::mem::size_of::<u32>() as u32);
}

/// Lets `window_vibrancy` work with a bare HWND.
struct HwndHandle(isize);

impl HasWindowHandle for HwndHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // SAFETY: the window lives for the whole program.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

/// Returns false if this window already exists in another process (after
/// bringing that one to the front). `name` keeps the launcher and the
/// Settings window separate.
pub fn claim_single_instance(name: &str, title: &str) -> bool {
    unsafe {
        // The handle is deliberately never closed: the mutex lives as long as the process.
        let mutex_name = wide(&format!("Local\\{name}"));
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        if already {
            let title = wide(title);
            if let Ok(existing) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
                if !existing.is_invalid() {
                    let _ = ShowWindow(existing, if title_is_launcher(&title) { SW_SHOW } else { SW_RESTORE });
                    let _ = SetForegroundWindow(existing);
                }
            }
            return false;
        }
    }
    true
}

fn title_is_launcher(title: &[u16]) -> bool {
    *title == wide(WINDOW_TITLE)
}

/// Colours a normal window's title bar to match the theme (Windows 11; ignored on 10).
pub fn style_title_bar(hwnd_raw: isize, dark: bool, caption: [u8; 3], text: [u8; 3]) {
    let h = HWND(hwnd_raw as *mut _);
    let colorref = |c: [u8; 3]| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16;
    unsafe {
        set_dwm_u32(h, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
        set_dwm_u32(h, DWMWA_CAPTION_COLOR, colorref(caption));
        set_dwm_u32(h, DWMWA_TEXT_COLOR, colorref(text));
    }
}

/// Brings the main window of a running program (e.g. "spotify.exe") to the
/// front. Returns false if it isn't running or has no window.
pub fn focus_app(exe_name: &str) -> bool {
    use windows::Win32::Foundation::{CloseHandle, LPARAM};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowTextLengthW, IsIconic, GW_OWNER, SW_RESTORE,
    };

    struct Search {
        exe: String,
        found: Option<HWND>,
    }

    unsafe extern "system" fn visit(h: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let search = &mut *(lparam.0 as *mut Search);
        // Only real, visible, top-level windows with a title.
        if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
            let _ = CloseHandle(process);
            if ok {
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                if path.ends_with(&format!("\\{}", search.exe)) {
                    search.found = Some(h);
                    return false.into(); // stop
                }
            }
        }
        true.into()
    }

    let mut search = Search {
        exe: exe_name.to_lowercase(),
        found: None,
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
        if let Some(h) = search.found {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return true;
        }
    }
    false
}

pub fn warn(title: &str, message: &str) {
    let t = wide(title);
    let m = wide(message);
    unsafe {
        MessageBoxW(None, PCWSTR(m.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONWARNING);
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
