//! The Settings window. Runs as its own process (`MotionLaunch.exe --settings`)
//! so it uses no memory while closed. Every change is saved straight away and
//! the launcher is told to reload (see `ipc`).

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui,
};
use motion_theme::Theme;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::config::{self, Animations, Config, OpenDirection, OpenStyle, Snippet, SnippetKind};
use crate::ui::anim;
use crate::ui::style::{self, mix, regular, semibold, Palette};
use crate::ui::widgets::{self, ButtonKind};
use crate::keyrec::{self, Recorded};
use crate::providers::{files, snippets as snippet_provider, web};
use crate::{brand, hotkey, ipc, shell, startup, window, winprefs};

pub const TITLE: &str = "MotionLaunch Settings";
const SIDEBAR_WIDTH: f32 = 214.0;

pub fn run() -> eframe::Result {
    if !window::claim_single_instance("MotionLaunch.Settings", TITLE) {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([900.0, 640.0])
            .with_min_inner_size([780.0, 520.0])
            .with_icon(brand::icon_data(64)),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(SettingsApp::new(cc)))))
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    General,
    Files,
    Snippets,
    Appearance,
    About,
}

impl Page {
    const ALL: [Page; 5] = [Page::General, Page::Files, Page::Snippets, Page::Appearance, Page::About];

    fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Files => "Files",
            Page::Snippets => "Snippets",
            Page::Appearance => "Appearance",
            Page::About => "About",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Page::General => "Your shortcut, startup, results and web search.",
            Page::Files => "The folders MotionLaunch searches. Changes inside them are picked up automatically.",
            Page::Snippets => "Text you paste often and PowerShell commands you run often, each found by a keyword.",
            Page::Appearance => "Themes and motion. Changes apply to the bar straight away.",
            Page::About => "Where MotionLaunch keeps things, and the keys it uses.",
        }
    }
}

struct SettingsApp {
    config: Config,
    themes: Vec<Theme>,
    palette: Palette,
    reduced: bool,
    hwnd: isize,
    brand: egui::TextureHandle,

    page: Page,
    page_since: f64,

    recording: bool,
    hotkey_status: Option<(String, bool)>,
    startup_on: bool,
    startup_status: Option<(String, bool)>,

    /// The snippet being added or edited, if any.
    draft: Option<Draft>,
    /// A snippet whose Delete button was pressed once ("Delete?").
    pending_delete: Option<usize>,
}

/// The editor's working copy of a snippet.
struct Draft {
    /// Position in the list when editing; None when adding.
    index: Option<usize>,
    name: String,
    keyword: String,
    /// 0 = text, 1 = PowerShell
    kind: usize,
    content: String,
    copy_output: bool,
    confirm: bool,
    error: Option<String>,
}

impl Draft {
    fn new() -> Self {
        Self {
            index: None,
            name: String::new(),
            keyword: String::new(),
            kind: 0,
            content: String::new(),
            copy_output: false,
            confirm: false,
            error: None,
        }
    }

    fn from(index: usize, s: &Snippet) -> Self {
        Self {
            index: Some(index),
            name: s.name.clone(),
            keyword: s.keyword.clone(),
            kind: if s.kind == SnippetKind::Text { 0 } else { 1 },
            content: s.content.clone(),
            copy_output: s.copy_output,
            confirm: s.confirm,
            error: None,
        }
    }

    /// Checks the draft and turns it into a snippet, or explains what's wrong.
    fn validate(&self, others: &[Snippet]) -> Result<Snippet, String> {
        let name = self.name.trim();
        let keyword = self.keyword.trim();
        if name.is_empty() {
            return Err("Give it a name.".into());
        }
        if keyword.is_empty() {
            return Err("Give it a keyword: the word you'll type to find it.".into());
        }
        if keyword.contains(char::is_whitespace) {
            return Err("The keyword must be one word, with no spaces.".into());
        }
        if let Some(e) = web::ENGINES.iter().find(|e| e.prefix.eq_ignore_ascii_case(keyword)) {
            return Err(format!("“{keyword}” is already used for {} searches. Pick another keyword.", e.name));
        }
        let clash = others
            .iter()
            .enumerate()
            .any(|(i, s)| Some(i) != self.index && s.keyword.eq_ignore_ascii_case(keyword));
        if clash {
            return Err(format!("Another snippet already uses “{keyword}”."));
        }
        if self.content.trim().is_empty() {
            return Err(if self.kind == 0 { "Add the text to copy." } else { "Add the PowerShell script to run." }.into());
        }
        let is_ps = self.kind == 1;
        Ok(Snippet {
            name: name.to_string(),
            keyword: keyword.to_string(),
            kind: if is_ps { SnippetKind::PowerShell } else { SnippetKind::Text },
            content: self.content.clone(),
            copy_output: is_ps && self.copy_output,
            confirm: is_ps && self.confirm,
        })
    }
}

