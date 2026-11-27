//! Gives MotionLaunch.exe its icon and version details (shown in Explorer,
//! Task Manager and Windows' startup apps list).
//!
//! The icon is drawn by the same code as the tray icon (`src/brand_draw.rs`),
//! so the two can never drift apart.

#[path = "src/brand_draw.rs"]
mod brand_draw;

use std::io::Write;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/brand_draw.rs");
    println!("cargo:rerun-if-changed=build.rs");

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico_path = out.join("MotionLaunch.ico");
    std::fs::write(&ico_path, build_ico(&[16, 20, 24, 32, 40, 48, 64, 96, 128, 256])).expect("write icon");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set("FileDescription", "MotionLaunch");
        res.set("ProductName", "MotionLaunch");
        res.set("CompanyName", "Motion");
        res.set("InternalName", "MotionLaunch");
        res.set("OriginalFilename", "MotionLaunch.exe");
        res.compile().expect("embed icon and version info");
    }
}

/// An .ico file holding the logo at each size, as 32-bit images with alpha.
fn build_ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bmp_entry(s)).collect();
    let mut ico = Vec::new();
    // ICONDIR
    ico.write_all(&0u16.to_le_bytes()).unwrap();
    ico.write_all(&1u16.to_le_bytes()).unwrap(); // type: icon
    ico.write_all(&(sizes.len() as u16).to_le_bytes()).unwrap();
    // ICONDIRENTRY for each size
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let dim = if s >= 256 { 0u8 } else { s as u8 }; // 0 means 256
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.write_all(&1u16.to_le_bytes()).unwrap(); // colour planes
        ico.write_all(&32u16.to_le_bytes()).unwrap(); // bits per pixel
        ico.write_all(&(img.len() as u32).to_le_bytes()).unwrap();
        ico.write_all(&offset.to_le_bytes()).unwrap();
        offset += img.len() as u32;
    }
    for img in images {
        ico.extend_from_slice(&img);
    }
    ico
}

/// One icon image: BITMAPINFOHEADER + bottom-up BGRA pixels + an (empty) AND mask.
fn bmp_entry(size: u32) -> Vec<u8> {
    let rgba = brand_draw::icon_rgba(size);
    let mut v = Vec::new();
    let header: [u32; 10] = [40, size, size * 2, 0, 0, 0, 0, 0, 0, 0];
    v.write_all(&header[0].to_le_bytes()).unwrap(); // biSize
    v.write_all(&(header[1] as i32).to_le_bytes()).unwrap(); // biWidth
    v.write_all(&(header[2] as i32).to_le_bytes()).unwrap(); // biHeight (colour + mask)
    v.write_all(&1u16.to_le_bytes()).unwrap(); // biPlanes
    v.write_all(&32u16.to_le_bytes()).unwrap(); // biBitCount
    v.write_all(&0u32.to_le_bytes()).unwrap(); // BI_RGB
    v.write_all(&(size * size * 4).to_le_bytes()).unwrap(); // biSizeImage
    v.write_all(&[0u8; 16]).unwrap(); // resolution + palette fields
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // AND mask: 1 bit per pixel, rows padded to 4 bytes. All zero: alpha does the work.
    let row = (size.div_ceil(32) * 4) as usize;
    v.extend(std::iter::repeat_n(0u8, row * size as usize));
    v
}
