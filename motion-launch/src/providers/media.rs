//! Media results: Play/Pause, Next track, Previous track, and Now playing.
//! Type "pause", "next", "music", or the name of the song or artist.
//!
//! Play/Pause, Next and Previous keep the bar open so you can press them again
//! and watch the track update. Enter on "Now playing" brings the app forward.

use std::sync::Arc;

use eframe::egui;

use super::{AfterActivate, Glyph, IconSource, Provider, ResultItem, SearchContext};
use crate::media::{smtc, Command, Media, NowPlaying};
use crate::{shell, window};

pub struct MediaProvider {
    media: Media,
}

impl MediaProvider {
    pub fn new(ctx: egui::Context) -> Self {
        Self { media: Media::start(ctx) }
    }
}

struct Action {
    id: &'static str,
    keywords: &'static [&'static str],
}

const PLAY_PAUSE: Action = Action { id: "playpause", keywords: &["play", "pause", "resume", "music", "play pause"] };
const NEXT: Action = Action { id: "next", keywords: &["next", "skip", "next track", "next song", "music"] };
const PREVIOUS: Action = Action { id: "previous", keywords: &["previous", "prev", "back", "previous track", "last song", "music"] };

impl Provider for MediaProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        let now = self.media.now();
        let track_line = match &now {
            Some(n) => describe(n),
            None => "Nothing is reporting what's playing; uses your media keys".to_string(),
        };

        // Typing a command word exactly ("music", "pause", "next") means the
        // media controls, not a file that happens to have that name.
        let query = cx.query.trim().to_lowercase();
        let exact = |words: &[&str]| words.iter().any(|w| w.eq_ignore_ascii_case(&query));

        let mut push = |cx: &mut SearchContext<'_>, action: &Action, title: String, glyph: Glyph, extra: &[&str]| {
            if exact(action.keywords) || title.eq_ignore_ascii_case(&query) {
                out.push(ResultItem {
                    id: format!("media:{}", action.id),
                    title,
                    subtitle: track_line.clone(),
                    kind: "Media",
                    action_label: "Run",
                    icon: IconSource::Glyph(glyph),
                    score: 5000.0,
                    data: action.id.into(),
                    fallback: false,
                    confirm: None,
                    provider: 0,
                });
                return;
            }
            let by_title = cx.fuzzy.score(cx.pattern, &title).map(|s| s as f32);
            let by_keyword = action
                .keywords
                .iter()
                .chain(extra.iter())
                .filter_map(|k| cx.fuzzy.score(cx.pattern, k))
                .max()
                .map(|s| s as f32 * 0.95);
            let Some(score) = [by_title, by_keyword].into_iter().flatten().reduce(f32::max) else { return };
            out.push(ResultItem {
                id: format!("media:{}", action.id),
                title,
                subtitle: track_line.clone(),
                kind: "Media",
                action_label: "Run",
                icon: IconSource::Glyph(glyph),
                score,
                data: action.id.into(),
                fallback: false,
                confirm: None,
                provider: 0,
            });
        };

        let playing = now.as_ref().is_some_and(|n| n.playing);
        let (pp_title, pp_glyph) = if playing { ("Pause", Glyph::Pause) } else { ("Play", Glyph::Play) };
        push(cx, &PLAY_PAUSE, pp_title.to_string(), pp_glyph, &[]);
        push(cx, &NEXT, "Next track".into(), Glyph::Next, &[]);
        push(cx, &PREVIOUS, "Previous track".into(), Glyph::Previous, &[]);

        // "Now playing", also found by typing the song or artist.
        if let Some(n) = &now {
            let mut words: Vec<&str> = vec!["now playing", "playing", "song", "music", "what's playing"];
            words.push(&n.title);
            if !n.artist.is_empty() {
                words.push(&n.artist);
            }
            if !n.album.is_empty() {
                words.push(&n.album);
            }
            let score = if exact(&["now playing", "playing", "song", "music", "what's playing"]) {
                Some(6000)
            } else {
                words.iter().filter_map(|k| cx.fuzzy.score(cx.pattern, k)).max().map(|s| s)
            };
            if let Some(score) = score {
                let icon = match &n.art {
                    Some(img) => IconSource::Image {
                        key: n.art_key.clone(),
                        image: Arc::clone(img),
                    },
                    None => IconSource::Glyph(Glyph::Music),
                };
                out.push(ResultItem {
                    id: "media:now".into(),
                    title: n.title.clone(),
                    subtitle: format!(
                        "{}{} · {}",
                        if n.playing { "Now playing" } else { "Paused" },
                        if n.artist.is_empty() { String::new() } else { format!(" · {}", n.artist) },
                        n.app_name
                    ),
                    kind: "Media",
                    action_label: "Show",
                    icon,
                    // A touch above the controls, so the track shows first for "music".
                    score: score as f32 * 1.02,
                    data: "now".into(),
                    fallback: false,
                    confirm: None,
                    provider: 0,
                });
            }
        }
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        match item.data.as_str() {
            "playpause" => self.media.send(Command::PlayPause),
            "next" => self.media.send(Command::Next),
            "previous" => self.media.send(Command::Previous),
            "now" => {
                if let Some(n) = self.media.now() {
                    bring_forward(&n.app_id);
                }
                return AfterActivate::Hide;
            }
            _ => {}
        }
        // Stay open: you can press it again and see the track change.
        AfterActivate::KeepOpen
    }

    fn on_show(&mut self) {
        self.media.send(Command::Refresh);
    }

    fn take_updated(&mut self) -> bool {
        self.media.take_updated()
    }
}

/// "Song — Artist · Spotify"
fn describe(n: &NowPlaying) -> String {
    let mut s = n.title.clone();
    if !n.artist.is_empty() {
        s.push_str(" — ");
        s.push_str(&n.artist);
    }
    s.push_str(" · ");
    s.push_str(&n.app_name);
    s
}

/// Brings the playing app's window forward (or starts it if it's a Store app).
fn bring_forward(app_id: &str) {
    if let Some(exe) = smtc::exe_for(app_id) {
        if window::focus_app(&exe) {
            return;
        }
    }
    if app_id.contains('!') {
        shell::open(format!("shell:AppsFolder\\{app_id}"));
    }
}