impl SettingsApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut hwnd = 0;
        if let Ok(handle) = cc.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                hwnd = h.hwnd.get();
            }
        }
        style::install_fonts(&ctx);
        let brand = ctx.load_texture(
            "brand",
            egui::ColorImage::from_rgba_unmultiplied([64, 64], &brand::icon_rgba(64)),
            egui::TextureOptions::LINEAR,
        );
        let config = Config::load();
        let (themes, _) = motion_theme::load_themes();
        let palette = Palette::from_theme(motion_theme::find(&themes, &config.theme));
        let mut app = Self {
            reduced: config.reduced_motion(),
            config,
            themes,
            palette,
            hwnd,
            brand,
            page: Page::General,
            page_since: 0.0,
            recording: false,
            hotkey_status: None,
            startup_on: startup::is_enabled(),
            startup_status: None,
            draft: None,
            pending_delete: None,
        };
        app.apply_theme(&ctx);
        if startup::points_elsewhere() {
            app.startup_status = Some((
                "Windows is set to start a different copy of MotionLaunch. Turn this off and on again to use this one."
                    .into(),
                false,
            ));
        }
        app
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let theme = motion_theme::find(&self.themes, &self.config.theme).clone();
        self.palette = Palette::from_theme(&theme);
        self.palette.apply_to(ctx);
        let bg = self.palette.background;
        let fg = self.palette.text;
        if self.hwnd != 0 {
            window::style_title_bar(self.hwnd, theme.is_dark(), [bg.r(), bg.g(), bg.b()], [fg.r(), fg.g(), fg.b()]);
        }
    }

    /// Re-reads the file (the tray menu may have changed it), applies the
    /// change, saves, and tells the launcher.
    fn update_config(&mut self, change: impl FnOnce(&mut Config)) {
        let mut cfg = Config::load();
        change(&mut cfg);
        cfg.save();
        self.config = cfg;
        self.reduced = self.config.reduced_motion();
        ipc::notify_config_changed();
    }

    // ------------------------------------------------------------ hotkey recording

    fn set_recording(&mut self, on: bool, ctx: &egui::Context) {
        self.recording = on;
        if on {
            self.hotkey_status = None;
            keyrec::start(ctx);
        } else {
            keyrec::stop();
        }
    }

    fn handle_recording(&mut self, ctx: &egui::Context) {
        if !self.recording {
            return;
        }
        ctx.request_repaint(); // keeps the "listening" pulse moving
        // Clicked into another window: stop listening so the keyboard is never held.
        if ctx.input(|i| i.viewport().focused) == Some(false) {
            self.set_recording(false, ctx);
            return;
        }
        let Some(recorded) = keyrec::take() else { return };
        let (ctrl, alt, shift, win, key) = match recorded {
            Recorded::Cancelled => {
                self.set_recording(false, ctx);
                return;
            }
            Recorded::Unsupported => {
                self.hotkey_status = Some(("That key can't be used in a shortcut. Try another.".into(), false));
                keyrec::start_again(ctx);
                return;
            }
            Recorded::Combo { ctrl, alt, shift, win, key } => (ctrl, alt, shift, win, key),
        };
        let is_function_key = key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok();
        if !(ctrl || alt || win || is_function_key) {
            self.hotkey_status = Some((
                "Add Ctrl, Alt or Win to that key, so normal typing never triggers it.".into(),
                false,
            ));
            keyrec::start_again(ctx);
            return;
        }
        let mut parts: Vec<&str> = Vec::new();
        if ctrl {
            parts.push("Ctrl");
        }
        if alt {
            parts.push("Alt");
        }
        if shift {
            parts.push("Shift");
        }
        if win {
            parts.push("Win");
        }
        parts.push(&key);
        let text = parts.join("+");
        let result = if hotkey::parse(&text).is_none() {
            Err(format!("{text} can't be used as a shortcut. Try another."))
        } else {
            hotkey::check_available(&text, &self.config.hotkey)
        };
        match result {
            Ok(()) => {
                self.set_recording(false, ctx);
                self.update_config(|c| c.hotkey = text.clone());
                self.hotkey_status = Some((format!("Saved. Press {text} anywhere to open MotionLaunch."), true));
            }
            Err(e) => {
                self.hotkey_status = Some((e, false));
                keyrec::start_again(ctx);
            }
        }
    }

    // ------------------------------------------------------------ layout

    fn sidebar(&mut self, ui: &mut Ui, now: f64) {
        let pal = self.palette.clone();
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.add(egui::Image::new(&self.brand).fit_to_exact_size(vec2(30.0, 30.0)));
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("MotionLaunch").font(semibold(15.5)).color(pal.text));
                ui.label(RichText::new("Settings").font(regular(12.0)).color(pal.faint));
            });
        });
        ui.add_space(26.0);

        let item_h = 38.0;
        let top = ui.cursor().top();
        let width = ui.available_width();
        // The highlight glides between pages.
        let index = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0) as f32;
        let y = ui.ctx().animate_value_with_time(egui::Id::unique("nav"), index, if self.reduced { 0.0 } else { 0.2 });
        let pill = Rect::from_min_size(pos2(ui.cursor().left(), top + y * (item_h + 4.0)), vec2(width, item_h));
        ui.painter().rect_filled(pill, CornerRadius::same(9), pal.selection);
        if !pal.bold_selection {
            let bar = Rect::from_center_size(pos2(pill.left() + 3.0, pill.center().y), vec2(3.0, 18.0));
            ui.painter().rect_filled(bar, CornerRadius::same(2), pal.accent);
        }

        for (i, page) in Page::ALL.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(ui.cursor().left(), top + i as f32 * (item_h + 4.0)), vec2(width, item_h));
            let resp = ui.interact(rect, egui::Id::unique(("nav", i)), Sense::click());
            if resp.clicked() && self.page != *page {
                self.page = *page;
                self.page_since = now;
                let ctx = ui.ctx().clone();
                self.set_recording(false, &ctx);
            }
            let cover = (1.0 - (y - i as f32).abs()).clamp(0.0, 1.0);
            let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            let fg = mix(mix(pal.muted, pal.text, hover), pal.selection_text, cover);
            let icon_c = pos2(rect.left() + 22.0, rect.center().y);
            draw_nav_icon(ui.painter(), *page, icon_c, fg);
            ui.painter().text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, page.title(), semibold(14.0), fg);
        }
        ui.allocate_space(vec2(width, Page::ALL.len() as f32 * (item_h + 4.0)));

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(16.0);
            ui.label(
                RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                    .font(regular(11.5))
                    .color(pal.faint),
            );
        });
    }

    fn page_header(&self, ui: &mut Ui) {
        let pal = &self.palette;
        ui.label(RichText::new(self.page.title()).font(semibold(26.0)).color(pal.text));
        ui.add_space(4.0);
        ui.label(RichText::new(self.page.subtitle()).font(regular(13.5)).color(pal.muted));
        ui.add_space(4.0);
    }

    fn general(&mut self, ui: &mut Ui) {
        let pal = self.palette.clone();

        widgets::group_label(ui, &pal, "Shortcut");
        widgets::card(ui, &pal, |ui| {
            let desc = if self.recording {
                "Press the new keys now, e.g. Ctrl+Space. Esc cancels."
            } else {
                "Shows the search bar from anywhere in Windows."
            };
            let recording = self.recording;
            let current = self.config.hotkey.clone();
            let mut start = false;
            let mut cancel = false;
            widgets::row(ui, &pal, "Open MotionLaunch", desc, |ui| {
                if recording {
                    if widgets::button(ui, &pal, "Cancel", ButtonKind::Secondary).clicked() {
                        cancel = true;
                    }
                    listening_badge(ui, &pal);
                } else {
                    if widgets::button(ui, &pal, "Change", ButtonKind::Primary).clicked() {
                        start = true;
                    }
                    ui.add_space(6.0);
                    let keys: Vec<&str> = current.split('+').map(str::trim).collect();
                    widgets::keycaps(ui, &pal, &keys);
                }
            });
            let ctx = ui.ctx().clone();
            if start {
                self.set_recording(true, &ctx);
            }
            if cancel {
                self.set_recording(false, &ctx);
                self.hotkey_status = None;
            }
            if let Some((text, ok)) = &self.hotkey_status {
                widgets::status_line(ui, &pal, text, *ok);
            }
        });

        widgets::group_label(ui, &pal, "Startup");
        widgets::card(ui, &pal, |ui| {
            let mut on = self.startup_on;
            let mut flipped = false;
            widgets::row(
                ui,
                &pal,
                "Start with Windows",
                "Runs quietly in the tray when you sign in, so the shortcut always works.",
                |ui| {
                    flipped = widgets::toggle(ui, &pal, &mut on, self.reduced).changed();
                },
            );
            if flipped {
                match startup::set_enabled(on) {
                    Ok(()) => {
                        self.startup_on = on;
                        self.startup_status = None;
                    }
                    Err(e) => self.startup_status = Some((e, false)),
                }
            }
            if let Some((text, ok)) = &self.startup_status {
                widgets::status_line(ui, &pal, text, *ok);
            }
            widgets::divider(ui, &pal);

            let mut show = self.config.show_on_launch;
            let mut changed = false;
            widgets::row(
                ui,
                &pal,
                "Show the bar when opened manually",
                "When you start MotionLaunch yourself, pop the search bar up straight away.",
                |ui| {
                    changed = widgets::toggle(ui, &pal, &mut show, self.reduced).changed();
                },
            );
            if changed {
                self.update_config(|c| c.show_on_launch = show);
            }
        });

        widgets::group_label(ui, &pal, "Results");
        widgets::card(ui, &pal, |ui| {
            let mut value = self.config.max_results;
            widgets::row(ui, &pal, "Maximum results", "How many results the bar shows at once.", |ui| {
                if widgets::button(ui, &pal, "+", ButtonKind::Secondary).clicked() {
                    value = (value + 1).min(config::MAX_RESULTS);
                }
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::hover());
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, value.to_string(), semibold(16.0), pal.text);
                if widgets::button(ui, &pal, "–", ButtonKind::Secondary).clicked() {
                    value = value.saturating_sub(1).max(config::MIN_RESULTS);
                }
            });
            if value != self.config.max_results {
                self.update_config(|c| c.max_results = value);
            }
        });

        widgets::group_label(ui, &pal, "Web search");
        widgets::card(ui, &pal, |ui| {
            let choices = web::DEFAULT_CHOICES;
            let mut index = choices.iter().position(|id| *id == self.config.web_search).unwrap_or(0);
            let names: Vec<&str> = choices.iter().map(|id| web::engine(id).name).collect();
            let reduced = self.reduced;
            let mut changed = false;
            widgets::row(
                ui,
                &pal,
                "Search engine",
                "Used by “Search the web for …”, which is always the last result.",
                |ui| {
                    changed = widgets::segmented(ui, &pal, "engine", &names, &mut index, reduced);
                },
            );
            if changed {
                let id = choices[index].to_string();
                self.update_config(|c| c.web_search = id);
            }
            widgets::divider(ui, &pal);
            let prefixes: Vec<&str> = web::ENGINES.iter().map(|e| e.prefix).collect();
            let sites: Vec<&str> = web::ENGINES.iter().map(|e| e.name).collect();
            widgets::row(
                ui,
                &pal,
                "Site shortcuts",
                &format!(
                    "Type one, a space, then your search, e.g. “yt lofi beats”. In order: {}.",
                    sites.join(", ")
                ),
                |ui| widgets::keycaps(ui, &pal, &prefixes),
            );
        });
    }

    fn files(&mut self, ui: &mut Ui) {
        let pal = self.palette.clone();
        // The launcher re-writes the status after each scan; keep the numbers fresh.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));

        widgets::group_label(ui, &pal, "Folders");
        let mut remove = None;
        let mut add = false;
        widgets::card(ui, &pal, |ui| {
            let folders = self.config.file_folders.clone();
            if folders.is_empty() {
                widgets::info_row(ui, &pal, "No folders yet", "File search is off until you add a folder.");
                widgets::divider(ui, &pal);
            }
            for folder in &folders {
                let path = std::path::Path::new(folder);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| folder.clone());
                let desc = if path.is_dir() { folder.clone() } else { format!("{folder}  (can't be found)") };
                widgets::row(ui, &pal, &name, &desc, |ui| {
                    if widgets::button(ui, &pal, "Remove", ButtonKind::Secondary).clicked() {
                        remove = Some(folder.clone());
                    }
                });
                widgets::divider(ui, &pal);
            }
            widgets::row(
                ui,
                &pal,
                "Add a folder",
                "Everything inside it, including sub-folders, becomes searchable.",
                |ui| {
                    if widgets::button(ui, &pal, "Add folder…", ButtonKind::Primary).clicked() {
                        add = true;
                    }
                },
            );
        });
        if let Some(folder) = remove {
            self.update_config(|c| c.file_folders.retain(|f| f != &folder));
        }
        if add {
            if let Some(folder) = shell::pick_folder(self.hwnd) {
                let already = self.config.file_folders.iter().any(|f| f.eq_ignore_ascii_case(&folder));
                if !already {
                    self.update_config(|c| c.file_folders.push(folder));
                }
            }
        }

        widgets::group_label(ui, &pal, "Index");
        widgets::card(ui, &pal, |ui| {
            let (title, desc) = match files::read_status() {
                _ if self.config.file_folders.is_empty() => ("Nothing indexed".to_string(), "Add a folder above.".to_string()),
                Some(s) => (
                    format!("{} files and folders", group_thousands(s.items)),
                    format!("Updated {}. Kept up to date automatically while MotionLaunch runs.", time_ago(s.updated)),
                ),
                None => ("Indexing…".to_string(), "This only takes a moment.".to_string()),
            };
            widgets::info_row(ui, &pal, &title, &desc);
        });

        widgets::group_label(ui, &pal, "Good to know");
        widgets::card(ui, &pal, |ui| {
            widgets::row(ui, &pal, "Show a file in File Explorer", "Instead of opening it.", |ui| {
                widgets::keycaps(ui, &pal, &["Ctrl", "Enter"])
            });
            widgets::divider(ui, &pal);
            widgets::info_row(
                ui,
                &pal,
                "Skipped automatically",
                "Hidden and system files, and folders like node_modules, .git, build output (target, obj) and caches.",
            );
        });
    }

    fn snippets(&mut self, ui: &mut Ui) {
        if self.draft.is_some() {
            self.snippet_editor(ui);
            return;
        }
        let pal = self.palette.clone();

        widgets::group_label(ui, &pal, "Your snippets and commands");
        let mut edit = None;
        let mut delete = None;
        let mut add = false;
        widgets::card(ui, &pal, |ui| {
            let list = self.config.snippets.clone();
            if list.is_empty() {
                widgets::info_row(ui, &pal, "Nothing here yet", "Add text you paste often, or a command you run often.");
                widgets::divider(ui, &pal);
            }
            for (i, s) in list.iter().enumerate() {
                let what = match s.kind {
                    SnippetKind::Text => "Text",
                    SnippetKind::PowerShell if s.copy_output => "PowerShell, copies the result",
                    SnippetKind::PowerShell => "PowerShell",
                };
                let first_line = s.content.lines().next().unwrap_or("").trim();
                let short: String = first_line.chars().take(60).collect();
                let desc = format!("Type “{}” · {what} · {short}{}", s.keyword, if first_line.len() > 60 { "…" } else { "" });
                let asking = self.pending_delete == Some(i);
                widgets::row(ui, &pal, &s.name, &desc, |ui| {
                    let kind = if asking { ButtonKind::Danger } else { ButtonKind::Secondary };
                    if widgets::button(ui, &pal, if asking { "Delete?" } else { "Delete" }, kind).clicked() {
                        delete = Some((i, asking));
                    }
                    if widgets::button(ui, &pal, "Edit", ButtonKind::Secondary).clicked() {
                        edit = Some(i);
                    }
                });
                widgets::divider(ui, &pal);
            }
            widgets::row(
                ui,
                &pal,
                "Add a snippet or command",
                "Give it a keyword, then type that keyword in the bar.",
                |ui| {
                    if widgets::button(ui, &pal, "Add…", ButtonKind::Primary).clicked() {
                        add = true;
                    }
                },
            );
        });
        match delete {
            // Second press: really delete.
            Some((i, true)) => {
                self.pending_delete = None;
                self.update_config(|c| {
                    if i < c.snippets.len() {
                        c.snippets.remove(i);
                    }
                });
            }
            Some((i, false)) => self.pending_delete = Some(i),
            None => {}
        }
        if let Some(i) = edit {
            self.pending_delete = None;
            if let Some(s) = self.config.snippets.get(i) {
                self.draft = Some(Draft::from(i, s));
            }
        }
        if add {
            self.pending_delete = None;
            self.draft = Some(Draft::new());
        }

        widgets::group_label(ui, &pal, "How they work");
        widgets::card(ui, &pal, |ui| {
            widgets::info_row(ui, &pal, "Text snippets", "Type the keyword and press Enter: the text is copied, ready to paste.");
            widgets::divider(ui, &pal);
            widgets::info_row(
                ui,
                &pal,
                "PowerShell commands",
                "Type the keyword and press Enter: the script runs hidden in the background. “Copy the result” puts what it prints on your clipboard.",
            );
            widgets::divider(ui, &pal);
            widgets::info_row(
                ui,
                &pal,
                "Placeholders",
                "{date} and {time} are filled in when used. {arg} is whatever you type after the keyword, e.g. a “kill” command with Stop-Process -Name {arg} runs as “kill notepad”.",
            );
            widgets::divider(ui, &pal);
            let log = snippet_provider::last_log_path();
            widgets::row(
                ui,
                &pal,
                "Last command's output",
                "If a command didn't do what you expected, its output and any errors are saved here.",
                |ui| {
                    if log.exists() && widgets::button(ui, &pal, "Open log", ButtonKind::Secondary).clicked() {
                        shell::open(log.display().to_string());
                    }
                },
            );
        });
    }

    fn snippet_editor(&mut self, ui: &mut Ui) {
        let pal = self.palette.clone();
        let reduced = self.reduced;
        let mut save = false;
        let mut cancel = false;
        {
            let draft = self.draft.as_mut().unwrap();
            widgets::group_label(ui, &pal, if draft.index.is_some() { "Edit snippet" } else { "New snippet" });
            widgets::card(ui, &pal, |ui| {
                ui.add_space(14.0);
                field_label(ui, &pal, "Name", "Shown in the results.");
                let mut edited = ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.name)
                            .hint_text("e.g. Email signature")
                            .font(regular(14.0))
                            .margin(Margin::symmetric(10, 8))
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
                ui.add_space(14.0);
                field_label(ui, &pal, "Keyword", "What you type in the bar to find it. One word, no spaces.");
                edited |= ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.keyword)
                            .hint_text("e.g. sig")
                            .font(regular(14.0))
                            .margin(Margin::symmetric(10, 8))
                            .desired_width(220.0),
                    )
                    .changed();
                ui.add_space(6.0);
                widgets::divider(ui, &pal);
                widgets::row(ui, &pal, "Type", "Text is copied; PowerShell is run.", |ui| {
                    widgets::segmented(ui, &pal, "snippet-kind", &["Text", "PowerShell"], &mut draft.kind, reduced);
                });
                widgets::divider(ui, &pal);
                ui.add_space(12.0);
                let is_ps = draft.kind == 1;
                if is_ps {
                    field_label(ui, &pal, "PowerShell script", "Runs hidden, with no window. {arg} is inserted as a quoted string.");
                } else {
                    field_label(ui, &pal, "Text to copy", "Can be several lines. {date}, {time} and {arg} are filled in.");
                }
                let font = if is_ps { egui::FontId::monospace(13.0) } else { regular(14.0) };
                let hint = if is_ps { "Stop-Process -Name {arg}" } else { "Kind regards,\nYour name" };
                edited |= ui
                    .add(
                        egui::TextEdit::multiline(&mut draft.content)
                            .hint_text(hint)
                            .font(font)
                            .code_editor_if(is_ps)
                            .margin(Margin::symmetric(10, 8))
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
                if edited {
                    draft.error = None; // you're fixing it: stop shouting
                }
                ui.add_space(8.0);
                if is_ps {
                    widgets::divider(ui, &pal);
                    widgets::row(ui, &pal, "Copy the result", "Put what the script prints on your clipboard.", |ui| {
                        widgets::toggle(ui, &pal, &mut draft.copy_output, reduced);
                    });
                    widgets::divider(ui, &pal);
                    widgets::row(ui, &pal, "Ask before running", "Shows a red “are you sure?” first. Use it for anything destructive.", |ui| {
                        widgets::toggle(ui, &pal, &mut draft.confirm, reduced);
                    });
                }
                if let Some(e) = &draft.error {
                    ui.add_space(6.0);
                    widgets::status_line(ui, &pal, e, false);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if widgets::button(ui, &pal, "Save", ButtonKind::Primary).clicked() {
                        save = true;
                    }
                    if widgets::button(ui, &pal, "Cancel", ButtonKind::Secondary).clicked() {
                        cancel = true;
                    }
                });
                ui.add_space(16.0);
            });
        }
        if cancel {
            self.draft = None;
            return;
        }
        if save {
            let draft = self.draft.as_ref().unwrap();
            match draft.validate(&self.config.snippets) {
                Ok(snippet) => {
                    let index = draft.index;
                    self.update_config(|c| match index {
                        Some(i) if i < c.snippets.len() => c.snippets[i] = snippet,
                        _ => c.snippets.push(snippet),
                    });
                    self.draft = None;
                }
                Err(e) => self.draft.as_mut().unwrap().error = Some(e),
            }
        }
    }

    fn appearance(&mut self, ui: &mut Ui) {
        let pal = self.palette.clone();

        widgets::group_label(ui, &pal, "Theme");
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
            for theme in &self.themes {
                let active = theme.id == motion_theme::find(&self.themes, &self.config.theme).id;
                if theme_card(ui, theme, active, &pal, self.reduced).clicked() && !active {
                    picked = Some(theme.id.clone());
                }
            }
        });
        if let Some(id) = picked {
            self.update_config(|c| c.theme = id);
            let ctx = ui.ctx().clone();
            self.apply_theme(&ctx);
        }
        ui.add_space(14.0);
        widgets::card(ui, &pal, |ui| {
            widgets::row(
                ui,
                &pal,
                "Your own themes",
                "Themes are small text files shared by every Motion app. Copy the example in the folder to start.",
                |ui| {
                    if widgets::button(ui, &pal, "Open themes folder", ButtonKind::Secondary).clicked() {
                        shell::open(motion_theme::ensure_themes_dir().display().to_string());
                    }
                },
            );
            widgets::divider(ui, &pal);
            let mut follow = self.config.follow_suite;
            let reduced = self.reduced;
            let mut changed = false;
            widgets::row(
                ui,
                &pal,
                "Follow the Motion suite theme",
                "Use the same theme and animation setting as your other Motion apps (for example the one picked in MotionHub). A theme you pick here is shared with them too.",
                |ui| {
                    changed = widgets::toggle(ui, &pal, &mut follow, reduced).changed();
                },
            );
            if changed {
                self.update_config(|c| c.follow_suite = follow);
            }
        });

        widgets::group_label(ui, &pal, "Motion");
        widgets::card(ui, &pal, |ui| {
            let mut index = match self.config.animations {
                Animations::Auto => 0,
                Animations::Full => 1,
                Animations::Reduced => 2,
            };
            let windows_says = if winprefs::animations_enabled() { "on" } else { "off" };
            let desc = format!(
                "Auto follows Windows' Animation effects setting (currently {windows_says}). Reduced makes the bar appear and disappear instantly."
            );
            let reduced = self.reduced;
            let mut changed = false;
            widgets::row(ui, &pal, "Animations", &desc, |ui| {
                changed = widgets::segmented(ui, &pal, "animations", &["Auto", "Full", "Reduced"], &mut index, reduced);
            });
            if changed {
                let value = [Animations::Auto, Animations::Full, Animations::Reduced][index];
                self.update_config(|c| c.animations = value);
            }
            widgets::divider(ui, &pal);
            let styles = [OpenStyle::Wave, OpenStyle::Ripple, OpenStyle::Grow];
            let mut style_index = styles.iter().position(|s| *s == self.config.open_style).unwrap_or(0);
            let mut style_changed = false;
            widgets::row(
                ui,
                &pal,
                "Opening animation",
                "Wave rolls across and leaves the bar behind it. Ripple swells out from the middle like a droplet. Grow fades and grows into place.",
                |ui| {
                    style_changed = widgets::segmented(ui, &pal, "open-style", &["Wave", "Ripple", "Grow"], &mut style_index, reduced);
                },
            );
            if style_changed {
                let value = styles[style_index];
                self.update_config(|c| c.open_style = value);
            }
            widgets::divider(ui, &pal);
            let directions = [OpenDirection::Left, OpenDirection::Right, OpenDirection::Centre];
            let mut dir_index = directions.iter().position(|d| *d == self.config.open_direction).unwrap_or(0);
            let mut dir_changed = false;
            let desc = if self.config.open_style == OpenStyle::Grow {
                "Where Wave and Ripple start. (Grow always drops in from above.)"
            } else {
                "Where the animation starts. From centre, the wave parts in both directions."
            };
            widgets::row(ui, &pal, "Direction", desc, |ui| {
                dir_changed =
                    widgets::segmented(ui, &pal, "open-direction", &["From left", "From right", "From centre"], &mut dir_index, reduced);
            });
            if dir_changed {
                let value = directions[dir_index];
                self.update_config(|c| c.open_direction = value);
            }
        });

        widgets::group_label(ui, &pal, "Blur");
        widgets::card(ui, &pal, |ui| {
            let (title, desc) = if winprefs::transparency_enabled() {
                ("Frosted glass is on", "Windows' Transparency effects are on, so the bar blurs whatever is behind it.")
            } else {
                (
                    "Solid background",
                    "Windows' Transparency effects are off, so the bar uses a solid background. Turn them on to get frosted glass.",
                )
            };
            widgets::row(ui, &pal, title, desc, |ui| {
                if widgets::button(ui, &pal, "Windows colour settings", ButtonKind::Secondary).clicked() {
                    shell::open("ms-settings:colors".into());
                }
            });
        });
    }

    fn about(&mut self, ui: &mut Ui) {
        let pal = self.palette.clone();
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.brand).fit_to_exact_size(vec2(56.0, 56.0)));
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("MotionLaunch").font(semibold(20.0)).color(pal.text));
                ui.label(
                    RichText::new(format!("Version {}  ·  Part of the Motion suite", env!("CARGO_PKG_VERSION")))
                        .font(regular(12.5))
                        .color(pal.muted),
                );
            });
        });

        widgets::group_label(ui, &pal, "Keys in the bar");
        widgets::card(ui, &pal, |ui| {
            let keys: [(&str, &[&str]); 5] = [
                ("Move through results", &["↑", "↓"]),
                ("Open the highlighted result", &["Enter"]),
                ("Show a file in its folder", &["Ctrl", "Enter"]),
                ("Next / previous result", &["Tab"]),
                ("Close the bar", &["Esc"]),
            ];
            for (i, (label, caps)) in keys.iter().enumerate() {
                if i > 0 {
                    widgets::divider(ui, &pal);
                }
                widgets::row(ui, &pal, label, "", |ui| widgets::keycaps(ui, &pal, caps));
            }
        });

        widgets::group_label(ui, &pal, "Files");
        widgets::card(ui, &pal, |ui| {
            let cfg_dir = config::config_dir();
            widgets::row(ui, &pal, "Settings and usage history", &cfg_dir.display().to_string(), |ui| {
                if widgets::button(ui, &pal, "Open folder", ButtonKind::Secondary).clicked() {
                    shell::open(cfg_dir.display().to_string());
                }
            });
            widgets::divider(ui, &pal);
            let themes_dir = motion_theme::themes_dir();
            widgets::row(ui, &pal, "Shared Motion themes", &themes_dir.display().to_string(), |ui| {
                if widgets::button(ui, &pal, "Open folder", ButtonKind::Secondary).clicked() {
                    shell::open(motion_theme::ensure_themes_dir().display().to_string());
                }
            });
        });
        ui.add_space(24.0);
    }
}

