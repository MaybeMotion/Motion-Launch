//! Web search and links.
//!
//! * Every search ends with a "Search the web for …" result (your default engine).
//! * Prefixes pick an engine: `g cats`, `yt lofi`, `w rust`, `gh egui`, `b …`, `ddg …`.
//! * Something that looks like an address (`github.com`, `https://…`) opens directly.

use super::{AfterActivate, Glyph, IconSource, Provider, ResultItem, SearchContext};
use crate::shell;

pub struct Engine {
    /// Id stored in the config, e.g. "google".
    pub id: &'static str,
    /// What you type before a space, e.g. "g".
    pub prefix: &'static str,
    pub name: &'static str,
    /// `{q}` is replaced by the (encoded) search text.
    url: &'static str,
    glyph: Glyph,
}

pub const ENGINES: [Engine; 6] = [
    Engine { id: "google", prefix: "g", name: "Google", url: "https://www.google.com/search?q={q}", glyph: Glyph::Globe },
    Engine { id: "youtube", prefix: "yt", name: "YouTube", url: "https://www.youtube.com/results?search_query={q}", glyph: Glyph::Play },
    Engine { id: "bing", prefix: "b", name: "Bing", url: "https://www.bing.com/search?q={q}", glyph: Glyph::Globe },
    Engine { id: "duckduckgo", prefix: "ddg", name: "DuckDuckGo", url: "https://duckduckgo.com/?q={q}", glyph: Glyph::Globe },
    Engine { id: "wikipedia", prefix: "w", name: "Wikipedia", url: "https://en.wikipedia.org/w/index.php?search={q}", glyph: Glyph::Book },
    Engine { id: "github", prefix: "gh", name: "GitHub", url: "https://github.com/search?q={q}", glyph: Glyph::Code },
];

/// Engines that make sense as the default fallback (shown in Settings).
pub const DEFAULT_CHOICES: [&str; 3] = ["google", "bing", "duckduckgo"];

pub fn engine(id: &str) -> &'static Engine {
    ENGINES.iter().find(|e| e.id == id).unwrap_or(&ENGINES[0])
}

pub struct WebProvider {
    pub default_engine: String,
}

impl WebProvider {
    fn item(&self, id: String, title: String, subtitle: String, glyph: Glyph, score: f32, data: String, fallback: bool) -> ResultItem {
        ResultItem {
            id,
            title,
            subtitle,
            kind: "Web",
            action_label: "Search",
            icon: IconSource::Glyph(glyph),
            score,
            data,
            fallback,
            confirm: None,
            provider: 0,
        }
    }
}

impl Provider for WebProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        let q = cx.query.trim();
        if q.is_empty() {
            return;
        }

        // "yt lofi beats"
        if let Some((prefix, rest)) = q.split_once(' ') {
            let rest = rest.trim();
            if let Some(e) = ENGINES.iter().find(|e| e.prefix.eq_ignore_ascii_case(prefix)) {
                if !rest.is_empty() {
                    out.push(self.item(
                        format!("web:{}", e.id),
                        format!("Search {} for “{rest}”", e.name),
                        url_for(e, rest).replace("https://", ""),
                        e.glyph,
                        1.0e5,
                        url_for(e, rest),
                        false,
                    ));
                    return;
                }
            }
        }

        // Just "yt": offer to start a YouTube search. Two/three-letter shortcuts
        // (yt, gh, ddg) go first; single letters (g, b, w) are usually the start
        // of an app name, so they wait at the bottom.
        if let Some(e) = ENGINES.iter().find(|e| e.prefix.eq_ignore_ascii_case(q)) {
            let strong = e.prefix.len() >= 2;
            out.push(ResultItem {
                action_label: "Use",
                ..self.item(
                    format!("webprefix:{}", e.id),
                    format!("Search {}", e.name),
                    format!("Press Enter, then type what to look for (or type “{} …”)", e.prefix),
                    e.glyph,
                    if strong { 5.0e4 } else { 0.5 },
                    format!("prefix:{} ", e.prefix),
                    !strong,
                )
            });
        }

        // "github.com" or "https://…"
        if let Some(url) = as_url(q) {
            out.push(ResultItem {
                kind: "Link",
                action_label: "Open",
                ..self.item(format!("url:{url}"), format!("Open {q}"), url.clone(), Glyph::Link, 2000.0, url, false)
            });
        }

        // Always last: search the web with the default engine.
        let e = engine(&self.default_engine);
        out.push(self.item(
            "web:fallback".into(),
            format!("Search {} for “{q}”", e.name),
            format!("Tip: start with {} for other sites", ENGINES.iter().filter(|x| x.id != e.id).map(|x| x.prefix).take(3).collect::<Vec<_>>().join(", ")),
            Glyph::Globe,
            0.1,
            url_for(e, q),
            true,
        ));
    }

    fn on_config(&mut self, config: &crate::config::Config) {
        self.default_engine = config.web_search.clone();
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        if let Some(prefix) = item.data.strip_prefix("prefix:") {
            return AfterActivate::SetQuery(prefix.to_string());
        }
        shell::open(item.data.clone());
        AfterActivate::Hide
    }
}

fn url_for(e: &Engine, q: &str) -> String {
    e.url.replace("{q}", &percent_encode(q))
}

/// Encodes everything except letters, digits and `-_.~`.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// "github.com/x" -> "https://github.com/x". Only common endings, so app
/// names like "Node.js" are never mistaken for websites.
fn as_url(q: &str) -> Option<String> {
    if q.contains(' ') {
        return None;
    }
    let lower = q.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(q.to_string());
    }
    if lower.starts_with("localhost:") {
        return Some(format!("http://{q}"));
    }
    let host = lower.split(['/', '?', '#']).next()?;
    let host = host.split(':').next()?;
    let (name, tld) = host.rsplit_once('.')?;
    const TLDS: [&str; 22] = [
        "com", "org", "net", "io", "dev", "co", "uk", "gov", "edu", "app", "ai", "gg", "tv", "me", "de", "fr", "nl",
        "info", "xyz", "eu", "ca", "au",
    ];
    if !name.is_empty() && TLDS.contains(&tld) && host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-') {
        Some(format!("https://{q}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(as_url("github.com").as_deref(), Some("https://github.com"));
        assert_eq!(as_url("bbc.co.uk/news").as_deref(), Some("https://bbc.co.uk/news"));
        assert_eq!(as_url("Node.js"), None);
        assert_eq!(as_url("hello world.com"), None);
        assert_eq!(as_url("chrome"), None);
    }

    #[test]
    fn encoding() {
        assert_eq!(percent_encode("lofi beats & chill"), "lofi%20beats%20%26%20chill");
        assert_eq!(percent_encode("café"), "caf%C3%A9");
    }
}
