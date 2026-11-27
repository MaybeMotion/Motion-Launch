//! App search: everything in the Start menu (including Microsoft Store apps,
//! via the shell's Applications folder) plus programs found in Program Files.
//!
//! The list is cached to disk so search works the instant MotionLaunch starts,
//! and refreshed in the background (at startup, then at most every 10 minutes
//! when you open the bar).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use eframe::egui;
use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem, SHGetKnownFolderPath,
    KF_FLAG_DEFAULT,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

use super::{AfterActivate, IconSource, Provider, ResultItem, SearchContext};
use crate::{config, shell};

const RESCAN_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppEntry {
    pub name: String,
    /// What gets opened: `shell:AppsFolder\...` or a full .exe path.
    pub target: String,
    /// Extra text shown under the name.
    pub detail: String,
}

pub struct AppsProvider {
    apps: Arc<RwLock<Vec<AppEntry>>>,
    updated: Arc<AtomicBool>,
    scanning: Arc<AtomicBool>,
    last_scan: Instant,
    ctx: egui::Context,
}

impl AppsProvider {
    pub fn new(ctx: egui::Context) -> Self {
        let cached = load_cache();
        let p = Self {
            apps: Arc::new(RwLock::new(cached)),
            updated: Arc::new(AtomicBool::new(false)),
            scanning: Arc::new(AtomicBool::new(false)),
            last_scan: Instant::now(),
            ctx,
        };
        p.rescan();
        p
    }

    fn rescan(&self) {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return; // already running
        }
        let apps = self.apps.clone();
        let updated = self.updated.clone();
        let scanning = self.scanning.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("app-index".into())
            .spawn(move || {
                shell::init_com();
                let fresh = scan();
                if !fresh.is_empty() {
                    save_cache(&fresh);
                    *apps.write().unwrap() = fresh;
                    updated.store(true, Ordering::SeqCst);
                    ctx.request_repaint();
                }
                scanning.store(false, Ordering::SeqCst);
                if !crate::window::is_visible() {
                    crate::window::trim_memory_later();
                }
            })
            .ok();
    }
}

impl Provider for AppsProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        let apps = self.apps.read().unwrap();
        for app in apps.iter() {
            let Some(score) = cx.fuzzy.score(cx.pattern, &app.name) else { continue };
            out.push(ResultItem {
                id: format!("app:{}", app.target.to_lowercase()),
                title: app.name.clone(),
                subtitle: app.detail.clone(),
                kind: "Application",
                action_label: "Open",
                icon: IconSource::Shell(app.target.clone()),
                score: score as f32,
                data: app.target.clone(),
                fallback: false,
                confirm: None,
                provider: 0,
            });
        }
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        shell::open(item.data.clone());
        AfterActivate::Hide
    }

    fn on_show(&mut self) {
        if self.last_scan.elapsed() > RESCAN_AFTER {
            self.last_scan = Instant::now();
            self.rescan();
        }
    }

    fn take_updated(&mut self) -> bool {
        self.updated.swap(false, Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------- cache

fn cache_path() -> PathBuf {
    config::cache_dir().join("apps.json")
}

fn load_cache() -> Vec<AppEntry> {
    std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_cache(apps: &[AppEntry]) {
    if let Ok(text) = serde_json::to_string(apps) {
        let _ = std::fs::write(cache_path(), text);
    }
}

// ---------------------------------------------------------------- scanning

fn scan() -> Vec<AppEntry> {
    let mut apps = scan_apps_folder();
    let mut seen_names: HashSet<String> = apps.iter().map(|a| norm(&a.name)).collect();
    let mut seen_exes: HashSet<String> = apps.iter().filter_map(|a| exe_stem(&a.target)).collect();
    // Folders that already have a Start menu entry: skip their other .exes
    // (e.g. 7-Zip's command-line 7z.exe next to the 7-Zip File Manager).
    let seen_dirs: HashSet<String> = apps.iter().map(|a| a.detail.to_lowercase()).collect();

    for app in scan_program_files() {
        let stem = exe_stem(&app.target).unwrap_or_default();
        let name = norm(&app.name);
        if seen_exes.contains(&stem) || seen_names.contains(&name) || seen_dirs.contains(&app.detail.to_lowercase()) {
            continue;
        }
        seen_exes.insert(stem);
        seen_names.insert(name);
        apps.push(app);
    }

    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Lowercase letters and digits only, for comparing names loosely.
fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The shell's "Applications" folder: exactly what the Start menu's All apps list shows,
/// including Microsoft Store apps.
fn scan_apps_folder() -> Vec<AppEntry> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut fetched = 0u32;
            let hr = items.Next(&mut batch, Some(&mut fetched));
            if hr.is_err() || fetched == 0 {
                break;
            }
            for item in batch.iter().take(fetched as usize).flatten() {
                let (Some(name), Some(parsing)) = (
                    display_name(item, SIGDN_NORMALDISPLAY),
                    display_name(item, SIGDN_PARENTRELATIVEPARSING),
                ) else {
                    continue;
                };
                if is_junk(&name, &parsing) {
                    continue;
                }
                let detail = describe(&parsing);
                out.push(AppEntry {
                    name,
                    target: format!("shell:AppsFolder\\{parsing}"),
                    detail,
                });
            }
        }
    }
    out
}

unsafe fn display_name(item: &IShellItem, kind: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    let p = item.GetDisplayName(kind).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

fn is_junk(name: &str, parsing: &str) -> bool {
    let n = name.to_lowercase();
    let p = parsing.to_lowercase();
    const BAD_NAME: [&str; 6] = ["uninstall", "readme", "read me", "release notes", "documentation", "license"];
    const BAD_EXT: [&str; 10] = [".url", ".txt", ".html", ".htm", ".chm", ".pdf", ".md", ".rtf", ".ini", ".log"];
    BAD_NAME.iter().any(|b| n.contains(b))
        || BAD_EXT.iter().any(|e| p.ends_with(e))
        || p.starts_with("http")
}

/// The grey line under an app's name: its folder, or what kind of app it is.
fn describe(parsing: &str) -> String {
    if let Some((scheme, _)) = parsing.split_once("://") {
        return match scheme.to_lowercase().as_str() {
            "steam" => "Steam game".into(),
            "com.epicgames.launcher" => "Epic Games".into(),
            _ => "Shortcut".into(),
        };
    }
    if !parsing.contains('\\') {
        // An app id rather than a path.
        return if parsing.contains('!') { "Microsoft Store app".into() } else { "Application".into() };
    }
    let path = resolve_known_folder(parsing);
    match Path::new(&path).parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.display().to_string(),
        _ => "Application".into(),
    }
}

/// Turns "{6D809377-...}\VideoLAN\VLC\vlc.exe" into "C:\Program Files\VideoLAN\VLC\vlc.exe".
fn resolve_known_folder(parsing: &str) -> String {
    let Some(rest) = parsing.strip_prefix('{') else { return parsing.to_string() };
    let Some((guid_text, tail)) = rest.split_once('}') else { return parsing.to_string() };
    let Ok(guid) = windows::core::GUID::try_from(guid_text) else { return parsing.to_string() };
    unsafe {
        match SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let base = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                format!("{base}{tail}")
            }
            Err(_) => parsing.to_string(),
        }
    }
}