impl eframe::App for SettingsApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        keyrec::stop(); // never leave the shortcut recorder running
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.handle_recording(&ctx);
        let pal = self.palette.clone();

        egui::Panel::left("nav")
            .exact_size(SIDEBAR_WIDTH)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(mix(pal.background, pal.surface, 0.28))
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ui, |ui| {
                // Just a right-hand edge, not a full outline.
                let r = ui.max_rect().expand2(vec2(14.0, 0.0));
                ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, pal.border));
                self.sidebar(ui, now)
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.background).inner_margin(Margin {
                left: 36,
                right: 36,
                top: 28,
                bottom: 0,
            }))
            .show(ui, |ui| {
                // New page: fade in while drifting up into place.
                let t = if self.reduced { 1.0 } else { ((now - self.page_since) / 0.26) as f32 };
                if t < 1.0 {
                    ctx.request_repaint();
                }
                let e = anim::ease_out_cubic(t);
                ui.set_opacity(e.clamp(0.0, 1.0));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let w = ui.available_width().min(760.0);
                    ui.set_max_width(w);
                    ui.add_space(12.0 * (1.0 - e));
                    self.page_header(ui);
                    match self.page {
                        Page::General => self.general(ui),
                        Page::Files => self.files(ui),
                        Page::Snippets => self.snippets(ui),
                        Page::Appearance => self.appearance(ui),
                        Page::About => self.about(ui),
                    }
                    ui.add_space(28.0);
                });
            });
    }
}

