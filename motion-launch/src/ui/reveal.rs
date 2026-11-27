//! The bar's showier animations, all with soft feathered edges:
//!
//! * **Wave**: a rolling ocean wave sweeps across and leaves the bar behind
//!   it, with a glowing crest. From the left, from the right, or two waves
//!   parting outwards from the centre.
//! * **Ripple**: the bar swells out like a droplet from the left, right or centre.
//! * **Bloom**: when you launch something, a soft wash of accent colour
//!   spreads out from its icon as the bar closes.
//!
//! egui can only clip to rectangles, so the shapes are drawn as meshes
//! (triangles with per-corner colours), which also gives the soft edges.

use std::f32::consts::TAU;

use eframe::egui::{epaint::Mesh, pos2, Color32, Painter, Pos2, Rect, Shape, Stroke};

use crate::config::OpenDirection;

/// How far the wave's edge swings either side of its centre line.
const WAVE_AMP: f32 = 12.0;
/// Length of one wave along the bar's height (about 1¼ waves on the closed bar).
const WAVE_LENGTH: f32 = 50.0;
/// Soft fade at the leading edge.
const FEATHER: f32 = 20.0;
/// Soft fade where the content meets the wave.
const CONTENT_FADE: f32 = 34.0;

/// One wave travelling from `start` towards `end` (x positions).
struct Span {
    start: f32,
    end: f32,
}

impl Span {
    fn sign(&self) -> f32 {
        if self.end >= self.start {
            1.0
        } else {
            -1.0
        }
    }
    fn lo(&self) -> f32 {
        self.start.min(self.end)
    }
    fn hi(&self) -> f32 {
        self.start.max(self.end)
    }
}

fn spans(panel: Rect, dir: OpenDirection) -> Vec<Span> {
    let (l, r, c) = (panel.left(), panel.right(), panel.center().x);
    match dir {
        OpenDirection::Left => vec![Span { start: l, end: r }],
        OpenDirection::Right => vec![Span { start: r, end: l }],
        OpenDirection::Centre => vec![Span { start: c, end: r }, Span { start: c, end: l }],
    }
}

/// Draws the bar's background as revealed by the wave(s). Returns the area
/// content may be drawn in (everything outside is still "under water").
#[allow(clippy::too_many_arguments)]
pub fn draw_wave(
    painter: &Painter,
    panel: Rect,
    radius: f32,
    fill: Color32,
    accent: Color32,
    t: f32,
    time: f32,
    dir: OpenDirection,
) -> Rect {
    let mut revealed_lo = f32::INFINITY;
    let mut revealed_hi = f32::NEG_INFINITY;
    for span in spans(panel, dir) {
        let s = span.sign();
        let travel = (span.end - span.start).abs() + 2.0 * WAVE_AMP + FEATHER + CONTENT_FADE;
        let front = span.start - s * (WAVE_AMP + FEATHER) + s * travel * t;
        let solid = front - s * WAVE_AMP;
        let solid_c = solid.clamp(span.lo(), span.hi());

        // 1. Everything this wave has fully passed: the ordinary rounded panel.
        let (a, b) = (span.start.min(solid_c), span.start.max(solid_c));
        if b > a {
            let clip = Rect::from_min_max(pos2(a, panel.top()), pos2(b, panel.bottom()));
            painter.with_clip_rect(clip).rect_filled(panel, radius, fill);
            revealed_lo = revealed_lo.min(a);
            revealed_hi = revealed_hi.max(b);
        }

        // 2. The wave body with a feathered leading edge, plus a glow on its crest.
        let rows = 32;
        let mut body = Mesh::default();
        let mut glow = Mesh::default();
        let mut crest: Vec<Pos2> = Vec::new();
        for k in 0..=rows {
            let y = panel.top() + panel.height() * k as f32 / rows as f32;
            let (row_lo, row_hi) = row_span(panel, radius, y);
            let (lo, hi) = (span.lo().max(row_lo), span.hi().min(row_hi));
            let swing = (TAU * (y - panel.top()) / WAVE_LENGTH + time * 4.0).sin();
            let wave_x = front + s * WAVE_AMP * swing;
            // Clamp in the direction of travel so the three points stay in order.
            let along = |x: f32, from: f32| if s > 0.0 { x.clamp(from, hi.max(from)) } else { x.clamp(lo.min(from), from) };
            let x0 = solid.clamp(lo, hi.max(lo));
            let x1 = along(wave_x, x0);
            let x2 = along(wave_x + s * FEATHER, x1);
            body.colored_vertex(pos2(x0, y), fill);
            body.colored_vertex(pos2(x1, y), fill);
            body.colored_vertex(pos2(x2, y), Color32::TRANSPARENT);

            let on_bar = wave_x > lo && wave_x < hi;
            let c = pos2(wave_x.clamp(lo, hi.max(lo)), y);
            if on_bar {
                crest.push(c);
            } else if crest.len() > 1 {
                painter.add(Shape::line(std::mem::take(&mut crest), Stroke::new(2.0, accent.gamma_multiply(0.7))));
            } else {
                crest.clear();
            }
            let strength = if on_bar { 1.0 } else { 0.0 };
            glow.colored_vertex(pos2((c.x - s * 14.0).clamp(lo, hi.max(lo)), y), Color32::TRANSPARENT);
            glow.colored_vertex(c, accent.gamma_multiply(0.30 * strength));
            glow.colored_vertex(pos2((c.x + s * 10.0).clamp(lo, hi.max(lo)), y), Color32::TRANSPARENT);

            if k > 0 {
                let (a, b) = ((k as u32 - 1) * 3, k as u32 * 3);
                for m in [&mut body, &mut glow] {
                    m.add_triangle(a, a + 1, b + 1);
                    m.add_triangle(a, b + 1, b);
                    m.add_triangle(a + 1, a + 2, b + 2);
                    m.add_triangle(a + 1, b + 2, b + 1);
                }
            }
        }
        painter.add(Shape::mesh(body));
        painter.add(Shape::mesh(glow));
        if crest.len() > 1 {
            painter.add(Shape::line(crest, Stroke::new(2.0, accent.gamma_multiply(0.7))));
        }
    }
    if revealed_hi > revealed_lo {
        Rect::from_min_max(pos2(revealed_lo, panel.top()), pos2(revealed_hi, panel.bottom()))
    } else {
        Rect::NOTHING
    }
}

