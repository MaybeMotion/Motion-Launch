//! The launcher window: search box, results list, keyboard handling, themes
//! and animations.

use eframe::egui::{
    self, emath::TSTransform, pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Sense, Shadow,
    Stroke, StrokeKind,
};
use motion_theme::Theme;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::config::{Animations, Config, OpenStyle};
use crate::hotkey::Hotkeys;
use crate::icons::IconCache;
use crate::providers::{self, AfterActivate, IconSource, Provider, ResultItem, SearchContext};
use crate::ranking::{Fuzzy, Usage};
use crate::tray::{Tray, TrayCommand};
use crate::ui::anim::{self, Follow};
use crate::ui::{glyphs, reveal};
use crate::ui::style::{self, mix, Palette};
use crate::{brand, ipc, shell, suite_sync, window, winprefs};

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hidden,
    Opening { start: f64 },
    Open,
    Closing { start: f64 },
}

pub struct LaunchApp {
    config: Config,
    query: String,
    results: Vec<ResultItem>,
    selected: usize,
    providers: Vec<Box<dyn Provider>>,
    fuzzy: Fuzzy,
    usage: Usage,
    icons: IconCache,

    themes: Vec<Theme>,
    themes_stamp: (usize, Option<std::time::SystemTime>),
    palette: Palette,
    /// Glass look is in use (see `window::apply_glass`).
    glass: bool,
    /// Windows' blur is currently switched on behind the bar. It stays off
    /// while the bar animates in/out, so no frosted rectangle shows behind it.
    backdrop_on: bool,
    /// When the blur came on; the bar "frosts" from solid to glass from here.
    frost_since: f64,
    /// While closing: one solid frame has been drawn, so the blur can go.
    close_solid_drawn: bool,
    reduced_motion: bool,

    phase: Phase,
    /// Draw one fully transparent frame, then hide (so reopening never flashes old content).
    hide_next_frame: bool,
    /// A short confirmation ("Copied 42") and when it appeared; the bar closes after it.
    toast: Option<(String, f64)>,
    /// Put the text cursor at the end of the search box next frame.
    cursor_to_end: bool,
    /// A dangerous result waiting for a second Enter: (result id, when asked).
    confirming: Option<(String, f64)>,
    /// Launch bloom: where it starts and when.
    bloom: Option<(egui::Pos2, f64)>,
    /// When the current results started cascading in (None = not cascading).
    cascade_since: Option<f64>,
    /// Centre of the highlighted row's icon (last frame).
    selected_icon: egui::Pos2,
    panel_height: Follow,
    selection_y: Follow,
    window_size: egui::Vec2,
    was_focused: bool,
    frame_count: u64,
    opened_once: bool,
    show_on_start: bool,

    tray: Option<Tray>,
    hotkeys: Option<Hotkeys>,
    brand_icon: egui::TextureHandle,
}

impl LaunchApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, show_on_start: bool) -> Self {
        let ctx = cc.egui_ctx.clone();

