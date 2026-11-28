//! Settings, stored as TOML in %APPDATA%\MotionLaunch\config.toml.
//! Edited through the Settings window; hand edits work too.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Global shortcut, e.g. "Alt+Space", "Ctrl+Shift+Space", "Win+Alt+K".
    pub hotkey: String,
    /// How many results to show at once.
    pub max_results: usize,
    /// Theme id: "midnight", "daylight", "ember", or the file name of one of
    /// your own themes in %APPDATA%\Motion\themes.
    pub theme: String,
    /// "auto" follows Windows' "Animation effects" setting; "full" or "reduced" override it.
    pub animations: Animations,
    /// How the bar appears: "wave", "ripple" or "grow".
    pub open_style: OpenStyle,
    /// Where Wave and Ripple start: "left", "right" or "centre".
    pub open_direction: OpenDirection,
    /// Pop the bar up when you start MotionLaunch yourself (not at Windows sign-in).
    pub show_on_launch: bool,
    /// Engine for "Search the web for …": "google", "bing" or "duckduckgo".
    pub web_search: String,
    /// Folders whose files and sub-folders can be searched.
    pub file_folders: Vec<String>,
    /// Your text snippets and PowerShell commands.
    pub snippets: Vec<Snippet>,
    /// Use (and share) the theme and animation setting of the whole Motion
    /// suite, in %APPDATA%\Motion\suite.toml (e.g. as set in MotionHub).
    pub follow_suite: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    /// Shown in results, e.g. "Email signature".
    pub name: String,
    /// What you type to find it, e.g. "sig". No spaces.
    pub keyword: String,
    pub kind: SnippetKind,
    /// The text to copy, or the PowerShell script to run.
    /// Placeholders: {date}, {time}, {arg} (what you type after the keyword).
    pub content: String,
    /// PowerShell only: put what the command prints on the clipboard.
    #[serde(default)]
    pub copy_output: bool,
    /// PowerShell only: ask "are you sure?" first.
    #[serde(default)]
    pub confirm: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnippetKind {
    Text,
    PowerShell,
}

/// Two harmless examples so the feature is easy to discover.
pub fn example_snippets() -> Vec<Snippet> {
    vec![
        Snippet {
            name: "Today's date".into(),
            keyword: "today".into(),
            kind: SnippetKind::Text,
            content: "{date}".into(),
            copy_output: false,
            confirm: false,
        },
        Snippet {
            name: "Copy my local IP address".into(),
            keyword: "ip".into(),
            kind: SnippetKind::PowerShell,
            content: "(Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway } | Select-Object -First 1).IPv4Address.IPAddress".into(),
            copy_output: true,
            confirm: false,
        },
    ]
}

/// Documents, Downloads and Desktop, wherever Windows actually keeps them
/// (they may be moved to OneDrive or another drive).
pub fn default_file_folders() -> Vec<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    let mut out = Vec::new();
    for id in [&FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Desktop] {
        unsafe {
            if let Ok(p) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
                if let Ok(s) = p.to_string() {
                    out.push(s);
                }
                CoTaskMemFree(Some(p.0 as *const _));
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Animations {
    Auto,
    Full,
    Reduced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenStyle {
    /// A rolling wave sweeps across and leaves the bar behind it.
    Wave,
    /// The bar blooms out in a circle from the search icon.
    Ripple,
    /// The bar fades in and grows into place.
    Grow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenDirection {
    Left,
    Right,
    #[serde(alias = "center")]
    Centre,
}

pub const MIN_RESULTS: usize = 3;
pub const MAX_RESULTS: usize = 12;

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".into(),
            max_results: 8,
            theme: motion_theme::DEFAULT_THEME.into(),
            animations: Animations::Auto,
            open_style: OpenStyle::Wave,
            open_direction: OpenDirection::Left,
            show_on_launch: true,
            web_search: "google".into(),
            file_folders: default_file_folders(),
            snippets: example_snippets(),
            follow_suite: true,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }

    /// Loads the config, creating it with defaults on first run.
    pub fn load() -> Self {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => {
                let mut cfg: Self = toml::from_str(&text).unwrap_or_default();
                cfg.max_results = cfg.max_results.clamp(MIN_RESULTS, MAX_RESULTS);
                cfg
            }
            Err(_) => {
                let cfg = Self::default();
                cfg.save();
                cfg
            }
        }
    }

    pub fn save(&self) {
        if let Ok(text) = toml::to_string_pretty(self) {
            let header = "# MotionLaunch settings. Easiest to change in Settings (tray icon > Settings),\n\
                          # but hand edits work too: save, then restart MotionLaunch.\n\
                          # hotkey     e.g. \"Alt+Space\", \"Ctrl+Space\", \"Win+Alt+K\"\n\
                          # theme      \"midnight\", \"daylight\", \"ember\" or one of yours in %APPDATA%\\Motion\\themes\n\
                          # animations \"auto\" (follow Windows), \"full\" or \"reduced\"\n\
                          # open_style \"wave\", \"ripple\" or \"grow\"\n\
                          # open_direction  where wave/ripple start: \"left\", \"right\" or \"centre\"\n\
                          # web_search \"google\", \"bing\" or \"duckduckgo\"\n\
                          # file_folders  folders searched for files (add/remove in Settings > Files)\n\
                          # [[snippets]]  your text snippets and PowerShell commands (edit in Settings > Snippets)\n\
                          # follow_suite  true: use and share the Motion suite's theme (%APPDATA%\\Motion\\suite.toml)\n\n";
            let _ = std::fs::create_dir_all(config_dir());
            let _ = std::fs::write(Self::path(), format!("{header}{text}"));
        }
    }

    /// Whether animations should be kept to a minimum right now.
    pub fn reduced_motion(&self) -> bool {
        match self.animations {
            Animations::Full => false,
            Animations::Reduced => true,
            Animations::Auto => !crate::winprefs::animations_enabled(),
        }
    }
}

/// %APPDATA%\MotionLaunch — settings and things you'd want to keep.
pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("MotionLaunch")
}

/// %LOCALAPPDATA%\MotionLaunch — caches that can be rebuilt at any time.
pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(config_dir);
    let dir = base.join("MotionLaunch");
    let _ = std::fs::create_dir_all(&dir);
    dir
}