// ------------------------------------------------------------ pieces

/// A pulsing "Listening…" pill shown while recording a shortcut.
fn listening_badge(ui: &mut Ui, pal: &Palette) {
    let t = ui.input(|i| i.time) as f32;
    let pulse = 0.5 + 0.5 * (t * 4.0).sin();
    let font = semibold(13.0);
    let (rect, _) = ui.allocate_exact_size(vec2(130.0, 32.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), pal.accent.gamma_multiply(0.14 + 0.1 * pulse));
    painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.5, pal.accent.gamma_multiply(0.5 + 0.5 * pulse)), StrokeKind::Inside);
    painter.circle_filled(pos2(rect.left() + 16.0, rect.center().y), 4.0, pal.accent);
    painter.text(pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, "Listening…", font, pal.text);
}

/// A clickable preview of a theme: a tiny launcher drawn in its colours.
fn theme_card(ui: &mut Ui, theme: &Theme, active: bool, pal: &Palette, reduced: bool) -> egui::Response {
    let size = vec2(206.0, 158.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), if reduced { 0.0 } else { 0.14 });
    let chosen = ui.ctx().animate_bool_with_time(resp.id.with("active"), active, if reduced { 0.0 } else { 0.2 });
    let painter = ui.painter();
    let t = Palette::from_theme(theme);

    // Card
    let lift = -2.0 * hover;
    let card = rect.translate(vec2(0.0, lift));
    painter.rect_filled(card, CornerRadius::same(12), widgets::card_fill(pal));
    let outline = mix(mix(pal.border, pal.muted, hover * 0.6), pal.accent, chosen);
    painter.rect_stroke(card, CornerRadius::same(12), Stroke::new(1.0 + chosen, outline), StrokeKind::Inside);

    // Mini launcher
    let preview = Rect::from_min_size(card.min + vec2(12.0, 12.0), vec2(card.width() - 24.0, 98.0));
    painter.rect_filled(preview, CornerRadius::same(8), t.background);
    painter.rect_stroke(preview, CornerRadius::same(8), Stroke::new(1.0, t.border), StrokeKind::Inside);
    let sx = preview.left() + 12.0;
    painter.circle_stroke(pos2(sx + 3.0, preview.top() + 14.0), 3.5, Stroke::new(1.3, t.muted));
    painter.rect_filled(
        Rect::from_min_size(pos2(sx + 12.0, preview.top() + 11.0), vec2(56.0, 6.0)),
        CornerRadius::same(3),
        t.faint,
    );
    painter.hline(preview.x_range(), preview.top() + 27.0, Stroke::new(1.0, t.border));
    for i in 0..3 {
        let row = Rect::from_min_size(
            pos2(preview.left() + 5.0, preview.top() + 31.0 + i as f32 * 21.0),
            vec2(preview.width() - 10.0, 20.0),
        );
        let selected = i == 1;
        let (title_c, sub_c) = if selected {
            painter.rect_filled(row, CornerRadius::same(5), t.selection);
            if !t.bold_selection {
                painter.rect_filled(
                    Rect::from_center_size(pos2(row.left() + 1.5, row.center().y), vec2(2.0, 10.0)),
                    CornerRadius::same(1),
                    t.accent,
                );
            }
            (t.selection_text, t.selection_muted)
        } else {
            (t.text, t.muted)
        };
        painter.rect_filled(
            Rect::from_min_size(pos2(row.left() + 7.0, row.top() + 4.0), vec2(12.0, 12.0)),
            CornerRadius::same(3),
            if selected { t.accent } else { t.surface },
        );
        painter.rect_filled(
            Rect::from_min_size(pos2(row.left() + 25.0, row.top() + 5.0), vec2(60.0 - i as f32 * 8.0, 4.5)),
            CornerRadius::same(2),
            title_c,
        );
        painter.rect_filled(
            Rect::from_min_size(pos2(row.left() + 25.0, row.top() + 12.0), vec2(40.0, 3.5)),
            CornerRadius::same(2),
            sub_c.gamma_multiply(0.8),
        );
    }

    // Name + mode
    let name_y = preview.bottom() + 22.0;
    painter.text(pos2(card.left() + 14.0, name_y), Align2::LEFT_CENTER, &theme.name, semibold(14.0), pal.text);
    let mode = if theme.is_dark() { "Dark" } else { "Light" };
    painter.text(pos2(card.left() + 14.0, name_y + 17.0), Align2::LEFT_CENTER, mode, regular(12.0), pal.faint);

    // Tick badge on the active theme
    if chosen > 0.01 {
        let c = pos2(card.right() - 22.0, name_y + 8.0);
        painter.circle_filled(c, 10.0 * (0.6 + 0.4 * chosen), pal.accent.gamma_multiply(chosen));
        let tick = Stroke::new(2.0, pal.on_accent.gamma_multiply(chosen));
        painter.line_segment([c + vec2(-4.5, 0.0), c + vec2(-1.2, 3.4)], tick);
        painter.line_segment([c + vec2(-1.2, 3.4), c + vec2(4.8, -3.6)], tick);
    }
    resp
}