        if let Ok(handle) = cc.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                window::set_hwnd(h.hwnd.get());
            }
        }
        // egui turns on winit's "undecorated shadow" for borderless windows, which
        // shifts the content down 1 px and leaves a light line along the top edge.
        // We draw our own shadow (or Windows does, with blur on), so switch it off.
        if let Some(w) = cc.winit_window() {
            use winit::platform::windows::WindowExtWindows;
            w.set_undecorated_shadow(false);
        }
        style::install_fonts(&ctx);

        // The Motion suite's shared look (e.g. set in MotionHub), if following it.
        let mut config = config;
        suite_sync::adopt_at_start(&mut config);
        suite_sync::watch(&ctx);

        let (themes, problems) = motion_theme::load_themes();
        let theme = motion_theme::find(&themes, &config.theme).clone();
        let palette = Palette::from_theme(&theme);
        palette.apply_to(&ctx);
        let glass = window::apply_glass(wants_glass(&theme), theme.is_dark());
        let reduced_motion = config.reduced_motion();

        let hotkeys = Hotkeys::new(&ctx).map(|mut h| {
            h.set_or_warn(&config.hotkey);
            h
        });
        ipc::listen(&ctx);
        let brand_icon = ctx.load_texture(
            "brand",
            egui::ColorImage::from_rgba_unmultiplied([64, 64], &brand::icon_rgba(64)),
            egui::TextureOptions::LINEAR,
        );
        let theme_names: Vec<(String, String)> = themes.iter().map(|t| (t.id.clone(), t.name.clone())).collect();
        let tray = Tray::create(&ctx, &config.hotkey, &theme_names, &theme.id, reduced_motion);

        if !problems.is_empty() {
            window::warn(
                "MotionLaunch",
                &format!("Some theme files couldn't be loaded and were skipped:\n\n{}", problems.join("\n")),
            );
        }
        if !show_on_start {
            window::trim_memory_later();
        }

        Self {
            providers: providers::all(&ctx, &config),
            toast: None,
            cursor_to_end: false,
            confirming: None,
            bloom: None,
            cascade_since: None,
            selected_icon: egui::Pos2::ZERO,
            icons: IconCache::new(&ctx),
            config,
            query: String::new(),
            results: Vec::new(),
            selected: 0,
            fuzzy: Fuzzy::new(),
            usage: Usage::load(),
            themes,
            themes_stamp: themes_stamp(),
            palette,
            glass,
            backdrop_on: false,
            frost_since: 0.0,
            close_solid_drawn: false,
            reduced_motion,
            phase: Phase::Hidden,
            hide_next_frame: false,
            panel_height: Follow::default(),
            selection_y: Follow::default(),
            window_size: egui::Vec2::ZERO,
            was_focused: false,
            frame_count: 0,
            opened_once: false,
            show_on_start,
            tray,
            hotkeys,
            brand_icon,
        }
    }

    /// Settings saved a new config: apply whatever changed, without a restart.
    fn apply_new_config(&mut self, ctx: &egui::Context) {
        let mut new = Config::load();
        if new == self.config {
            return;
        }
        // Following the suite just switched on: take its look now. Otherwise a
        // theme/motion change made in Settings is shared with the other apps.
        if new.follow_suite && !self.config.follow_suite {
            let ids: Vec<String> = self.themes.iter().map(|t| t.id.clone()).collect();
            suite_sync::follow(&mut new, &ids);
        } else if new.theme != self.config.theme || new.animations != self.config.animations {
            suite_sync::share(&new);
        }
        let old = std::mem::replace(&mut self.config, new);
        if old.hotkey != self.config.hotkey {
            if let Some(h) = &mut self.hotkeys {
                match h.set(&self.config.hotkey) {
                    Ok(()) => {
                        if let Some(tray) = &self.tray {
                            tray.show_hotkey(&self.config.hotkey);
                        }
                    }
                    Err(e) => {
                        // Settings checks first, so this is rare; keep the old shortcut.
                        let _ = h.set(&old.hotkey);
                        self.config.hotkey = old.hotkey.clone();
                        window::warn("MotionLaunch", &e);
                    }
                }
            }
        }
        self.refresh_appearance(ctx, true);
        for p in &mut self.providers {
            p.on_config(&self.config);
        }
        if let Some(tray) = &self.tray {
            tray.show_theme(&self.theme().id.clone());
            tray.show_reduced_motion(self.reduced_motion);
        }
        if !self.query.is_empty() {
            self.refresh();
        }
    }

    fn theme(&self) -> &Theme {
        motion_theme::find(&self.themes, &self.config.theme)
    }

    /// Re-reads things that can change while we're hidden: the Windows
    /// transparency/animation settings and edits to theme files.
    fn refresh_appearance(&mut self, ctx: &egui::Context, force: bool) {
        // Only reload/restyle when something actually changed: restyling egui
        // costs more than the whole rest of opening the bar.
        let stamp = themes_stamp();
        if force || stamp != self.themes_stamp {
            self.themes_stamp = stamp;
            let (themes, _) = motion_theme::load_themes();
            self.themes = themes;
            let theme = self.theme().clone();
            self.palette = Palette::from_theme(&theme);
            self.palette.apply_to(ctx);
            self.glass = window::apply_glass(wants_glass(&theme), theme.is_dark());
            self.backdrop_on = false; // comes back on (with a frost) once the bar is settled
        } else {
            let theme = self.theme();
            let want = wants_glass(theme);
            if want != self.glass {
                let dark = theme.is_dark();
                self.glass = window::apply_glass(want, dark);
                self.backdrop_on = false;
            }
        }
        self.reduced_motion = self.config.reduced_motion();
    }

    fn margin(&self) -> f32 {
        if self.glass {
            0.0
        } else {
            style::SHADOW_MARGIN
        }
    }

    fn on_open(&mut self, ctx: &egui::Context, now: f64) {
        self.opened_once = true;
        self.hide_next_frame = false;
        self.toast = None;
        self.confirming = None;
        self.bloom = None;
        self.cascade_since = None;
        self.query.clear();
        self.results.clear();
        self.selected = 0;
        self.refresh_appearance(ctx, false);
        if self.backdrop_on {
            window::set_backdrop(false, self.palette.dark);
            self.backdrop_on = false;
        }
        self.panel_height.snap(style::SEARCH_HEIGHT);
        self.phase = if self.reduced_motion { Phase::Open } else { Phase::Opening { start: now } };
        for p in &mut self.providers {
            p.on_show();
        }
    }

    fn begin_close(&mut self, ctx: &egui::Context, now: f64) {
        if matches!(self.phase, Phase::Opening { .. } | Phase::Open) {
            // Reduced motion: a start time in the past makes the close finish immediately.
            let start = if self.reduced_motion { now - anim::CLOSE_SECS } else { now };
            self.phase = Phase::Closing { start };
            self.close_solid_drawn = false;
            ctx.request_repaint();
        }
    }

    fn finish_close(&mut self, ctx: &egui::Context) {
        self.toast = None;
        self.confirming = None;
        self.query.clear();
        self.results.clear();
        self.selected = 0;
        self.phase = Phase::Hidden;
        self.hide_next_frame = true;
        ctx.request_repaint();
    }

    /// Re-runs every provider for the current text and ranks the results.
    fn refresh(&mut self) {
        self.results.clear();
        self.selected = 0;
        self.confirming = None; // typing always cancels a pending "are you sure?"
        let query = self.query.trim();
        if query.is_empty() {
            return;
        }
        let started = std::time::Instant::now();
        let pattern = Fuzzy::pattern(query);
        let query_lower = query.to_lowercase();
        let mut cx = SearchContext {
            query,
            pattern: &pattern,
            fuzzy: &mut self.fuzzy,
        };
        for (index, provider) in self.providers.iter_mut().enumerate() {
            let start = self.results.len();
            provider.search(&mut cx, &mut self.results);
            for item in &mut self.results[start..] {
                item.provider = index;
                let title = item.title.to_lowercase();
                let mut score = item.score;
                if title.starts_with(&query_lower) {
                    score *= 1.4; // "st" -> Steam before Bambu Studio
                } else if title.split_whitespace().any(|w| w.starts_with(&query_lower)) {
                    score *= 1.15;
                }
                // Gentle tie-break towards shorter names.
                score -= title.len() as f32 * 0.05;
                item.score = self.usage.boost(&item.id, &query_lower, score);
            }
        }
        self.results.sort_by(|a, b| b.score.total_cmp(&a.score));
        // Fallbacks ("Search the web for …") always keep their place at the bottom.
        let (mut fallbacks, rest): (Vec<_>, Vec<_>) = self.results.drain(..).partition(|r| r.fallback);
        let max = self.config.max_results.max(1);
        fallbacks.truncate(max);
        self.results = rest;
        self.results.truncate(max - fallbacks.len());
        self.results.extend(fallbacks);
        window::debug_log(&format!(
            "search \"{}\": {:.2} ms",
            self.query.trim(),
            started.elapsed().as_secs_f64() * 1000.0
        ));
    }

    fn activate(&mut self, index: usize, ctx: &egui::Context, now: f64) {
        let Some(item) = self.results.get(index).cloned() else { return };
        // Dangerous results ask first; only a second Enter on the same result does it.
        if item.confirm.is_some() && self.confirming.as_ref().is_none_or(|(id, _)| *id != item.id) {
            self.confirming = Some((item.id.clone(), now));
            ctx.request_repaint();
            return;
        }
        self.confirming = None;
        self.usage.record(&item.id, &self.query);
        let after = self.providers[item.provider].activate(&item);
        self.handle_after(after, ctx, now);
    }

    /// Ctrl+Enter: the result's second action, e.g. "show in folder" for files.
    fn activate_alt(&mut self, index: usize, ctx: &egui::Context, now: f64) {
        let Some(item) = self.results.get(index).cloned() else { return };
        if let Some(after) = self.providers[item.provider].activate_alt(&item) {
            self.confirming = None;
            self.usage.record(&item.id, &self.query);
            self.handle_after(after, ctx, now);
        }
    }

    fn handle_after(&mut self, after: AfterActivate, ctx: &egui::Context, now: f64) {
        match after {
            AfterActivate::Hide => {
                // A soft accent bloom spreads from what you launched as the bar closes.
                if !self.reduced_motion {
                    self.bloom = Some((self.selected_icon, now));
                }
                self.begin_close(ctx, now);
            }
            AfterActivate::KeepOpen => {}
            AfterActivate::SetQuery(text) => {
                self.query = text;
                self.cursor_to_end = true;
                self.refresh();
            }
            AfterActivate::Confirm(message) => {
                self.toast = Some((message, now));
                ctx.request_repaint();
            }
        }
    }

    fn target_panel_height(&self) -> f32 {
        if self.query.trim().is_empty() {
            style::SEARCH_HEIGHT
        } else if self.results.is_empty() {
            style::SEARCH_HEIGHT + 1.0 + 44.0
        } else {
            style::SEARCH_HEIGHT + 1.0 + style::LIST_PADDING * 2.0 + self.results.len() as f32 * style::ROW_HEIGHT
        }
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        let mut commands = Vec::new();
        if let Some(tray) = &self.tray {
            while let Some(cmd) = tray.next_command() {
                commands.push(cmd);
            }
        }
        for cmd in commands {
            match cmd {
                TrayCommand::SetTheme(id) => {
                    self.config.theme = id;
                    self.config.save();
                    suite_sync::share(&self.config);
                    self.refresh_appearance(ctx, true);
                }
                TrayCommand::ToggleReducedMotion => {
                    let reduce = !self.reduced_motion;
                    self.config.animations = if reduce { Animations::Reduced } else { Animations::Full };
                    self.config.save();
                    suite_sync::share(&self.config);
                    self.reduced_motion = reduce;
                }
                TrayCommand::OpenThemesFolder => {
                    let dir = motion_theme::ensure_themes_dir();
                    shell::open(dir.display().to_string());
                }
            }
            if let Some(tray) = &self.tray {
                tray.show_theme(&self.theme().id.clone());
                tray.show_reduced_motion(self.reduced_motion);
            }
        }
    }
}

