//! File search: files and folders inside the folders you choose in Settings
//! (Documents, Downloads and Desktop by default).
//!
//! * The folders are scanned on a background thread and kept in memory in a
//!   compact form (just names, grouped by folder).
//! * A watcher (Windows' own change notifications) notices changes; a folder
//!   is re-scanned once it has been quiet for 2 seconds, so a big download or
//!   unzip only causes one re-scan.
//! * Hidden/system files and noisy folders (node_modules, .git, build output…)
//!   are skipped.
//!
//! Enter opens the file; Ctrl+Enter shows it in File Explorer.

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use eframe::egui;
use notify::{EventKind, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use super::{AfterActivate, IconSource, Provider, ResultItem, SearchContext};
use crate::config::{self, Config};
use crate::shell;

/// Folders never worth searching inside.
const SKIP_DIRS: [&str; 10] = [
    "node_modules",
    "target",
    "__pycache__",
    "obj",
    "$recycle.bin",
    "system volume information",
    "venv",
    "site-packages",
    "appdata",
    "cache",
];
const MAX_DEPTH: usize = 16;
const MAX_ENTRIES_PER_FOLDER: usize = 200_000;
/// A changed folder is re-scanned once it has been quiet this long.
const QUIET_PERIOD: Duration = Duration::from_secs(2);
/// How many file results to consider per search (the app keeps the best few).
const MAX_RESULTS: usize = 24;

struct Entry {
    name: Box<str>,
    /// Index into `RootIndex::dirs`.
    dir: u32,
    is_dir: bool,
}

/// Everything found under one chosen folder.
struct RootIndex {
    root: PathBuf,
    /// Shown in results, e.g. "Documents".
    label: String,
    /// Folder paths relative to `root` ("" is the root itself).
    dirs: Vec<Box<str>>,
    entries: Vec<Entry>,
}

impl RootIndex {
    fn full_path(&self, e: &Entry) -> PathBuf {
        let mut p = self.root.clone();
        let dir = &self.dirs[e.dir as usize];
        if !dir.is_empty() {
            p.push(&**dir);
        }
        p.push(&*e.name);
        p
    }

    /// "Documents\Projects\Site"
    fn location(&self, e: &Entry) -> String {
        let dir = &self.dirs[e.dir as usize];
        if dir.is_empty() {
            self.label.clone()
        } else {
            format!("{}\\{}", self.label, dir)
        }
    }
}

type Indexes = Arc<RwLock<HashMap<PathBuf, Arc<RootIndex>>>>;

enum Job {
    /// Something changed under this chosen folder.
    Changed(PathBuf),
    /// Re-scan everything now (startup / folder list changed).
    ScanAll(Vec<PathBuf>),
}

pub struct FilesProvider {
    folders: Vec<PathBuf>,
    indexes: Indexes,
    jobs: Sender<Job>,
    updated: Arc<AtomicBool>,
    /// Bumped whenever the index changes, so cached matches are thrown away.
    generation: Arc<AtomicU64>,
    /// Everything that matched the previous query. Typing more letters can
    /// only narrow that down, so the next search checks just these.
    last: Option<LastSearch>,
    _watcher: Option<notify::RecommendedWatcher>,
}

struct LastSearch {
    generation: u64,
    query: String,
    /// (root position, entry position) of every match.
    matches: Vec<(u32, u32)>,
}

impl FilesProvider {
    pub fn new(ctx: egui::Context) -> Self {
        let indexes: Indexes = Arc::new(RwLock::new(HashMap::new()));
        let updated = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = generation.clone();
        let (tx, rx) = channel::<Job>();

        // One background worker does all scanning, so scans never pile up.
        let worker_indexes = indexes.clone();
        let worker_updated = updated.clone();
        std::thread::Builder::new()
            .name("file-index".into())
            .spawn(move || {
                let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
                loop {
                    // Sleep until there's work; wake up for pending re-scans only when needed.
                    let job = if pending.is_empty() {
                        match rx.recv() {
                            Ok(j) => Some(j),
                            Err(_) => return,
                        }
                    } else {
                        match rx.recv_timeout(Duration::from_millis(500)) {
                            Ok(j) => Some(j),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    };
                    let mut scan_now: Vec<PathBuf> = Vec::new();
                    match job {
                        Some(Job::Changed(root)) => {
                            pending.insert(root, Instant::now());
                        }
                        Some(Job::ScanAll(roots)) => {
                            pending.clear();
                            worker_indexes.write().unwrap().retain(|k, _| roots.contains(k));
                            scan_now = roots;
                        }
                        None => {}
                    }
                    let quiet: Vec<PathBuf> = pending
                        .iter()
                        .filter(|(_, t)| t.elapsed() >= QUIET_PERIOD)
                        .map(|(p, _)| p.clone())
                        .collect();
                    for p in quiet {
                        pending.remove(&p);
                        scan_now.push(p);
                    }
                    if scan_now.is_empty() {
                        continue;
                    }
                    for root in scan_now {
                        let index = scan_root(&root);
                        worker_indexes.write().unwrap().insert(root, Arc::new(index));
                    }
                    write_status(&worker_indexes);
                    worker_generation.fetch_add(1, Ordering::SeqCst);
                    worker_updated.store(true, Ordering::SeqCst);
                    ctx.request_repaint();
                    if !crate::window::is_visible() {
                        crate::window::trim_memory_later();
                    }
                }
            })
            .ok();

        Self {
            folders: Vec::new(),
            indexes,
            jobs: tx,
            updated,
            generation,
            last: None,
            _watcher: None,
        }
    }

    /// Starts watching `folders` and scans them.
    fn set_folders(&mut self, folders: Vec<PathBuf>) {
        self._watcher = None; // stop watching the old list
        let roots: Vec<PathBuf> = folders.iter().filter(|p| p.is_dir()).cloned().collect();
        let tx = self.jobs.clone();
        let watch_roots = roots.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            for path in &event.paths {
                if is_in_skipped_dir(path) {
                    continue;
                }
                if let Some(root) = watch_roots.iter().find(|r| path.starts_with(r)) {
                    let _ = tx.send(Job::Changed(root.clone()));
                }
            }
        });
        if let Ok(mut w) = watcher {
            for r in &roots {
                let _ = w.watch(r, RecursiveMode::Recursive);
            }
            self._watcher = Some(w);
        }
        let _ = self.jobs.send(Job::ScanAll(roots));
        self.folders = folders;
    }
}