/// Softens the edges of the content area that are still being revealed, so
/// content fades into the wave/ripple instead of being cut off sharply.
/// Draw this after the content.
pub fn draw_content_fade(painter: &Painter, panel: Rect, area: Rect, fill: Color32) {
    if !area.is_positive() || area.width() >= panel.width() - 1.0 {
        return;
    }
    let clip = painter.with_clip_rect(area);
    let band = (area.width() * 0.3).min(CONTENT_FADE);
    // Only fade the sides that haven't reached the bar's edge yet.
    let mut edges = Vec::new();
    if area.left() > panel.left() + 0.5 {
        edges.push((area.left(), area.left() + band));
    }
    if area.right() < panel.right() - 0.5 {
        edges.push((area.right(), area.right() - band));
    }
    for (from, to) in edges {
        let mut m = Mesh::default();
        m.colored_vertex(pos2(from, panel.top()), fill);
        m.colored_vertex(pos2(to, panel.top()), Color32::TRANSPARENT);
        m.colored_vertex(pos2(to, panel.bottom()), Color32::TRANSPARENT);
        m.colored_vertex(pos2(from, panel.bottom()), fill);
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        clip.add(Shape::mesh(m));
    }
}

/// Where the ripple starts.
pub fn ripple_centre(panel: Rect, search_height: f32, dir: OpenDirection) -> Pos2 {
    let x = match dir {
        OpenDirection::Left => panel.left() + 40.0,
        OpenDirection::Right => panel.right() - 40.0,
        OpenDirection::Centre => panel.center().x,
    };
    pos2(x, panel.top() + search_height / 2.0)
}

/// The oval's half-width and half-height at progress `t`.
fn ripple_radii(panel: Rect, radius: f32, centre: Pos2, t: f32) -> (f32, f32) {
    // Height fills early, width keeps spreading: a droplet widening into the bar.
    let ry = (panel.height() * 0.9) * super::anim::ease_out_cubic((t * 1.7).min(1.0)) + 4.0;
    let reach = (centre.x - panel.left()).max(panel.right() - centre.x);
    let rx = (reach + radius + 24.0) * t + 6.0;
    (rx, ry)
}

