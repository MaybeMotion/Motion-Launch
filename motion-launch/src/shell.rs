//! Small helpers around the Windows shell: opening things, the clipboard, COM setup.

use std::os::windows::process::CommandExt;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::window::wide;

/// Every background thread that talks to the shell must call this first.
pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
}

/// For background threads that use Windows Runtime APIs (media controls).
pub fn init_com_mta() {
    use windows::Win32::System::Com::COINIT_MULTITHREADED;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Opens a file, folder, URL, program or `shell:AppsFolder\...` item, the
/// same way double-clicking it would. Runs on its own thread so the UI never waits.
pub fn open(target: String) {
    std::thread::spawn(move || {
        init_com();
        let file = wide(&target);
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    });
}

/// The standard Windows "choose a folder" dialog. None if cancelled.
pub fn pick_folder(owner_hwnd: isize) -> Option<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    init_com();
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(w!("Choose a folder for MotionLaunch to search"));
        let owner = (owner_hwnd != 0).then_some(HWND(owner_hwnd as *mut _));
        dialog.Show(owner).ok()?; // an error here just means "cancelled"
        let item = dialog.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text
    }
}

/// Opens File Explorer with `path` selected.
pub fn show_in_folder(path: &str) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let _ = std::process::Command::new(format!("{windir}\\explorer.exe"))
        .raw_arg(format!("/select,\"{path}\""))
        .spawn();
}

/// Puts text on the clipboard. Retries briefly if another app has it open.
pub fn copy_text(text: &str) -> bool {
    let data = wide(text);
    for _ in 0..10 {
        unsafe {
            if OpenClipboard(None).is_err() {
                std::thread::sleep(std::time::Duration::from_millis(15));
                continue;
            }
            let ok = (|| {
                EmptyClipboard().ok()?;
                let bytes = data.len() * 2;
                let mem = GlobalAlloc(GMEM_MOVEABLE, bytes).ok()?;
                let ptr = GlobalLock(mem) as *mut u16;
                if ptr.is_null() {
                    let _ = GlobalFree(Some(mem));
                    return None;
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
                let _ = GlobalUnlock(mem);
                // On success the clipboard owns the memory.
                if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0))).is_err() {
                    let _ = GlobalFree(Some(HGLOBAL(mem.0)));
                    return None;
                }
                Some(())
            })()
            .is_some();
            let _ = CloseClipboard();
            return ok;
        }
    }
    false
}
