//! Windows' System Media Transport Controls: the same "what's playing"
//! information Windows shows in its volume flyout and lock screen.

use std::sync::Arc;

use eframe::egui::ColorImage;
use windows::core::Interface;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
    ExifOrientationMode,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::IRandomAccessStream;

use super::{MediaBackend, NowPlaying};

/// Album art is decoded at this size (big enough for a sharp 32 pt icon at 200%).
const ART_PX: u32 = 96;

pub struct SmtcBackend {
    manager: Option<Manager>,
    /// The last decoded album art and the track it belongs to.
    art_cache: Option<(String, Arc<ColorImage>)>,
}

impl SmtcBackend {
    pub fn new() -> Self {
        Self {
            manager: None,
            art_cache: None,
        }
    }

    fn manager(&mut self) -> Option<&Manager> {
        if self.manager.is_none() {
            self.manager = Manager::RequestAsync().ok()?.join().ok();
        }
        self.manager.as_ref()
    }

    /// MotionMusic's session if it has one, otherwise whatever Windows thinks is current.
    fn session(&mut self) -> Option<Session> {
        let manager = self.manager()?;
        if let Ok(sessions) = manager.GetSessions() {
            for s in &sessions {
                let id = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                if is_motion_music(&id) {
                    return Some(s);
                }
            }
        }
        manager.GetCurrentSession().ok()
    }

    fn art(&mut self, key: &str, props: &Properties) -> Option<Arc<ColorImage>> {
        if let Some((k, img)) = &self.art_cache {
            if k == key {
                return Some(img.clone());
            }
        }
        let img = Arc::new(decode_thumbnail(props)?);
        self.art_cache = Some((key.to_string(), img.clone()));
        Some(img)
    }
}

impl MediaBackend for SmtcBackend {
    fn now_playing(&mut self) -> Option<NowPlaying> {
        let session = self.session()?;
        let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
        let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
        let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();
        let app_id = session.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
        let playing = session
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .is_ok_and(|s| s == Status::Playing);
        if title.is_empty() && artist.is_empty() {
            return None;
        }
        let art_key = format!("{app_id}|{title}|{artist}");
        let art = self.art(&art_key, &props);
        Some(NowPlaying {
            title: if title.is_empty() { "Unknown track".into() } else { title },
            artist,
            album,
            app_name: friendly_app_name(&app_id),
            app_id,
            playing,
            art,
            art_key,
        })
    }

    fn play_pause(&mut self) -> bool {
        self.session()
            .and_then(|s| s.TryTogglePlayPauseAsync().ok()?.join().ok())
            .unwrap_or(false)
    }

    fn next(&mut self) -> bool {
        self.session()
            .and_then(|s| s.TrySkipNextAsync().ok()?.join().ok())
            .unwrap_or(false)
    }

    fn previous(&mut self) -> bool {
        self.session()
            .and_then(|s| s.TrySkipPreviousAsync().ok()?.join().ok())
            .unwrap_or(false)
    }
}

/// Decodes the track's thumbnail into a small RGBA image.
fn decode_thumbnail(props: &Properties) -> Option<ColorImage> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let stream: IRandomAccessStream = stream.cast().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
    let (w, h) = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
    if w == 0 || h == 0 {
        return None;
    }
    // Scale the long side to ART_PX, keeping the shape.
    let scale = ART_PX as f32 / w.max(h) as f32;
    let (sw, sh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(sw).ok()?;
    transform.SetScaledHeight(sh).ok()?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant).ok()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .join()
        .ok()?
        .DetachPixelData()
        .ok()?;
    if pixels.len() < (sw * sh * 4) as usize {
        return None;
    }
    Some(ColorImage::from_rgba_premultiplied([sw as usize, sh as usize], &pixels[..(sw * sh * 4) as usize]))
}

/// "Motion Music v20.1.exe", "MotionMusic.exe", "spotifast.exe", ...
pub fn is_motion_music(app_id: &str) -> bool {
    let squashed: String = app_id.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    squashed.contains("motionmusic") || squashed.contains("spotifast")
}

/// "Spotify.exe" -> "Spotify", "308046B0AF4A39CB" -> "Firefox", ...
pub fn friendly_app_name(app_id: &str) -> String {
    if is_motion_music(app_id) {
        return "MotionMusic".into();
    }
    let lower = app_id.to_lowercase();
    const KNOWN: [(&str, &str); 9] = [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("308046b0af4a39cb", "Firefox"),
        ("firefox", "Firefox"),
        ("zunemusic", "Media Player"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vlc", "VLC"),
    ];
    if let Some((_, name)) = KNOWN.iter().find(|(k, _)| lower.contains(k)) {
        return name.to_string();
    }
    let path_part = app_id.rsplit('\\').next().unwrap_or(app_id);
    // A program: "Some Player v2.1.exe" -> "Some Player v2.1" (keep its own name as-is).
    if lower.ends_with(".exe") {
        return path_part[..path_part.len() - 4].to_string();
    }
    // A Store app id: "Company.App_hash!App" -> "App"
    let base = path_part.split('!').next().unwrap_or(path_part);
    let base = base.split('_').next().unwrap_or(base);
    let base = base.rsplit('.').next().unwrap_or(base);
    if base.is_empty() {
        "Media".into()
    } else {
        base.to_string()
    }
}

/// Which .exe owns this app id, if we can tell (for bringing it to the front).
pub fn exe_for(app_id: &str) -> Option<String> {
    let lower = app_id.to_lowercase();
    if lower.ends_with(".exe") {
        return Some(lower.rsplit('\\').next().unwrap_or(&lower).to_string());
    }
    const KNOWN: [(&str, &str); 5] = [
        ("chrome", "chrome.exe"),
        ("msedge", "msedge.exe"),
        ("308046b0af4a39cb", "firefox.exe"),
        ("brave", "brave.exe"),
        ("opera", "opera.exe"),
    ];
    KNOWN.iter().find(|(k, _)| lower.contains(k)).map(|(_, e)| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_names() {
        assert_eq!(friendly_app_name("Spotify.exe"), "Spotify");
        assert_eq!(friendly_app_name("308046B0AF4A39CB"), "Firefox");
        assert_eq!(friendly_app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "Media Player");
        assert_eq!(friendly_app_name("SomeVendor.CoolPlayer_abc123!App"), "CoolPlayer");
        assert_eq!(friendly_app_name("Motion Music v20.1.exe"), "MotionMusic");
        assert_eq!(friendly_app_name("Some Player v2.1.exe"), "Some Player v2.1");
        assert!(is_motion_music("Motion Music v20.1.exe"));
        assert!(!is_motion_music("Spotify.exe"));
        assert_eq!(exe_for("Motion Music v20.1.exe").as_deref(), Some("motion music v20.1.exe"));
        assert_eq!(exe_for("Spotify.exe").as_deref(), Some("spotify.exe"));
        assert_eq!(exe_for("Chrome").as_deref(), Some("chrome.exe"));
    }
}