/// 0..1: how far the row at `index` has turned into its red "are you sure?" state.
fn confirm_amount(confirming: &Option<(String, f64)>, results: &[ResultItem], index: usize, now: f64, reduced: bool) -> f32 {
    let Some((id, since)) = confirming else { return 0.0 };
    if results.get(index).is_none_or(|r| &r.id != id) {
        return 0.0;
    }
    if reduced {
        1.0
    } else {
        anim::ease_out_cubic(((now - since) / 0.2) as f32)
    }
}

/// Changes whenever a file in the shared themes folder is added, removed or edited.
fn themes_stamp() -> (usize, Option<std::time::SystemTime>) {
    let Ok(entries) = std::fs::read_dir(motion_theme::themes_dir()) else {
        return (0, None);
    };
    let mut count = 0;
    let mut newest = None;
    for entry in entries.flatten() {
        count += 1;
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        newest = newest.max(modified);
    }
    (count, newest)
}

/// Blur only when Windows' transparency effects are on and the theme isn't fully solid.
fn wants_glass(theme: &Theme) -> bool {
    theme.style.glass_opacity < 0.999 && winprefs::transparency_enabled()
}


impl eframe::App for LaunchApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.show_on_start {
            self.show_on_start = false;
            window::show(ctx);
        }
        self.handle_tray(ctx);
        if ipc::take_config_changed() {
            self.apply_new_config(ctx);
        }
        // Another Motion app changed the suite's look: follow it.
        if suite_sync::take_changed() {
            let ids: Vec<String> = self.themes.iter().map(|t| t.id.clone()).collect();
            if suite_sync::follow(&mut self.config, &ids) {
                self.refresh_appearance(ctx, true);
                if let Some(tray) = &self.tray {
                    tray.show_theme(&self.theme().id.clone());
                    tray.show_reduced_motion(self.reduced_motion);
                }
            }
        }
        if window::take_hide_request() {
            let now = ctx.input(|i| i.time);
            self.begin_close(ctx, now);
        }
        // Background indexing finished: re-run the search so new apps appear.
        let mut updated = false;
        for p in &mut self.providers {
            updated |= p.take_updated();
        }
        if updated && !self.query.is_empty() {
            // Background news (new index, track changed): refresh but keep your place.
            let selected_id = self.results.get(self.selected).map(|r| r.id.clone());
            self.refresh();
            if let Some(i) = selected_id.and_then(|id| self.results.iter().position(|r| r.id == id)) {
                self.selected = i;
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let (now, dt) = ctx.input(|i| (i.time, i.stable_dt.clamp(0.0, 0.05)));
        self.icons.poll(&ctx);

        // eframe makes the window visible after the first frame. If we're
        // meant to be hidden (started in the background), undo that.
        self.frame_count += 1;
        if self.frame_count == 1 {
            ctx.request_repaint();
        } else if self.frame_count == 2 && !self.opened_once {
            window::hide_now();
            return;
        }

        if self.hide_next_frame {
            self.hide_next_frame = false;
            window::hide_now();
            self.was_focused = false;
            return;
        }

        // ---- open / close bookkeeping
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(false);
        let gained_focus = focused && !self.was_focused;
        let lost_focus = !focused && self.was_focused;
        self.was_focused = focused;

        if window::take_open_request() || (gained_focus && self.phase == Phase::Hidden) {
            self.on_open(&ctx, now);
        }
        if lost_focus {
            self.begin_close(&ctx, now); // clicked somewhere else
        }

        // ---- animation state for this frame
        let open_style = self.config.open_style;
        let mut reveal: Option<f32> = None; // Wave/Ripple progress while opening
        let (alpha, scale, drop) = match self.phase {
            Phase::Hidden => {
                // Nothing to show (e.g. the empty frame before hiding).
                return;
            }
            Phase::Opening { start } => {
                let secs = if open_style == OpenStyle::Grow { anim::OPEN_SECS } else { anim::REVEAL_SECS };
                let t = ((now - start) / secs) as f32;
                if t >= 1.0 {
                    self.phase = Phase::Open;
                }
                ctx.request_repaint();
                if open_style == OpenStyle::Grow {
                    (
                        anim::ease_out_cubic(t * 1.4),
                        0.94 + 0.06 * anim::ease_out_back(t),
                        -12.0 * (1.0 - anim::ease_out_cubic(t)),
                    )
                } else {
                    reveal = Some(anim::ease_out_cubic(t.min(1.0)));
                    (1.0, 1.0, 0.0)
                }
            }
            Phase::Open => (1.0, 1.0, 0.0),
            Phase::Closing { start } => {
                // Launching something: let the bloom spread before the bar fades.
                let secs = if self.bloom.is_some() { anim::BLOOM_SECS } else { anim::CLOSE_SECS };
                let t = ((now - start) / secs) as f32;
                if t >= 1.0 {
                    self.finish_close(&ctx);
                    return;
                }
                ctx.request_repaint();
                let e = if self.bloom.is_some() { anim::ease_in_cubic(((t - 0.35) / 0.65).max(0.0)) } else { anim::ease_in_cubic(t) };
                (1.0 - e, 1.0 - 0.035 * e, -6.0 * e)
            }
        };
        // A confirmation ("Copied 42") shows briefly, then the bar closes by itself.
        let toast_age = self.toast.as_ref().map(|(_, start)| (now - start) as f32);
        if let Some(age) = toast_age {
            let hold = if self.reduced_motion { 0.5 } else { 0.75 };
            if age > hold {
                self.begin_close(&ctx, now);
            } else {
                ctx.request_repaint();
            }
        }
        let interactive = matches!(self.phase, Phase::Opening { .. } | Phase::Open) && self.toast.is_none();

        // ---- glass: the blur only exists while the bar is settled
        if self.glass {
            let dark = self.palette.dark;
            match self.phase {
                Phase::Open if !self.backdrop_on => {
                    window::set_backdrop(true, dark);
                    self.backdrop_on = true;
                    self.frost_since = now;
                }
                Phase::Closing { .. } if self.backdrop_on => {
                    // Draw one solid frame over the blur first, then remove it,
                    // so the switch is invisible; then the bar fades out alone.
                    if self.close_solid_drawn {
                        window::set_backdrop(false, dark);
                        self.backdrop_on = false;
                    } else {
                        self.close_solid_drawn = true;
                    }
                }
                _ => {}
            }
        }

        // ---- keyboard (read before the text box so it doesn't eat the keys)
        if interactive {
            let (down, up, ctrl_enter, enter, esc) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowDown) | i.consume_key(Modifiers::NONE, Key::Tab),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp) | i.consume_key(Modifiers::SHIFT, Key::Tab),
                    i.consume_key(Modifiers::CTRL, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if ctrl_enter && !self.results.is_empty() {
                self.activate_alt(self.selected, &ctx, now);
            }
            if esc {
                if self.confirming.is_some() {
                    self.confirming = None; // Esc backs out of "are you sure?" first
                } else {
                    self.begin_close(&ctx, now);
                }
            }
            if !self.results.is_empty() {
                let n = self.results.len();
                if down {
                    self.selected = (self.selected + 1) % n;
                    self.confirming = None;
                }
                if up {
                    self.selected = (self.selected + n - 1) % n;
                    self.confirming = None;
                }
            }
            if enter && !self.results.is_empty() {
                self.activate(self.selected, &ctx, now);
            }
        }

        // ---- size: the panel glides to its new height
        let margin = self.margin();
        let target_h = self.target_panel_height();
        let reduced = self.reduced_motion;
        let height_moving = self.panel_height.update(target_h, dt, reduced);
        if height_moving {
            ctx.request_repaint();
        }
        let window_h = if self.glass {
            // With blur the window *is* the panel, so it resizes every frame.
            self.panel_height.value.round()
        } else {
            // Solid: grow the (invisible) window at once, shrink it once the panel has finished.
            let needed = target_h.max(self.panel_height.value) + margin * 2.0;
            if needed > self.window_size.y + 0.5 || (!height_moving && self.window_size.y > needed + 0.5) {
                needed
            } else {
                self.window_size.y
            }
        };
        let wanted = vec2(style::PANEL_WIDTH + margin * 2.0, window_h);
        if (wanted - self.window_size).length() > 0.5 {
            self.window_size = wanted;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(wanted));
        }

        // ---- open/close motion: scale around the top centre, fade, drift down.
        // In glass mode the window is exactly the bar's size (no spare room),
        // so grow from the centre and never overshoot, to avoid clipped edges.
        let (pivot, scale, drop) = if self.glass {
            (pos2(style::PANEL_WIDTH / 2.0, self.panel_height.value / 2.0), scale.min(1.0), 0.0)
        } else {
            (pos2(margin + style::PANEL_WIDTH / 2.0, margin), scale, drop)
        };
        let translation = pivot.to_vec2() * (1.0 - scale) + vec2(0.0, drop);
        ctx.set_transform_layer(ui.layer_id(), TSTransform::new(translation, scale));
        ui.set_opacity(alpha.clamp(0.0, 1.0));

        let pal = self.palette.clone();
        let bg_painter = ui.painter().clone();
        let panel = Rect::from_min_size(pos2(margin, margin), vec2(style::PANEL_WIDTH, self.panel_height.value));
        // With blur on, Windows rounds the corners (about 8 px), so match it.
        let radius = if self.glass { 8.0 } else { pal.radius };
        let corner = CornerRadius::same(radius as u8);

        // ---- panel
        if !self.glass {
            let shadow = Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: pal.shadow.gamma_multiply(reveal.unwrap_or(1.0)),
            };
            bg_painter.add(shadow.as_shape(panel, corner));
        }
        // Solid while animating; once the blur is on, frost from solid to glass.
        let fill = if self.glass && self.backdrop_on && matches!(self.phase, Phase::Open) {
            let t = if reduced { 1.0 } else { anim::ease_out_cubic(((now - self.frost_since) / 0.3) as f32) };
            if t < 1.0 {
                ctx.request_repaint();
            }
            mix(pal.background, pal.glass, t)
        } else {
            pal.background
        };
        // Wave / Ripple: the background is revealed by the effect, and the
        // content is only drawn where the bar already is.
        let direction = self.config.open_direction;
        let mut reveal_area = panel;
        match reveal {
            Some(t) if open_style == OpenStyle::Wave => {
                // Content only where the wave has already passed.
                reveal_area = reveal::draw_wave(&bg_painter, panel, radius, fill, pal.accent, t, now as f32, direction);
                ui.set_clip_rect(ui.clip_rect().intersect(reveal_area));
            }
            Some(t) => {
                let centre = reveal::ripple_centre(panel, style::SEARCH_HEIGHT, direction);
                reveal::draw_ripple(&bg_painter, panel, radius, fill, pal.accent, centre, t);
                // Content appears only inside the spreading oval, fading in as it grows.
                reveal_area = reveal::ripple_content_clip(panel, radius, centre, t);
                ui.set_clip_rect(ui.clip_rect().intersect(reveal_area));
                ui.multiply_opacity(((t - 0.2) / 0.5).clamp(0.0, 1.0));
            }
            None => {
                bg_painter.rect_filled(panel, corner, fill);
                bg_painter.rect_stroke(panel, corner, Stroke::new(1.0, pal.border), StrokeKind::Inside);
            }
        }
        let painter = ui.painter().clone();

        // ---- search row
        let search_rect = Rect::from_min_size(panel.min, vec2(panel.width(), style::SEARCH_HEIGHT));
        draw_search_glyph(&painter, pos2(search_rect.left() + 28.0, search_rect.center().y), pal.muted);

        let text_rect = Rect::from_min_max(
            pos2(search_rect.left() + 52.0, search_rect.top()),
            pos2(search_rect.right() - 20.0, search_rect.bottom()),
        );
        let edit = egui::TextEdit::singleline(&mut self.query)
            .id(Id::unique("search"))
            .interactive(self.toast.is_none())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(style::regular(21.0))
            .text_color(pal.text)
            .hint_text(
                egui::RichText::new("Search apps, do a sum, or search the web…")
                    .color(pal.faint)
                    .font(style::regular(21.0)),
            )
            .desired_width(text_rect.width())
            .align(Align2::LEFT_CENTER);
        let search_id = Id::unique("search");
        let response = ui.put(text_rect, edit);
        if interactive && !response.has_focus() {
            response.request_focus();
        }
        if self.cursor_to_end {
            self.cursor_to_end = false;
            if let Some(mut state) = egui::TextEdit::load_state(&ctx, search_id) {
                let end = egui::text::CCursor::new(self.query.chars().count());
                state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::one(end)));
                state.store(&ctx, search_id);
            }
        }

        // ---- confirmation pill, sliding in on the right of the search row
        if let (Some((message, _)), Some(age)) = (&self.toast, toast_age) {
            let t = if self.reduced_motion { 1.0 } else { anim::ease_out_back((age / 0.22).min(1.0)) };
            let font = style::semibold(13.5);
            let width = ctx.fonts_mut(|f| f.layout_no_wrap(message.clone(), font.clone(), pal.on_accent).size().x) + 46.0;
            let pill = Rect::from_min_size(
                pos2(search_rect.right() - 16.0 - width + (1.0 - t) * 18.0, search_rect.center().y - 16.0),
                vec2(width, 32.0),
            );
            let fade = t.clamp(0.0, 1.0);
            painter.rect_filled(pill, CornerRadius::same(16), pal.accent.gamma_multiply(fade));
            glyphs::tick(&painter, pos2(pill.left() + 18.0, pill.center().y), 12.0, pal.on_accent.gamma_multiply(fade));
            painter.text(
                pos2(pill.left() + 32.0, pill.center().y),
                Align2::LEFT_CENTER,
                message,
                font,
                pal.on_accent.gamma_multiply(fade),
            );
        }
        if response.changed() {
            let had_results = !self.results.is_empty();
            self.refresh();
            if !had_results {
                self.selection_y = Follow::default(); // appear in place, don't slide in
                if !self.results.is_empty() && !reduced {
                    self.cascade_since = Some(now); // rows ripple in, top to bottom
                }
            }
        }

        // ---- results (clipped to the panel while it grows/shrinks)
        if !self.query.trim().is_empty() {
            let list = painter.with_clip_rect(panel.shrink(1.0));
            list.hline(panel.x_range(), search_rect.bottom() + 0.5, Stroke::new(1.0, pal.border));

            if self.results.is_empty() {
                list.text(
                    pos2(panel.left() + 24.0, search_rect.bottom() + 23.0),
                    Align2::LEFT_CENTER,
                    "No matching apps",
                    style::regular(14.0),
                    pal.faint,
                );
            }

            let rows_top = search_rect.bottom() + 1.0 + style::LIST_PADDING;
            let row_x = panel.left() + 6.0;
            let row_w = panel.width() - 12.0;

            // The selection highlight glides between rows.
            if !self.results.is_empty() {
                let target_y = rows_top + self.selected as f32 * style::ROW_HEIGHT;
                if self.selection_y.update(target_y, dt, reduced) {
                    ctx.request_repaint();
                }
                let pill = Rect::from_min_size(pos2(row_x, self.selection_y.value), vec2(row_w, style::ROW_HEIGHT));
                let pill_corner = CornerRadius::same((radius - 4.0).max(4.0) as u8);
                // Fades to red while a dangerous command waits for a second Enter.
                let danger = confirm_amount(&self.confirming, &self.results, self.selected, now, reduced);
                if danger > 0.0 && danger < 1.0 {
                    ctx.request_repaint();
                }
                let danger_fill = pal.danger.gamma_multiply(if pal.bold_selection { 1.0 } else { 0.26 });
                list.rect_filled(pill, pill_corner, mix(pal.selection, danger_fill, danger));
                if danger > 0.0 {
                    // A soft breathing outline so it's obvious the bar is waiting for you.
                    let breathe = 0.55 + 0.45 * ((now as f32) * 4.0).sin().abs();
                    list.rect_stroke(
                        pill,
                        pill_corner,
                        Stroke::new(1.5, pal.danger.gamma_multiply(danger * breathe)),
                        StrokeKind::Inside,
                    );
                    ctx.request_repaint();
                }
                if !pal.bold_selection {
                    let bar = Rect::from_center_size(pos2(pill.left() + 3.0, pill.center().y), vec2(3.0, 20.0));
                    list.rect_filled(bar, CornerRadius::same(2), mix(pal.accent, pal.danger, danger));
                }
            }

            let mouse_moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            let icon_px = ((style::ICON_SIZE * ctx.pixels_per_point()).round() as u32).clamp(16, 128);
            let mut clicked = None;

            for i in 0..self.results.len() {
                let row = Rect::from_min_size(
                    pos2(row_x, rows_top + i as f32 * style::ROW_HEIGHT),
                    vec2(row_w, style::ROW_HEIGHT),
                );
                if row.top() > panel.bottom() {
                    break; // not revealed yet
                }
                if interactive {
                    let resp = ui.interact(row, Id::unique(("row", i)), Sense::click());
                    if resp.hovered() && mouse_moved && self.selected != i {
                        self.selected = i;
                        self.confirming = None;
                    }
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }

                // How much the highlight covers this row (0..1): colours blend as it slides.
                let cover = (1.0 - (row.top() - self.selection_y.value).abs() / style::ROW_HEIGHT).clamp(0.0, 1.0);
                let item = &self.results[i];

                // Cascade: when results first appear, rows ripple in one after
                // another (fade + gentle rise), like a wave rolling down the list.
                let (row, list) = match self.cascade_since {
                    Some(since) => {
                        let u = anim::ease_out_cubic(((now - since) as f32 - i as f32 * 0.035) / 0.26);
                        if u < 1.0 {
                            ctx.request_repaint();
                        }
                        let mut p = list.clone();
                        p.multiply_opacity(u.clamp(0.0, 1.0));
                        (row.translate(vec2(0.0, (1.0 - u) * 12.0)), p)
                    }
                    None => (row, list.clone()),
                };

                let icon_rect = Rect::from_center_size(
                    pos2(row.left() + 16.0 + style::ICON_SIZE / 2.0, row.center().y),
                    vec2(style::ICON_SIZE, style::ICON_SIZE),
                );
                if i == self.selected {
                    self.selected_icon = icon_rect.center(); // where a launch bloom starts
                }
                let tex = match &item.icon {
                    IconSource::Shell(key) => self.icons.get(key, icon_px).map(|t| t.id()),
                    IconSource::Brand => Some(self.brand_icon.id()),
                    IconSource::Image { key, image } => Some(self.icons.image(&ctx, key, image)),
                    IconSource::Glyph(_) | IconSource::None => None,
                };
                match (tex, &item.icon) {
                    // Album art: rounded corners and a faint outline, like a little record sleeve.
                    (Some(id), IconSource::Image { .. }) => {
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        list.add(egui::epaint::RectShape::filled(icon_rect, CornerRadius::same(6), Color32::WHITE).with_texture(id, uv));
                        list.rect_stroke(icon_rect, CornerRadius::same(6), Stroke::new(1.0, pal.border), StrokeKind::Inside);
                    }
                    (Some(id), _) => {
                        list.image(id, icon_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    (None, IconSource::Glyph(glyph)) => {
                        // On a bold highlight (Ember) the accent would vanish, so use the row text colour.
                        let fg = if pal.bold_selection { mix(pal.accent, pal.selection_text, cover) } else { pal.accent };
                        let red = if i == self.selected {
                            confirm_amount(&self.confirming, &self.results, i, now, reduced)
                        } else {
                            0.0
                        };
                        let fg = if pal.bold_selection { fg } else { mix(fg, pal.danger, red) };
                        let tile = mix(pal.surface, fg, 0.16);
                        glyphs::draw(&list, icon_rect, *glyph, fg, tile);
                    }
                    (None, _) => {
                        list.rect_filled(icon_rect.shrink(3.0), CornerRadius::same(7), pal.surface);
                    }
                }

                let text_left = icon_rect.right() + 14.0;
                let max_text = row.right() - 120.0 - text_left;
                let asking = i == self.selected && confirm_amount(&self.confirming, &self.results, i, now, true) > 0.0;
                let (title, subtitle) = match (&item.confirm, asking) {
                    (Some(question), true) => (question.as_str(), "Press Enter again to confirm, or Esc to cancel"),
                    _ => (item.title.as_str(), item.subtitle.as_str()),
                };
                let title_color = if asking && !pal.bold_selection {
                    mix(pal.selection_text, pal.danger, 0.35)
                } else {
                    mix(pal.text, pal.selection_text, cover)
                };
                list.text(
                    pos2(text_left, row.center().y - 9.0),
                    Align2::LEFT_CENTER,
                    ellipsize(title, max_text, 15.0),
                    style::semibold(15.0),
                    title_color,
                );
                list.text(
                    pos2(text_left, row.center().y + 10.0),
                    Align2::LEFT_CENTER,
                    ellipsize(subtitle, max_text, 12.5),
                    style::regular(12.5),
                    mix(pal.muted, pal.selection_muted, cover),
                );

                // Right side: the kind label fades out, then the "Open  Enter" hint fades in
                // (never both at once, so they don't overlap mid-slide).
                let kind_alpha = (1.0 - cover * 2.0).clamp(0.0, 1.0);
                let hint_alpha = (cover * 2.0 - 1.0).clamp(0.0, 1.0);
                if kind_alpha > 0.0 {
                    list.text(
                        pos2(row.right() - 14.0, row.center().y),
                        Align2::RIGHT_CENTER,
                        item.kind,
                        style::regular(12.5),
                        pal.faint.gamma_multiply(kind_alpha),
                    );
                }
                if hint_alpha > 0.0 {
                    let cover = hint_alpha;
                    let key_rect =
                        Rect::from_min_size(pos2(row.right() - 52.0, row.center().y - 11.0), vec2(38.0, 22.0));
                    list.rect_filled(key_rect, CornerRadius::same(6), pal.selection_text.gamma_multiply(0.14 * cover));
                    list.text(
                        key_rect.center(),
                        Align2::CENTER_CENTER,
                        "Enter",
                        style::regular(11.5),
                        pal.selection_muted.gamma_multiply(cover),
                    );
                    let (label, label_color) = if asking {
                        ("Confirm", if pal.bold_selection { pal.selection_text } else { pal.danger })
                    } else {
                        (item.action_label, pal.selection_text)
                    };
                    list.text(
                        pos2(key_rect.left() - 8.0, row.center().y),
                        Align2::RIGHT_CENTER,
                        label,
                        if asking { style::semibold(13.0) } else { style::regular(13.0) },
                        label_color.gamma_multiply(cover),
                    );
                }
            }
            if let Some(i) = clicked {
                self.selected = i;
                self.activate(i, &ctx, now);
            }
            // The cascade is over once the last row has arrived.
            if let Some(since) = self.cascade_since {
                if (now - since) as f32 > self.results.len() as f32 * 0.035 + 0.3 {
                    self.cascade_since = None;
                }
            }
        }

        // ---- finishing touches drawn over the content
        if reveal.is_some() {
            reveal::draw_content_fade(&bg_painter, panel, reveal_area, fill);
        }
        if let (Some((centre, start)), Phase::Closing { .. }) = (self.bloom, self.phase) {
            reveal::draw_bloom(&bg_painter, panel, centre, ((now - start) / anim::BLOOM_SECS) as f32, pal.accent);
        }

        window::log_show_time();
    }
}

fn draw_search_glyph(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let c = center + vec2(-2.0, -2.0);
    painter.circle_stroke(c, 7.0, Stroke::new(2.0, color));
    painter.line_segment([c + vec2(5.2, 5.2), c + vec2(10.0, 10.0)], Stroke::new(2.2, color));
}

/// Rough ellipsis so long names don't run into the right-hand label.
fn ellipsize(text: &str, max_width: f32, font_size: f32) -> String {
    let max_chars = (max_width / (font_size * 0.52)).max(4.0) as usize;
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}