impl Provider for FilesProvider {
    fn search(&mut self, cx: &mut SearchContext<'_>, out: &mut Vec<ResultItem>) {
        // A couple of letters match tens of thousands of files and is never
        // what you meant; files join in from the third letter.
        if cx.query.chars().filter(|c| !c.is_whitespace()).count() < 3 {
            self.last = None;
            return;
        }
        let query = cx.query.to_lowercase();
        let generation = self.generation.load(Ordering::SeqCst);

        let indexes = self.indexes.read().unwrap();
        let mut roots: Vec<&Arc<RootIndex>> = indexes.values().collect();
        roots.sort_by(|a, b| a.root.cmp(&b.root)); // stable positions for the cache

        // Typing more letters only narrows the matches, so if the new text
        // extends the old one, re-check only the previous matches. (Not for
        // the matcher's special characters, which can widen a search.)
        let special = query.chars().any(|c| matches!(c, '!' | '^' | '$' | '\'' | '\\'));
        let narrowing = self.last.as_ref().filter(|l| {
            !special && l.generation == generation && query.starts_with(&l.query)
        });

        let mut matches: Vec<(u32, u32)> = Vec::new();
        let mut best: Vec<(u32, u32, u32)> = Vec::with_capacity(MAX_RESULTS + 1); // (score, root, entry)
        let mut floor = 0u32;
        // Each typed word must appear in the name ("invoice" finds Invoice-123.pdf,
        // not "Cutting Voice.nxs"); the fuzzy matcher then ranks what's left.
        let words: Vec<String> = query.split_whitespace().map(str::to_string).collect();
        let mut consider = |ri: u32, ei: u32, fuzzy: &mut crate::ranking::Fuzzy| {
            let e = &roots[ri as usize].entries[ei as usize];
            if !words.iter().all(|w| contains_ignore_case(&e.name, w)) {
                return;
            }
            let Some(score) = fuzzy.score(cx.pattern, &e.name) else { return };
            matches.push((ri, ei));
            if best.len() == MAX_RESULTS && score <= floor {
                return;
            }
            best.push((score, ri, ei));
            if best.len() > MAX_RESULTS {
                best.sort_by(|a, b| b.0.cmp(&a.0));
                best.truncate(MAX_RESULTS);
                floor = best.last().map_or(0, |b| b.0);
            }
        };
        match narrowing {
            Some(last) => {
                for &(ri, ei) in &last.matches {
                    consider(ri, ei, cx.fuzzy);
                }
            }
            None => {
                for (ri, root) in roots.iter().enumerate() {
                    for ei in 0..root.entries.len() {
                        consider(ri as u32, ei as u32, cx.fuzzy);
                    }
                }
            }
        }

        let found: Vec<(u32, &RootIndex, &Entry)> = best
            .iter()
            .map(|&(score, ri, ei)| {
                let root = &**roots[ri as usize];
                (score, root, &root.entries[ei as usize])
            })
            .collect();
        for (score, root, e) in found {
            let path = root.full_path(e);
            let path_str = path.display().to_string();
            out.push(ResultItem {
                id: format!("file:{}", path_str.to_lowercase()),
                title: e.name.to_string(),
                subtitle: root.location(e),
                kind: if e.is_dir { "Folder" } else { "File" },
                action_label: "Open",
                icon: IconSource::Shell(path_str.clone()),
                // Apps usually matter more than a file with a similar name.
                score: score as f32 * 0.75,
                data: path_str,
                fallback: false,
                confirm: None,
                provider: 0,
            });
        }
        drop(indexes);
        self.last = Some(LastSearch { generation, query, matches });
    }

