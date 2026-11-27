//! Fuzzy matching and "learn what I use" ranking.

use std::collections::HashMap;
use std::path::PathBuf;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use serde::{Deserialize, Serialize};

/// A reusable fuzzy matcher. Build one [`Pattern`] per keystroke, then score many items.
pub struct Fuzzy {
    matcher: Matcher,
    buf: Vec<char>,
}

impl Fuzzy {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            buf: Vec::new(),
        }
    }

    pub fn pattern(query: &str) -> Pattern {
        Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart)
    }

    /// Higher is better; None means "doesn't match".
    pub fn score(&mut self, pattern: &Pattern, haystack: &str) -> Option<u32> {
        pattern.score(Utf32Str::new(haystack, &mut self.buf), &mut self.matcher)
    }
}

/// How often each result has been picked, plus which result was picked for
/// each exact query. Saved to %APPDATA%\MotionLaunch\usage.json.
#[derive(Default, Serialize, Deserialize)]
pub struct Usage {
    counts: HashMap<String, u32>,
    /// lowercase query -> id of the result picked for it last time
    picks: HashMap<String, String>,
}

impl Usage {
    fn path() -> PathBuf {
        crate::config::config_dir().join("usage.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn record(&mut self, id: &str, query: &str) {
        *self.counts.entry(id.to_string()).or_insert(0) += 1;
        let q = query.trim().to_lowercase();
        if !q.is_empty() {
            self.picks.insert(q, id.to_string());
        }
        if let Ok(text) = serde_json::to_string(self) {
            let _ = std::fs::create_dir_all(crate::config::config_dir());
            let _ = std::fs::write(Self::path(), text);
        }
    }

    /// Turns a provider's raw match score into the final ranking score.
    pub fn boost(&self, id: &str, query_lower: &str, base: f32) -> f32 {
        let count = self.counts.get(id).copied().unwrap_or(0) as f32;
        let mut score = base * (1.0 + 0.3 * (1.0 + count).ln());
        if self.picks.get(query_lower).is_some_and(|p| p == id) {
            // You picked this for exactly this text last time: put it first.
            score += 10_000.0;
        }
        score
    }
}
