//! MotionLaunch's own commands: "MotionLaunch Settings" and "Quit MotionLaunch".

use super::{AfterActivate, IconSource, Provider, ResultItem, SearchContext};
use crate::ipc;

struct Command {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    /// Other words that should find this command.
    keywords: &'static [&'static str],
}

const COMMANDS: [Command; 2] = [
    Command {
        id: "settings",
        title: "MotionLaunch Settings",
        subtitle: "Shortcut, theme, animations and startup",
        keywords: &["settings", "preferences", "options", "config", "theme", "hotkey", "shortcut"],
    },
    Command {
        id: "quit",
        title: "Quit MotionLaunch",
        subtitle: "Close MotionLaunch until you start it again",
        keywords: &["quit", "exit", "close motionlaunch"],
    },
];

pub struct LauncherProvider;

impl Provider for LauncherProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        for cmd in &COMMANDS {
            let title_score = cx.fuzzy.score(cx.pattern, cmd.title).map(|s| s as f32);
            let keyword_score = cmd
                .keywords
                .iter()
                .filter_map(|k| cx.fuzzy.score(cx.pattern, k))
                .max()
                .map(|s| s as f32 * 0.9);
            let Some(score) = [title_score, keyword_score].into_iter().flatten().reduce(f32::max) else {
                continue;
            };
            out.push(ResultItem {
                id: format!("ml:{}", cmd.id),
                title: cmd.title.into(),
                subtitle: cmd.subtitle.into(),
                kind: "MotionLaunch",
                action_label: "Open",
                icon: IconSource::Brand,
                score,
                data: cmd.id.into(),
                fallback: false,
                confirm: None,
                provider: 0,
            });
        }
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        match item.data.as_str() {
            "settings" => ipc::open_settings(),
            "quit" => std::process::exit(0),
            _ => {}
        }
        AfterActivate::Hide
    }
}