/// Area the content may be drawn in while the ripple spreads (inside the oval, roughly).
pub fn ripple_content_clip(panel: Rect, radius: f32, centre: Pos2, t: f32) -> Rect {
    let (rx, ry) = ripple_radii(panel, radius, centre, t);
    // The widest part of the oval that is still at full height.
    let inner = rx * (1.0 - (panel.height() / 2.0 / ry).min(1.0).powi(2)).sqrt();
    Rect::from_min_max(pos2(centre.x - inner, panel.top()), pos2(centre.x + inner, panel.bottom())).intersect(panel)
}

/// Draws the bar's background as an oval swelling out from `centre` (a
/// circle would look like a plain wipe on such a wide, short bar), with a
/// soft glowing ring on its edge.
pub fn draw_ripple(painter: &Painter, panel: Rect, radius: f32, fill: Color32, accent: Color32, centre: Pos2, t: f32) {
    let (rx, ry) = ripple_radii(panel, radius, centre, t);
    let oval = |a: f32| pos2(centre.x + rx * a.cos(), centre.y + ry * a.sin());

    // The oval, trimmed to the bar's rounded shape (both convex, so the result is too).
    let points: Vec<Pos2> = (0..96)
        .map(|i| clamp_to_rounded_rect(oval(i as f32 / 96.0 * TAU), panel, radius))
        .collect();
    painter.add(Shape::convex_polygon(points, fill, Stroke::NONE));

    // Ring: bright edge plus a wide soft halo, fading out as it finishes.
    let clip = painter.with_clip_rect(panel);
    let ring: Vec<Pos2> = (0..96).map(|i| oval(i as f32 / 96.0 * TAU)).collect();
    let fade = 1.0 - t;
    clip.add(Shape::closed_line(ring.clone(), Stroke::new(12.0, accent.gamma_multiply(0.12 * fade))));
    clip.add(Shape::closed_line(ring, Stroke::new(2.0, accent.gamma_multiply(0.8 * fade))));
}

/// The soft accent wash that spreads from a launched result's icon.
pub fn draw_bloom(painter: &Painter, panel: Rect, centre: Pos2, u: f32, accent: Color32) {
    if !(0.0..1.0).contains(&u) {
        return;
    }
    let clip = painter.with_clip_rect(panel);
    let e = super::anim::ease_out_cubic(u);
    let r = 18.0 + e * (panel.width() * 1.05);
    let fade = 1.0 - u;
    // Filled disc with a feathered rim: a mesh fan from the centre.
    let mut m = Mesh::default();
    m.colored_vertex(centre, accent.gamma_multiply(0.20 * fade));
    let n = 64;
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let dir = eframe::egui::vec2(a.cos(), a.sin());
        m.colored_vertex(centre + dir * r, accent.gamma_multiply(0.14 * fade));
        m.colored_vertex(centre + dir * (r + 26.0), Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let (a, b) = (1 + i * 2, 1 + (i + 1) * 2);
        m.add_triangle(0, a, b);
        m.add_triangle(a, a + 1, b + 1);
        m.add_triangle(a, b + 1, b);
    }
    clip.add(Shape::mesh(m));
    clip.circle_stroke(centre, r, Stroke::new(2.0, accent.gamma_multiply(0.55 * fade)));
}

/// Left/right edge of the rounded bar at height `y`.
fn row_span(panel: Rect, radius: f32, y: f32) -> (f32, f32) {
    let r = radius.min(panel.height() / 2.0);
    let dy = if y < panel.top() + r {
        panel.top() + r - y
    } else if y > panel.bottom() - r {
        y - (panel.bottom() - r)
    } else {
        0.0
    };
    let inset = r - (r * r - dy * dy).max(0.0).sqrt();
    (panel.left() + inset, panel.right() - inset)
}

/// Moves `p` inside the rounded rectangle (onto its edge if it was outside).
fn clamp_to_rounded_rect(p: Pos2, panel: Rect, radius: f32) -> Pos2 {
    let r = radius.min(panel.height() / 2.0).min(panel.width() / 2.0);
    let q = pos2(p.x.clamp(panel.left(), panel.right()), p.y.clamp(panel.top(), panel.bottom()));
    let corner = pos2(
        q.x.clamp(panel.left() + r, panel.right() - r),
        q.y.clamp(panel.top() + r, panel.bottom() - r),
    );
    let d = q - corner;
    if d.length() > r {
        corner + d.normalized() * r
    } else {
        q
    }
}
