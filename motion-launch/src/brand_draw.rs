//! Draws the MotionLaunch logo: a rounded violet-to-blue square with a white
//! search glyph. Plain Rust with no dependencies, so it's shared by the app
//! (tray and window icons) and by `build.rs` (the .exe's icon file).

/// RGBA pixels (straight alpha), `size` x `size`.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];

    let top_left = [139.0, 92.0, 246.0];
    let bottom_right = [59.0, 130.0, 246.0];

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // Rounded square (signed distance, in pixels).
            let half = s * 0.5;
            let r = s * 0.24;
            let qx = (px - half).abs() - (half - r);
            let qy = (py - half).abs() - (half - r);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let bg_alpha = (0.5 - outside).clamp(0.0, 1.0);
            if bg_alpha <= 0.0 {
                continue;
            }

            let t = ((px + py) / (2.0 * s)).clamp(0.0, 1.0);
            let mut col = [0.0f32; 3];
            for i in 0..3 {
                col[i] = top_left[i] + (bottom_right[i] - top_left[i]) * t;
            }

            // Search glyph: ring + handle.
            let c = (s * 0.44, s * 0.44);
            let ring_r = s * 0.19;
            let ring_w = s * 0.075;
            let d_ring = (((px - c.0).powi(2) + (py - c.1).powi(2)).sqrt() - ring_r).abs() - ring_w * 0.5;
            let d_handle = segment_distance((px, py), (s * 0.585, s * 0.585), (s * 0.73, s * 0.73)) - s * 0.045;
            let d = d_ring.min(d_handle);
            let fg = (0.5 - d).clamp(0.0, 1.0);

            for v in col.iter_mut() {
                *v += (255.0 - *v) * fg;
            }

            let i = ((y * size + x) * 4) as usize;
            out[i] = col[0] as u8;
            out[i + 1] = col[1] as u8;
            out[i + 2] = col[2] as u8;
            out[i + 3] = (bg_alpha * 255.0) as u8;
        }
    }
    out
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (pax, pay) = (p.0 - a.0, p.1 - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}