fn exe_stem(target: &str) -> Option<String> {
    let lower = target.to_lowercase();
    if !lower.ends_with(".exe") {
        return None;
    }
    Path::new(&lower).file_stem().map(|s| s.to_string_lossy().to_string())
}

/// Programs in Program Files that aren't in the Start menu. To avoid helpers
/// and updaters, an .exe only counts if its name matches its folder
/// (e.g. `VideoLAN\VLC\vlc.exe`, `Mozilla Firefox\firefox.exe`).
fn scan_program_files() -> Vec<AppEntry> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(var) {
            let mut p = PathBuf::from(v);
            if var == "LOCALAPPDATA" {
                p.push("Programs");
            }
            roots.push(p);
        }
    }
    let mut out = Vec::new();
    for root in roots {
        walk(&root, 0, &mut out);
    }
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<AppEntry>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            if depth < 2 {
                walk(&path, depth + 1, out);
            }
        } else if depth > 0 && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            if let Some(app) = program_entry(&path) {
                out.push(app);
            }
        }
    }
}

fn program_entry(path: &Path) -> Option<AppEntry> {
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let stem_n = norm(&stem);
    if stem_n.len() < 2 {
        return None;
    }
    const BAD: [&str; 12] = [
        "unins", "uninstall", "setup", "install", "update", "crash", "helper", "report", "elevat", "service", "notif", "repair",
    ];
    if BAD.iter().any(|b| stem_n.contains(b)) {
        return None;
    }
    let parent = path.parent()?;
    let folder = parent.file_name()?.to_string_lossy().to_string();
    let grand = parent.parent().and_then(|g| g.file_name()).map(|g| g.to_string_lossy().to_string()).unwrap_or_default();

    if norm(&grand) == "commonfiles" {
        return None;
    }
    // The folder name must contain the exe name: "Mozilla Firefox\firefox.exe" yes,
    // "Steam\steamxboxutil.exe" no.
    let folder_n = norm(&folder);
    if !folder_n.contains(&stem_n) {
        return None;
    }
    let name = if folder_n.len() > stem_n.len() { folder.clone() } else { title_case(&stem) };

    Some(AppEntry {
        name,
        target: path.display().to_string(),
        detail: parent.display().to_string(),
    })
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