/// A field's title and one-line explanation, above its text box.
fn field_label(ui: &mut Ui, pal: &Palette, title: &str, desc: &str) {
    ui.label(RichText::new(title).font(semibold(14.0)).color(pal.text));
    ui.add_space(1.0);
    ui.label(RichText::new(desc).font(regular(12.5)).color(pal.muted));
    ui.add_space(6.0);
}

/// Small helper so the PowerShell box can switch to code-editor behaviour.
trait CodeEditorIf {
    fn code_editor_if(self, on: bool) -> Self;
}

impl CodeEditorIf for egui::TextEdit<'_> {
    fn code_editor_if(self, on: bool) -> Self {
        if on {
            self.code_editor()
        } else {
            self
        }
    }
}

fn group_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "just now", "5 minutes ago", "2 hours ago"
fn time_ago(unix_secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let secs = now.saturating_sub(unix_secs);
    match secs {
        0..=59 => "just now".into(),
        60..=119 => "a minute ago".into(),
        120..=3599 => format!("{} minutes ago", secs / 60),
        3600..=7199 => "an hour ago".into(),
        7200..=86399 => format!("{} hours ago", secs / 3600),
        _ => format!("{} days ago", secs / 86400),
    }
}

/// Simple line icons for the sidebar.
fn draw_nav_icon(painter: &egui::Painter, page: Page, c: egui::Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    match page {
        Page::General => {
            // Sliders
            for (i, knob) in [(-5.0, -3.0), (0.0, 3.0), (5.0, -1.0)].iter().enumerate() {
                let x = c.x + knob.0;
                painter.line_segment([pos2(x, c.y - 7.0), pos2(x, c.y + 7.0)], stroke);
                painter.circle_filled(pos2(x, c.y + knob.1), 2.4, color);
                let _ = i;
            }
        }
        Page::Files => {
            // Folder
            let pts = vec![
                pos2(c.x - 8.0, c.y - 5.5),
                pos2(c.x - 3.0, c.y - 5.5),
                pos2(c.x - 1.5, c.y - 3.5),
                pos2(c.x + 8.0, c.y - 3.5),
                pos2(c.x + 8.0, c.y + 6.0),
                pos2(c.x - 8.0, c.y + 6.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Page::Snippets => {
            // Note with lines
            let page_rect = Rect::from_center_size(c, vec2(14.0, 16.0));
            painter.rect_stroke(page_rect, CornerRadius::same(2), stroke, StrokeKind::Middle);
            for i in 0..3 {
                let y = page_rect.top() + 4.5 + i as f32 * 3.6;
                let w = if i == 2 { 5.0 } else { 8.0 };
                painter.line_segment([pos2(page_rect.left() + 3.0, y), pos2(page_rect.left() + 3.0 + w, y)], Stroke::new(1.3, color));
            }
        }
        Page::Appearance => {
            // Half-filled circle (contrast)
            painter.circle_stroke(c, 7.0, stroke);
            let mut points = vec![pos2(c.x, c.y - 7.0)];
            for i in 0..=12 {
                let a = std::f32::consts::PI * (i as f32 / 12.0) - std::f32::consts::FRAC_PI_2;
                points.push(pos2(c.x - 7.0 * a.cos(), c.y + 7.0 * a.sin()));
            }
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Page::About => {
            painter.circle_stroke(c, 7.0, stroke);
            painter.circle_filled(pos2(c.x, c.y - 3.2), 1.2, color);
            painter.line_segment([pos2(c.x, c.y - 0.5), pos2(c.x, c.y + 4.0)], stroke);
        }
    }
}
