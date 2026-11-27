//! Snippets and commands, found by keyword.
//!
//! * Text snippets: Enter copies the text.
//! * PowerShell commands: Enter runs the script hidden (no console window).
//!   With "copy output" on, what it prints is put on the clipboard.
//!
//! Placeholders work in both: {date}, {time}, and {arg} = whatever you type
//! after the keyword ("kill notepad" -> {arg} = notepad). In PowerShell,
//! {arg} is inserted as a quoted string, so it can't break out of the script.

use std::os::windows::process::CommandExt;
use std::process::Stdio;

use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};

use super::{AfterActivate, Glyph, IconSource, Provider, ResultItem, SearchContext};
use crate::config::{self, Config, Snippet, SnippetKind};
use crate::shell;

pub struct SnippetsProvider {
    snippets: Vec<Snippet>,
}

impl SnippetsProvider {
    pub fn new() -> Self {
        Self { snippets: Vec::new() }
    }
}

impl Provider for SnippetsProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        let query = cx.query.trim();
        let (first_word, rest) = match query.split_once(char::is_whitespace) {
            Some((w, r)) => (w, r.trim()),
            None => (query, ""),
        };
        for (index, s) in self.snippets.iter().enumerate() {
            let takes_arg = s.content.contains("{arg}");
            let keyword_hit = s.keyword.eq_ignore_ascii_case(first_word) && (rest.is_empty() || takes_arg);
            let arg = if keyword_hit { rest } else { "" };

            let score = if keyword_hit {
                1.0e5 // typed the keyword: always first
            } else {
                let by_name = cx.fuzzy.score(cx.pattern, &s.name).map(|v| v as f32);
                let by_keyword = cx.fuzzy.score(cx.pattern, &s.keyword).map(|v| v as f32 * 0.9);
                match [by_name, by_keyword].into_iter().flatten().reduce(f32::max) {
                    Some(v) => v,
                    None => continue,
                }
            };

            let is_text = s.kind == SnippetKind::Text;
            let preview = match s.kind {
                SnippetKind::Text => one_line(&expand(&s.content, arg, false)),
                SnippetKind::PowerShell if s.copy_output => format!("PowerShell, copies the result · {}", one_line(&s.content)),
                SnippetKind::PowerShell => format!("PowerShell · {}", one_line(&s.content)),
            };
            let hint = if takes_arg && arg.is_empty() {
                format!("Type “{} …”", s.keyword)
            } else {
                format!("“{}”", s.keyword)
            };
            out.push(ResultItem {
                id: format!("snippet:{}", s.keyword.to_lowercase()),
                title: if arg.is_empty() { s.name.clone() } else { format!("{}: {arg}", s.name) },
                subtitle: format!("{hint} · {preview}"),
                kind: if is_text { "Snippet" } else { "Command" },
                action_label: if is_text { "Copy" } else { "Run" },
                icon: IconSource::Glyph(if is_text { Glyph::Snippet } else { Glyph::Terminal }),
                score,
                // "index|arg": which snippet, and what was typed after the keyword.
                data: format!("{index}|{arg}"),
                fallback: false,
                confirm: (!is_text && s.confirm).then(|| format!("Run “{}”?", s.name)),
                provider: 0,
            });
        }
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        let Some((index, arg)) = item.data.split_once('|') else { return AfterActivate::Hide };
        let Some(s) = index.parse::<usize>().ok().and_then(|i| self.snippets.get(i)) else {
            return AfterActivate::Hide;
        };
        match s.kind {
            SnippetKind::Text => {
                let text = expand(&s.content, arg, false);
                if shell::copy_text(&text) {
                    AfterActivate::Confirm(format!("Copied {}", s.name))
                } else {
                    AfterActivate::Confirm("Couldn't copy (clipboard busy)".into())
                }
            }
            SnippetKind::PowerShell => {
                let script = expand(&s.content, arg, true);
                run_powershell(s.name.clone(), script, s.copy_output);
                AfterActivate::Confirm(if s.copy_output {
                    format!("Running {}. The result will be copied", s.name)
                } else {
                    format!("Running {}", s.name)
                })
            }
        }
    }

    fn on_config(&mut self, config: &Config) {
        self.snippets = config.snippets.clone();
    }
}

/// First line, shortened, for the subtitle.
fn one_line(s: &str) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let mut out: String = line.chars().take(70).collect();
    if line.chars().count() > 70 || s.lines().filter(|l| !l.trim().is_empty()).count() > 1 {
        out.push('…');
    }
    out
}

/// Fills in {date}, {time} and {arg}. For PowerShell, {arg} becomes a
/// single-quoted string literal (quotes doubled), so typed text is only ever data.
pub fn expand(template: &str, arg: &str, for_powershell: bool) -> String {
    let arg_value = if for_powershell { format!("'{}'", arg.replace('\'', "''")) } else { arg.to_string() };
    let mut out = template.replace("{arg}", &arg_value);
    if out.contains("{date}") {
        out = out.replace("{date}", &local_date());
    }
    if out.contains("{time}") {
        out = out.replace("{time}", &local_time());
    }
    out
}

/// Today's date in your Windows short date format (e.g. 27/11/2026).
fn local_date() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetDateFormatEx(None, DATE_SHORTDATE, None, None, Some(&mut buf), None) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)])
}

/// The time in your Windows format, without seconds (e.g. 19:52).
fn local_time() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, None, None, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)])
}

/// Runs a script with Windows PowerShell, hidden, on a background thread.
/// The output of the last command is kept in %LOCALAPPDATA%\MotionLaunch\last-command.log.
fn run_powershell(name: String, script: String, copy_output: bool) {
    std::thread::spawn(move || {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let exe = format!("{windir}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
        // No progress bars (they'd end up in the log as junk), and UTF-8 output
        // so accents etc. come through when copied.
        let script = format!(
            "$ProgressPreference = 'SilentlyContinue'; [Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n{script}"
        );
        // -EncodedCommand avoids every quoting problem: the script goes in as base64 UTF-16.
        let encoded = base64(&script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>());
        let output = std::process::Command::new(exe)
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden"])
            .args(["-EncodedCommand", &encoded])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let log = match &output {
            Ok(o) => format!(
                "Command: {name}\nExit code: {}\n\n--- Output ---\n{}\n--- Errors ---\n{}\n",
                o.status.code().map_or("?".into(), |c| c.to_string()),
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
            Err(e) => format!("Command: {name}\nCouldn't start PowerShell: {e}\n"),
        };
        let _ = std::fs::write(last_log_path(), log);
        if copy_output {
            if let Ok(o) = output {
                let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !text.is_empty() {
                    shell::copy_text(&text);
                }
            }
        }
    });
}

pub fn last_log_path() -> std::path::PathBuf {
    config::cache_dir().join("last-command.log")
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_standard() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn arg_is_quoted_for_powershell() {
        assert_eq!(expand("Stop-Process -Name {arg}", "notepad", true), "Stop-Process -Name 'notepad'");
        // A quote can't escape the string.
        assert_eq!(expand("echo {arg}", "x'; rm -r C:\\", true), "echo 'x''; rm -r C:\\'");
        assert_eq!(expand("Hi {arg}!", "Sam", false), "Hi Sam!");
    }

    #[test]
    fn date_placeholder_is_filled() {
        let s = expand("{date}", "", false);
        assert!(!s.contains('{') && !s.is_empty());
    }
}