    fn activate(&mut self, item: &ResultItem) -> AfterActivate {
        if Path::new(&item.data).exists() {
            shell::open(item.data.clone());
            AfterActivate::Hide
        } else {
            AfterActivate::Confirm("That file has moved or been deleted".into())
        }
    }

    fn activate_alt(&mut self, item: &ResultItem) -> Option<AfterActivate> {
        shell::show_in_folder(&item.data);
        Some(AfterActivate::Hide)
    }

    fn on_config(&mut self, config: &Config) {
        let folders: Vec<PathBuf> = config.file_folders.iter().map(PathBuf::from).collect();
        if folders != self.folders {
            self.set_folders(folders);
        }
    }

    fn take_updated(&mut self) -> bool {
        self.updated.swap(false, Ordering::SeqCst)
    }
}

/// Case-insensitive `contains`, without allocating for plain-ASCII names.
/// `needle` must already be lowercase.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle.as_bytes());
        n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

// ---------------------------------------------------------------- scanning

fn skip_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.starts_with('.') || lower.starts_with('~') || SKIP_DIRS.contains(&lower.as_str())
}

fn is_in_skipped_dir(path: &Path) -> bool {
    path.components().any(|c| skip_name(&c.as_os_str().to_string_lossy()))
}

fn scan_root(root: &Path) -> RootIndex {
    let label = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root.display().to_string());
    let mut index = RootIndex {
        root: root.to_path_buf(),
        label,
        dirs: vec!["".into()],
        entries: Vec::new(),
    };
    // (relative dir, its index in `dirs`, depth)
    let mut stack: Vec<(PathBuf, u32, usize)> = vec![(PathBuf::new(), 0, 0)];
    while let Some((rel, dir_idx, depth)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(root.join(&rel)) else { continue };
        for entry in read.flatten() {
            if index.entries.len() >= MAX_ENTRIES_PER_FOLDER {
                return index;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(meta) = entry.metadata() else { continue };
            const HIDDEN: u32 = 0x2;
            const SYSTEM: u32 = 0x4;
            if meta.file_attributes() & (HIDDEN | SYSTEM) != 0 || skip_name(&name) {
                continue;
            }
            let is_dir = meta.is_dir();
            index.entries.push(Entry {
                name: name.clone().into_boxed_str(),
                dir: dir_idx,
                is_dir,
            });
            // Don't follow links/junctions (can loop forever).
            if is_dir && !meta.file_type().is_symlink() && depth < MAX_DEPTH {
                let child_rel = rel.join(&name);
                index.dirs.push(child_rel.display().to_string().into_boxed_str());
                stack.push((child_rel, (index.dirs.len() - 1) as u32, depth + 1));
            }
        }
    }
    index
}

/// Written after each scan so the Settings window can show what's indexed.
#[derive(Serialize, Deserialize, Default)]
pub struct IndexStatus {
    pub items: usize,
    pub folders: usize,
    /// Seconds since 1970.
    pub updated: u64,
}

pub fn status_path() -> PathBuf {
    config::cache_dir().join("files-status.json")
}

fn write_status(indexes: &Indexes) {
    let map = indexes.read().unwrap();
    let status = IndexStatus {
        items: map.values().map(|r| r.entries.len()).sum(),
        folders: map.len(),
        updated: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    };
    if let Ok(text) = serde_json::to_string(&status) {
        let _ = std::fs::write(status_path(), text);
    }
}

pub fn read_status() -> Option<IndexStatus> {
    serde_json::from_str(&std::fs::read_to_string(status_path()).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_noise() {
        assert!(skip_name("node_modules"));
        assert!(skip_name(".git"));
        assert!(skip_name("~$report.docx"));
        assert!(!skip_name("Report.docx"));
        assert!(is_in_skipped_dir(Path::new(r"C:\Users\x\Documents\site\node_modules\a.js")));
        assert!(!is_in_skipped_dir(Path::new(r"C:\Users\x\Documents\site\index.html")));
    }

    #[test]
    fn word_matching() {
        assert!(contains_ignore_case("Invoice-6390134.pdf", "invoice"));
        assert!(!contains_ignore_case("Cutting Voice.nxs", "invoice"));
        assert!(contains_ignore_case("Café Menu.pdf", "café"));
    }

    #[test]
    fn scans_a_folder() {
        let dir = std::env::temp_dir().join(format!("ml-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Projects").join("node_modules")).unwrap();
        std::fs::write(dir.join("Projects").join("plan.txt"), "x").unwrap();
        std::fs::write(dir.join("Projects").join("node_modules").join("junk.js"), "x").unwrap();
        let index = scan_root(&dir);
        let names: Vec<&str> = index.entries.iter().map(|e| &*e.name).collect();
        assert!(names.contains(&"Projects"));
        assert!(names.contains(&"plan.txt"));
        assert!(!names.contains(&"junk.js"));
        let plan = index.entries.iter().find(|e| &*e.name == "plan.txt").unwrap();
        assert_eq!(index.full_path(plan), dir.join("Projects").join("plan.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
