//! Providers: each kind of result (apps, calculator, web, ...) is one module
//! implementing [`Provider`]. To add a new one, write the module and add it
//! to [`all`].

pub mod apps;
pub mod calculator;
pub mod files;
pub mod launcher;
pub mod media;
pub mod snippets;
pub mod system;
pub mod web;

use crate::config::Config;
use crate::ranking::Fuzzy;

/// Simple icons MotionLaunch draws itself (see `ui::glyphs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Calculator,
    Globe,
    Play,
    Book,
    Code,
    Link,
    Lock,
    Moon,
    Restart,
    Power,
    SignOut,
    Trash,
    Gear,
    Snippet,
    Terminal,
    Pause,
    Next,
    Previous,
    Music,
}

/// Where a result's icon comes from.
#[derive(Clone, Debug)]
pub enum IconSource {
    #[allow(dead_code)] // for providers without an icon
    None,
    /// Anything the Windows shell can show an icon for: a file path or a
    /// `shell:AppsFolder\...` name.
    Shell(String),
    /// The MotionLaunch logo.
    Brand,
    Glyph(Glyph),
    /// A picture supplied by the provider (e.g. album art). `key` changes when the picture does.
    Image {
        key: String,
        image: std::sync::Arc<eframe::egui::ColorImage>,
    },
}

#[derive(Clone, Debug)]
pub struct ResultItem {
    /// Stable id used to remember how often you pick this, e.g. "app:<target>".
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// Short label shown on the right, e.g. "Application".
    pub kind: &'static str,
    /// What Enter does, shown next to the Enter key: "Open", "Copy", "Search".
    pub action_label: &'static str,
    pub icon: IconSource,
    /// Raw match quality from the provider (bigger is better).
    pub score: f32,
    /// Provider-specific payload (path to launch, text to copy, ...).
    pub data: String,
    /// Always shown at the bottom, even when the list is full (e.g. "Search the web").
    pub fallback: bool,
    /// If set, Enter first shows this question in red ("Restart your PC now?")
    /// and only a second Enter actually does it.
    pub confirm: Option<String>,
    /// Index of the provider that produced this; filled in by the app.
    pub provider: usize,
}

/// What the app should do after a result is activated.
pub enum AfterActivate {
    Hide,
    /// Stay open (e.g. media controls, so you can press Next again).
    KeepOpen,
    /// Replace the search text (e.g. picking "Search YouTube" types "yt ").
    SetQuery(String),
    /// Show a short confirmation like "Copied 42", then hide.
    Confirm(String),
}

pub struct SearchContext<'a> {
    /// The text typed (trimmed). Providers with prefixes like `g ` use this.
    pub query: &'a str,
    pub pattern: &'a nucleo_matcher::pattern::Pattern,
    pub fuzzy: &'a mut Fuzzy,
}

pub trait Provider {
    /// Called on every keystroke. Must be fast: search in-memory data only.
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>);

    /// Enter / click on one of this provider's results.
    fn activate(&mut self, item: &ResultItem) -> AfterActivate;

    /// Ctrl+Enter: a second action (e.g. "show in folder"). None = not supported.
    fn activate_alt(&mut self, _item: &ResultItem) -> Option<AfterActivate> {
        None
    }

    /// The bar was just opened. Good moment to refresh stale data in the background.
    fn on_show(&mut self) {}

    /// Settings changed (also called once at startup).
    fn on_config(&mut self, _config: &Config) {}

    /// Returns true (once) when background work has produced new data, so
    /// the current query should be re-run.
    fn take_updated(&mut self) -> bool {
        false
    }
}

pub fn all(ctx: &eframe::egui::Context, config: &Config) -> Vec<Box<dyn Provider>> {
    let mut providers: Vec<Box<dyn Provider>> = vec![
        Box::new(calculator::CalculatorProvider),
        Box::new(apps::AppsProvider::new(ctx.clone())),
        Box::new(launcher::LauncherProvider),
        Box::new(system::SystemProvider::new()),
        Box::new(files::FilesProvider::new(ctx.clone())),
        Box::new(snippets::SnippetsProvider::new()),
        Box::new(media::MediaProvider::new(ctx.clone())),
        Box::new(web::WebProvider {
            default_engine: config.web_search.clone(),
        }),
    ];
    for p in &mut providers {
        p.on_config(config);
    }
    providers
}
