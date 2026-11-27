//! Icons for results, fetched from the Windows shell on a background thread
//! and only for results you actually see (keeps memory low).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};

use crate::{shell, window::wide};

pub struct IconCache {
    textures: HashMap<String, TextureHandle>,
    requested: HashSet<String>,
    tx: Sender<(String, u32)>,
    rx: Receiver<(String, Option<ColorImage>)>,
}

impl IconCache {
    pub fn new(ctx: &egui::Context) -> Self {
        let (req_tx, req_rx) = channel::<(String, u32)>();
        let (res_tx, res_rx) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                shell::init_com();
                for (key, px) in req_rx {
                    let img = load_shell_icon(&key, px);
                    if res_tx.send((key, img)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self {
            textures: HashMap::new(),
            requested: HashSet::new(),
            tx: req_tx,
            rx: res_rx,
        }
    }

    /// Moves finished icons onto the GPU. Call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((key, img)) = self.rx.try_recv() {
            if let Some(img) = img {
                let tex = ctx.load_texture(format!("icon:{key}"), img, TextureOptions::LINEAR);
                self.textures.insert(key, tex);
            }
        }
    }

    /// A picture a provider already has (e.g. album art), uploaded once per `key`.
    pub fn image(&mut self, ctx: &egui::Context, key: &str, image: &ColorImage) -> egui::TextureId {
        let key = format!("img:{key}");
        if let Some(t) = self.textures.get(&key) {
            return t.id();
        }
        // Only the latest few pictures are worth keeping.
        let old: Vec<String> = self.textures.keys().filter(|k| k.starts_with("img:")).cloned().collect();
        if old.len() > 8 {
            for k in old {
                self.textures.remove(&k);
            }
        }
        let tex = ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR);
        let id = tex.id();
        self.textures.insert(key, tex);
        id
    }

    /// Returns the icon if it's ready, otherwise queues it (at `px` pixels square).
    pub fn get(&mut self, key: &str, px: u32) -> Option<&TextureHandle> {
        if !self.requested.contains(key) {
            self.requested.insert(key.to_string());
            let _ = self.tx.send((key.to_string(), px));
        }
        self.textures.get(key)
    }
}

/// Asks the shell for the icon of a path or `shell:AppsFolder\...` item.
fn load_shell_icon(key: &str, px: u32) -> Option<ColorImage> {
    let name = wide(key);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).ok()?;
        let size = SIZE { cx: px as i32, cy: px as i32 };
        let hbmp = factory.GetImage(size, SIIGBF_ICONONLY).ok()?;

        let mut bmp = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut _),
        );
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }
        let (w, h) = (bmp.bmWidth, bmp.bmHeight);

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            hbmp,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        if lines == 0 {
            return None;
        }

        // BGRA -> RGBA. Some old icons have no alpha at all; treat those as opaque.
        let has_alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some(ColorImage::from_rgba_premultiplied([w as usize, h as usize], &pixels))
    }
}
