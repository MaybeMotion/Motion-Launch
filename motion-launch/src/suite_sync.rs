//! Keeping MotionLaunch's look in step with the rest of the Motion suite,
//! through `%APPDATA%\Motion\suite.toml` (see motion_theme::suite).
//!
//! With "Follow the Motion suite theme" on (`follow_suite`, the default):
//! * the theme and animation setting in suite.toml are used, at start-up and
//!   live whenever another app (e.g. MotionHub) changes them;
//! * a theme or motion change made in MotionLaunch is written back, so the
//!   other apps follow it too.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use motion_theme::suite::{self, Suite};

use crate::config::{Animations, Config};

static CHANGED: AtomicBool = AtomicBool::new(false);

/// Watches suite.toml on a background thread (a cheap modified-time check
/// every 1.5 s) and wakes the UI when it changes.
pub fn watch(ctx: &egui::Context) {
    let ctx = ctx.clone();
    suite::watch(move |_| {
        CHANGED.store(true, Ordering::SeqCst);
        ctx.request_repaint();
    });
}

/// True once after suite.toml changed.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::SeqCst)
}

/// Live: another app changed the suite's look. Returns true if the config changed (and was saved).
pub fn follow(cfg: &mut Config, theme_ids: &[String]) -> bool {
    if !cfg.follow_suite {
        return false;
    }
    let Some(s) = suite::load() else { return false };
    let changed = apply(cfg, &s, theme_ids);
    if changed {
        cfg.save();
    }
    changed
}

fn animations_word(a: Animations) -> &'static str {
    match a {
        Animations::Auto => "auto",
        Animations::Full => "full",
        Animations::Reduced => "reduced",
    }
}

/// Copies the suite's theme/animations into `cfg`. Returns true if anything changed.
/// Unknown theme ids (a theme this PC doesn't have) are ignored.
pub fn apply(cfg: &mut Config, s: &Suite, theme_ids: &[String]) -> bool {
    let mut changed = false;
    if let Some(theme) = &s.theme {
        if *theme != cfg.theme && theme_ids.iter().any(|t| t.eq_ignore_ascii_case(theme)) {
            cfg.theme = theme.clone();
            changed = true;
        }
    }
    let animations = match s.animations.as_deref() {
        Some("auto") => Some(Animations::Auto),
        Some("full") => Some(Animations::Full),
        Some("reduced") => Some(Animations::Reduced),
        _ => None,
    };
    if let Some(a) = animations.filter(|a| *a != cfg.animations) {
        cfg.animations = a;
        changed = true;
    }
    changed
}

/// At start-up: adopt the suite's look if following it. Saves the config if it changed.
pub fn adopt_at_start(cfg: &mut Config) {
    if !cfg.follow_suite {
        return;
    }
    if let Some(s) = suite::load() {
        let ids: Vec<String> = motion_theme::load_themes().0.into_iter().map(|t| t.id).collect();
        if apply(cfg, &s, &ids) {
            cfg.save();
        }
    }
}

/// Shares MotionLaunch's current look with the suite (only if following it,
/// and only when it differs, so apps never bounce changes back and forth).
pub fn share(cfg: &Config) {
    if !cfg.follow_suite {
        return;
    }
    let current = suite::load().unwrap_or_default();
    let word = animations_word(cfg.animations);
    if current.theme.as_deref() == Some(cfg.theme.as_str()) && current.animations.as_deref() == Some(word) {
        return;
    }
    let _ = suite::save(&Suite {
        theme: Some(cfg.theme.clone()),
        animations: Some(word.to_string()),
        written_by: Some("MotionLaunch".to_string()),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applying_the_suite() {
        let ids = vec!["midnight".to_string(), "ocean".to_string()];
        let mut cfg = Config { theme: "midnight".into(), animations: Animations::Auto, ..Config::default() };
        let s = Suite { theme: Some("ocean".into()), animations: Some("reduced".into()), written_by: None };
        assert!(apply(&mut cfg, &s, &ids));
        assert_eq!(cfg.theme, "ocean");
        assert_eq!(cfg.animations, Animations::Reduced);
        // Same again: nothing changes (so no save, no echo).
        assert!(!apply(&mut cfg, &s, &ids));
        // A theme this PC doesn't have is ignored.
        let other = Suite { theme: Some("mystery".into()), ..Default::default() };
        assert!(!apply(&mut cfg, &other, &ids));
        assert_eq!(cfg.theme, "ocean");
    }
}
