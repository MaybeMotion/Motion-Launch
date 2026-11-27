//! Media control: what's playing, play/pause, next, previous.
//!
//! Built from interchangeable [`MediaBackend`]s, tried in order:
//!
//! 1. *(later)* a MotionMusic backend that talks to MotionMusic directly.
//!    Add it at the front of the list in [`Media::start`]; nothing else changes.
//! 2. [`smtc::SmtcBackend`] — Windows' own media controls, which Spotify,
//!    browsers, Media Player and most players report to. Prefers MotionMusic's
//!    session when several apps are playing.
//! 3. [`MediaKeys`] — presses the keyboard's media keys, for apps that don't
//!    report to Windows. Can't tell what's playing.
//!
//! All of it runs on one background thread, so the bar never waits on an app.

pub mod smtc;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, ColorImage};

#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Friendly name of the app playing it, e.g. "Spotify".
    pub app_name: String,
    /// Windows' id for that app (used to bring it to the front).
    pub app_id: String,
    pub playing: bool,
    /// Album art, already decoded and small.
    pub art: Option<Arc<ColorImage>>,
    /// Changes whenever the track changes (used to cache the art texture).
    pub art_key: String,
}

/// One way of controlling media. Return `false` from a command if this
/// backend couldn't handle it, so the next backend gets a go.
pub trait MediaBackend: Send {
    /// The current track, or None if this backend has nothing to report.
    fn now_playing(&mut self) -> Option<NowPlaying>;
    fn play_pause(&mut self) -> bool;
    fn next(&mut self) -> bool;
    fn previous(&mut self) -> bool;
}

/// Last resort: the keyboard's media keys.
pub struct MediaKeys;

impl MediaKeys {
    fn press(vk: u8) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
        unsafe {
            keybd_event(vk, 0, Default::default(), 0);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
        true
    }
}

impl MediaBackend for MediaKeys {
    fn now_playing(&mut self) -> Option<NowPlaying> {
        None
    }
    fn play_pause(&mut self) -> bool {
        Self::press(0xB3) // VK_MEDIA_PLAY_PAUSE
    }
    fn next(&mut self) -> bool {
        Self::press(0xB0) // VK_MEDIA_NEXT_TRACK
    }
    fn previous(&mut self) -> bool {
        Self::press(0xB1) // VK_MEDIA_PREV_TRACK
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Refresh,
    PlayPause,
    Next,
    Previous,
}

/// Handle used by the launcher. Cheap to query; commands are queued.
pub struct Media {
    now: Arc<Mutex<Option<NowPlaying>>>,
    tx: Sender<Command>,
    updated: Arc<AtomicBool>,
}

impl Media {
    pub fn start(ctx: egui::Context) -> Self {
        let now: Arc<Mutex<Option<NowPlaying>>> = Arc::new(Mutex::new(None));
        let updated = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel::<Command>();
        let shared = now.clone();
        let flag = updated.clone();
        std::thread::Builder::new()
            .name("media".into())
            .spawn(move || {
                crate::shell::init_com_mta();
                // MotionMusic's own backend will go first here once it exists.
                let mut backends: Vec<Box<dyn MediaBackend>> =
                    vec![Box::new(smtc::SmtcBackend::new()), Box::new(MediaKeys)];
                let publish = |value: Option<NowPlaying>| {
                    *shared.lock().unwrap() = value;
                    flag.store(true, Ordering::SeqCst);
                    ctx.request_repaint();
                };
                for cmd in rx {
                    match cmd {
                        Command::Refresh => {}
                        Command::PlayPause => {
                            // Show the new state straight away; the refresh below confirms it.
                            let flipped = shared.lock().unwrap().clone().map(|mut n| {
                                n.playing = !n.playing;
                                n
                            });
                            if flipped.is_some() {
                                publish(flipped);
                            }
                            backends.iter_mut().any(|b| b.play_pause());
                        }
                        Command::Next => {
                            backends.iter_mut().any(|b| b.next());
                        }
                        Command::Previous => {
                            backends.iter_mut().any(|b| b.previous());
                        }
                    }
                    if !matches!(cmd, Command::Refresh) {
                        // Give the app a moment to switch tracks before asking again.
                        std::thread::sleep(Duration::from_millis(400));
                    }
                    let current = backends.iter_mut().find_map(|b| b.now_playing());
                    publish(current);
                }
            })
            .ok();
        Self { now, tx, updated }
    }

    pub fn now(&self) -> Option<NowPlaying> {
        self.now.lock().unwrap().clone()
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn take_updated(&self) -> bool {
        self.updated.swap(false, Ordering::SeqCst)
    }
}
