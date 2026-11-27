//! Little vector icons for results that don't have an app icon
//! (calculator, web, links). Drawn in the theme's accent colour.

use eframe::egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

use std::f32::consts::{PI, TAU};

use crate::providers::Glyph;

/// Draws `glyph` centred in `rect` on a soft accent-tinted tile.
pub fn draw(painter: &Painter, rect: Rect, glyph: Glyph, accent: Color32, tile: Color32) {
    painter.rect_filled(rect, CornerRadius::same(8), tile);
    let c = rect.center();
    let s = Stroke::new(1.8, accent);
    match glyph {
        Glyph::Calculator => {
            let body = Rect::from_center_size(c, vec2(16.0, 20.0));
            painter.rect_stroke(body, CornerRadius::same(3), s, StrokeKind::Middle);
            let screen = Rect::from_min_size(body.min + vec2(3.5, 3.5), vec2(9.0, 4.0));
            painter.rect_filled(screen, CornerRadius::same(1), accent);
            for row in 0..2 {
                for col in 0..3 {
                    let p = pos2(body.left() + 4.0 + col as f32 * 4.0, body.top() + 11.5 + row as f32 * 4.0);
                    painter.circle_filled(p, 1.2, accent);
                }
            }
        }
        Glyph::Globe => {
            let r = 9.0;
            painter.circle_stroke(c, r, s);
            painter.add(Shape::line(ellipse(c, r * 0.45, r), s));
            painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], s);
            let lat = r * 0.55;
            let w = (r * r - lat * lat).sqrt();
            painter.line_segment([pos2(c.x - w, c.y - lat), pos2(c.x + w, c.y - lat)], Stroke::new(1.3, accent));
            painter.line_segment([pos2(c.x - w, c.y + lat), pos2(c.x + w, c.y + lat)], Stroke::new(1.3, accent));
        }
        Glyph::Play => {
            let tri = vec![c + vec2(-4.5, -7.0), c + vec2(7.5, 0.0), c + vec2(-4.5, 7.0)];
            painter.add(Shape::convex_polygon(tri, accent, Stroke::NONE));
        }
        Glyph::Book => {
            // Open book
            let l = vec![c + vec2(-1.0, -6.0), c + vec2(-9.0, -7.5), c + vec2(-9.0, 6.5), c + vec2(-1.0, 8.0)];
            let r = vec![c + vec2(1.0, -6.0), c + vec2(9.0, -7.5), c + vec2(9.0, 6.5), c + vec2(1.0, 8.0)];
            painter.add(Shape::closed_line(l, s));
            painter.add(Shape::closed_line(r, s));
        }
        Glyph::Code => {
            painter.add(Shape::line(vec![c + vec2(-4.0, -6.0), c + vec2(-9.5, 0.0), c + vec2(-4.0, 6.0)], s));
            painter.add(Shape::line(vec![c + vec2(4.0, -6.0), c + vec2(9.5, 0.0), c + vec2(4.0, 6.0)], s));
            painter.line_segment([c + vec2(1.8, -8.0), c + vec2(-1.8, 8.0)], s);
        }
        Glyph::Link => {
            // Arrow leaving a box
            let b = Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(14.0, 14.0));
            painter.add(Shape::line(
                vec![pos2(b.left() + 7.0, b.top()), b.left_top(), b.left_bottom(), b.right_bottom(), pos2(b.right(), b.bottom() - 7.0)],
                s,
            ));
            let tip = c + vec2(8.0, -8.0);
            painter.line_segment([c + vec2(0.0, 0.0), tip], s);
            painter.add(Shape::line(vec![tip + vec2(-6.0, 0.0), tip, tip + vec2(0.0, 6.0)], s));
        }
        Glyph::Lock => {
            let body = Rect::from_center_size(c + vec2(0.0, 3.5), vec2(15.0, 11.0));
            painter.rect_filled(body, CornerRadius::same(2), accent);
            let mut shackle = vec![pos2(c.x - 4.5, body.top())];
            shackle.extend(arc(c + vec2(0.0, -3.0), 4.5, PI, TAU));
            shackle.push(pos2(c.x + 4.5, body.top()));
            painter.add(Shape::line(shackle, s));
            painter.circle_filled(body.center(), 1.6, tile);
        }
        Glyph::Moon => {
            painter.circle_filled(c, 8.5, accent);
            painter.circle_filled(c + vec2(4.5, -3.5), 7.5, tile);
        }
        Glyph::Restart => {
            let points = arc(c, 7.5, -PI * 0.35, PI * 1.45);
            let end = *points.last().unwrap();
            painter.add(Shape::line(points, s));
            // Arrow head at the end of the arc, pointing clockwise.
            painter.add(Shape::convex_polygon(
                vec![end + vec2(-1.0, -4.5), end + vec2(4.5, 0.5), end + vec2(-2.5, 3.0)],
                accent,
                Stroke::NONE,
            ));
        }
        Glyph::Power => {
            painter.add(Shape::line(arc(c + vec2(0.0, 1.0), 8.0, -PI * 0.3, PI * 1.3), s));
            painter.line_segment([c + vec2(0.0, -8.5), c + vec2(0.0, 0.5)], s);
        }
        Glyph::SignOut => {
            painter.add(Shape::line(
                vec![c + vec2(1.0, -8.0), c + vec2(-8.0, -8.0), c + vec2(-8.0, 8.0), c + vec2(1.0, 8.0)],
                s,
            ));
            painter.line_segment([c + vec2(-3.0, 0.0), c + vec2(9.0, 0.0)], s);
            painter.add(Shape::line(vec![c + vec2(5.0, -4.0), c + vec2(9.0, 0.0), c + vec2(5.0, 4.0)], s));
        }
        Glyph::Trash => {
            painter.line_segment([c + vec2(-8.5, -5.5), c + vec2(8.5, -5.5)], s);
            painter.add(Shape::line(vec![c + vec2(-3.0, -5.5), c + vec2(-2.5, -8.5), c + vec2(2.5, -8.5), c + vec2(3.0, -5.5)], s));
            painter.add(Shape::closed_line(
                vec![c + vec2(-6.5, -5.5), c + vec2(6.5, -5.5), c + vec2(5.2, 9.0), c + vec2(-5.2, 9.0)],
                s,
            ));
            for x in [-2.3, 2.3] {
                painter.line_segment([c + vec2(x, -2.0), c + vec2(x * 0.9, 5.5)], Stroke::new(1.4, accent));
            }
        }
        Glyph::Snippet => {
            // A note with lines of text
            let page = Rect::from_center_size(c, vec2(15.0, 18.0));
            painter.rect_stroke(page, CornerRadius::same(3), s, StrokeKind::Middle);
            for (i, w) in [9.0, 9.0, 6.0].iter().enumerate() {
                let y = page.top() + 5.0 + i as f32 * 4.0;
                painter.line_segment([pos2(page.left() + 3.5, y), pos2(page.left() + 3.5 + w, y)], Stroke::new(1.5, accent));
            }
        }
        Glyph::Terminal => {
            // >_
            painter.add(Shape::line(vec![c + vec2(-8.0, -6.0), c + vec2(-2.0, 0.0), c + vec2(-8.0, 6.0)], s));
            painter.line_segment([c + vec2(0.0, 7.0), c + vec2(8.5, 7.0)], s);
        }
        Glyph::Pause => {
            for x in [-4.0, 4.0] {
                painter.rect_filled(Rect::from_center_size(c + vec2(x, 0.0), vec2(4.0, 14.0)), CornerRadius::same(1), accent);
            }
        }
        Glyph::Next | Glyph::Previous => {
            // ▶| or |◀
            let dir = if glyph == Glyph::Next { 1.0 } else { -1.0 };
            let tri = vec![c + vec2(-6.0 * dir, -6.5), c + vec2(4.0 * dir, 0.0), c + vec2(-6.0 * dir, 6.5)];
            painter.add(Shape::convex_polygon(tri, accent, Stroke::NONE));
            painter.rect_filled(Rect::from_center_size(c + vec2(6.5 * dir, 0.0), vec2(2.6, 13.0)), CornerRadius::same(1), accent);
        }
        Glyph::Music => {
            // ♪ note
            painter.circle_filled(c + vec2(-3.5, 5.5), 3.6, accent);
            painter.line_segment([c + vec2(-0.2, 5.5), c + vec2(-0.2, -8.0)], Stroke::new(2.0, accent));
            painter.add(Shape::line(vec![c + vec2(-0.2, -8.0), c + vec2(6.5, -5.5), c + vec2(6.5, -2.0)], Stroke::new(2.0, accent)));
        }
        Glyph::Gear => {
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment([c + d * 6.0, c + d * 9.5], Stroke::new(3.0, accent));
            }
            painter.circle_stroke(c, 6.5, Stroke::new(2.0, accent));
            painter.circle_stroke(c, 2.6, Stroke::new(1.8, accent));
        }
    }
}

/// Points along a circle from angle `a0` to `a1` (radians, clockwise on screen).
fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let steps = 28;
    (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

fn ellipse(c: Pos2, rx: f32, ry: f32) -> Vec<Pos2> {
    (0..=32)
        .map(|i| {
            let a = i as f32 / 32.0 * std::f32::consts::TAU;
            pos2(c.x + rx * a.cos(), c.y + ry * a.sin())
        })
        .collect()
}

/// A tick mark, for the "Copied" confirmation.
pub fn tick(painter: &Painter, c: Pos2, size: f32, color: Color32) {
    let s = Stroke::new(2.2, color);
    painter.add(Shape::line(
        vec![c + vec2(-0.45, 0.0) * size, c + vec2(-0.12, 0.33) * size, c + vec2(0.5, -0.35) * size],
        s,
    ));
}
