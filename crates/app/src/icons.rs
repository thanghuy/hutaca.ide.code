//! Icons drawn with shapes, so the app needs no icon font and stays sharp
//! at any scale.

use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Run,
    Debug,
    Stop,
    Files,
    Search,
    RunPanel,
    /// A bug: the debug view.
    Bug,
    /// A globe: the ports view.
    Globe,
    /// A flask: the Test Explorer.
    Flask,
    Copy,
    /// A box with an arrow out: open in the browser.
    External,
    Git,
    Continue,
    StepOver,
    StepInto,
    StepOut,
    Close,
    Gear,
    Clear,
    Refresh,
    Chevron,
    ChevronUp,
    ChevronRight,
    Caret,
    Dot,
    Plus,
    Terminal,
    Trash,
    NewFile,
    NewFolder,
}

pub fn paint(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s / 11.0).max(1.4), color);
    let tri = |w: f32, h: f32, cx: f32| {
        vec![pos2(cx - w / 2.0, c.y - h / 2.0), pos2(cx + w / 2.0, c.y), pos2(cx - w / 2.0, c.y + h / 2.0)]
    };
    match icon {
        Icon::Run => {
            painter.add(Shape::convex_polygon(tri(s * 0.55, s * 0.62, c.x + s * 0.04), color, Stroke::NONE));
        }
        Icon::Debug => {
            painter.add(Shape::closed_line(tri(s * 0.5, s * 0.58, c.x + s * 0.04), stroke));
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(s * 0.46)), 2.0, color);
        }
        Icon::Bug => {
            // On a 24-unit grid, as the mock-up's icon.
            let p = |x: f32, y: f32| pos2(c.x + (x - 12.0) / 24.0 * s, c.y + (y - 12.0) / 24.0 * s);
            let body = Rect::from_min_max(p(7.5, 7.5), p(16.5, 20.0));
            painter.rect_stroke(body, s * 0.2, stroke, egui::StrokeKind::Middle);
            for (a, b) in [
                ((12.0, 7.5), (12.0, 4.5)),
                ((7.5, 12.5), (3.5, 12.5)),
                ((16.5, 12.5), (20.5, 12.5)),
                ((7.8, 17.0), (4.5, 19.0)),
                ((16.2, 17.0), (19.5, 19.0)),
                ((8.5, 8.5), (5.5, 5.5)),
                ((15.5, 8.5), (18.5, 5.5)),
            ] {
                painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
            }
        }
        Icon::Globe => {
            let r = s * 0.36;
            painter.circle_stroke(c, r, stroke);
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], stroke);
            // The meridian, as an ellipse of two arcs.
            let n = 16;
            let arc = |side: f32| -> Vec<Pos2> {
                (0..=n)
                    .map(|k| {
                        let t = std::f32::consts::PI * (k as f32 / n as f32 - 0.5);
                        pos2(c.x + side * r * 0.45 * t.cos(), c.y + r * t.sin())
                    })
                    .collect()
            };
            painter.add(Shape::line(arc(1.0), stroke));
            painter.add(Shape::line(arc(-1.0), stroke));
        }
        Icon::Flask => {
            let p = |x: f32, y: f32| pos2(c.x + (x - 12.0) / 24.0 * s, c.y + (y - 12.0) / 24.0 * s);
            painter.line_segment([p(9.0, 3.0), p(15.0, 3.0)], stroke);
            painter.add(Shape::line(
                vec![
                    p(10.0, 3.0),
                    p(10.0, 9.0),
                    p(5.0, 18.0),
                    p(5.3, 20.2),
                    p(7.0, 21.0),
                    p(17.0, 21.0),
                    p(18.7, 20.2),
                    p(19.0, 18.0),
                    p(14.0, 9.0),
                    p(14.0, 3.0),
                ],
                stroke,
            ));
            painter.line_segment([p(7.5, 15.0), p(16.5, 15.0)], stroke);
        }
        Icon::Copy => {
            let back = Rect::from_min_size(pos2(c.x - s * 0.3, c.y - s * 0.3), Vec2::splat(s * 0.42));
            let front = back.translate(Vec2::splat(s * 0.18));
            painter.rect_stroke(back, 2.0, stroke, egui::StrokeKind::Middle);
            painter.rect_filled(front, 2.0, theme::BG_PANEL);
            painter.rect_stroke(front, 2.0, stroke, egui::StrokeKind::Middle);
        }
        Icon::External => {
            let h = s * 0.3;
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.02, c.y - h),
                    pos2(c.x - h, c.y - h),
                    pos2(c.x - h, c.y + h),
                    pos2(c.x + h, c.y + h),
                    pos2(c.x + h, c.y + s * 0.02),
                ],
                stroke,
            ));
            let tip = pos2(c.x + h + s * 0.04, c.y - h - s * 0.04);
            painter.line_segment([pos2(c.x - s * 0.02, c.y + s * 0.02), tip], stroke);
            painter.line_segment([tip, pos2(tip.x - s * 0.2, tip.y)], stroke);
            painter.line_segment([tip, pos2(tip.x, tip.y + s * 0.2)], stroke);
        }
        Icon::Continue => {
            painter.rect_filled(Rect::from_center_size(pos2(c.x - s * 0.26, c.y), vec2(s * 0.1, s * 0.5)), 0.0, color);
            painter.add(Shape::convex_polygon(tri(s * 0.42, s * 0.5, c.x + s * 0.08), color, Stroke::NONE));
        }
        Icon::Files => {
            let r = Rect::from_center_size(pos2(c.x, c.y + s * 0.04), vec2(s * 0.62, s * 0.48));
            painter.add(Shape::closed_line(
                vec![
                    r.left_bottom(),
                    pos2(r.left(), r.top() - s * 0.08),
                    pos2(r.left() + s * 0.22, r.top() - s * 0.08),
                    pos2(r.left() + s * 0.28, r.top()),
                    r.right_top(),
                    r.right_bottom(),
                ],
                stroke,
            ));
        }
        Icon::Search => {
            let r = s * 0.2;
            let cc = pos2(c.x - s * 0.06, c.y - s * 0.06);
            painter.circle_stroke(cc, r, stroke);
            painter.line_segment([cc + Vec2::splat(r * 0.75), cc + Vec2::splat(r * 1.9)], stroke);
        }
        Icon::RunPanel => {
            painter.add(Shape::closed_line(tri(s * 0.46, s * 0.54, c.x + s * 0.03), stroke));
        }
        Icon::Git => {
            let a = pos2(c.x - s * 0.14, c.y - s * 0.24);
            let b = pos2(c.x - s * 0.14, c.y + s * 0.24);
            let d = pos2(c.x + s * 0.16, c.y - s * 0.1);
            painter.circle_stroke(a, s * 0.07, stroke);
            painter.circle_stroke(b, s * 0.07, stroke);
            painter.circle_stroke(d, s * 0.07, stroke);
            painter.line_segment([a + vec2(0.0, s * 0.07), b - vec2(0.0, s * 0.07)], stroke);
            painter.add(Shape::line(
                vec![d + vec2(0.0, s * 0.07), pos2(d.x, c.y + s * 0.04), pos2(b.x + s * 0.06, b.y - s * 0.1)],
                stroke,
            ));
        }
        Icon::StepOver => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    pos2(c.x + t.cos() * s * 0.26, c.y + s * 0.02 + t.sin() * s * 0.22)
                })
                .collect();
            let end = *pts.last().unwrap();
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::convex_polygon(
                vec![
                    end + vec2(-s * 0.12, -s * 0.02),
                    end + vec2(s * 0.08, -s * 0.02),
                    end + vec2(-s * 0.02, s * 0.12),
                ],
                color,
                Stroke::NONE,
            ));
            painter.circle_filled(pos2(c.x, c.y + s * 0.28), s * 0.06, color);
        }
        Icon::StepInto | Icon::StepOut => {
            let down = icon == Icon::StepInto;
            let (top, bottom) = (c.y - s * 0.3, c.y + s * 0.08);
            painter.line_segment([pos2(c.x, top), pos2(c.x, bottom)], stroke);
            let (tip, base) =
                if down { (bottom + s * 0.04, bottom - s * 0.12) } else { (top - s * 0.04, top + s * 0.12) };
            painter.add(Shape::convex_polygon(
                vec![pos2(c.x - s * 0.12, base), pos2(c.x + s * 0.12, base), pos2(c.x, tip)],
                color,
                Stroke::NONE,
            ));
            painter.circle_filled(pos2(c.x, c.y + s * 0.3), s * 0.06, color);
        }
        Icon::Clear => {
            // A circle with a slash: "clear".
            let r = s * 0.25;
            painter.circle_stroke(c, r, stroke);
            let d = r * std::f32::consts::FRAC_1_SQRT_2;
            painter.line_segment([pos2(c.x - d, c.y + d), pos2(c.x + d, c.y - d)], stroke);
        }
        Icon::Close => {
            let d = s * 0.18;
            painter.line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], stroke);
            painter.line_segment([pos2(c.x - d, c.y + d), pos2(c.x + d, c.y - d)], stroke);
        }
        Icon::Gear => {
            painter.circle_stroke(c, s * 0.16, stroke);
            for i in 0..8 {
                let t = i as f32 * std::f32::consts::FRAC_PI_4;
                let dir = vec2(t.cos(), t.sin());
                painter.line_segment([c + dir * s * 0.22, c + dir * s * 0.32], stroke);
            }
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = 0.3 + 4.6 * i as f32 / 16.0;
                    pos2(c.x + t.cos() * s * 0.24, c.y + t.sin() * s * 0.24)
                })
                .collect();
            let end = *pts.last().unwrap();
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::convex_polygon(
                vec![end + vec2(-s * 0.1, -s * 0.08), end + vec2(s * 0.12, -s * 0.06), end + vec2(0.0, s * 0.12)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Chevron => {
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.18, c.y - s * 0.08),
                    pos2(c.x, c.y + s * 0.1),
                    pos2(c.x + s * 0.18, c.y - s * 0.08),
                ],
                stroke,
            ));
        }
        Icon::ChevronUp => {
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.18, c.y + s * 0.08),
                    pos2(c.x, c.y - s * 0.1),
                    pos2(c.x + s * 0.18, c.y + s * 0.08),
                ],
                stroke,
            ));
        }
        Icon::ChevronRight => {
            painter.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.08, c.y - s * 0.18),
                    pos2(c.x + s * 0.1, c.y),
                    pos2(c.x - s * 0.08, c.y + s * 0.18),
                ],
                stroke,
            ));
        }
        Icon::Caret => {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.14, c.y - s * 0.2),
                    pos2(c.x + s * 0.16, c.y),
                    pos2(c.x - s * 0.14, c.y + s * 0.2),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Dot => {
            painter.circle_filled(c, s * 0.2, color);
        }
        Icon::Plus => {
            let d = s * 0.24;
            painter.line_segment([pos2(c.x - d, c.y), pos2(c.x + d, c.y)], stroke);
            painter.line_segment([pos2(c.x, c.y - d), pos2(c.x, c.y + d)], stroke);
        }
        Icon::Terminal => {
            let r = Rect::from_center_size(c, vec2(s * 0.72, s * 0.58));
            painter.rect_stroke(r, s * 0.08, stroke, egui::StrokeKind::Middle);
            painter.add(Shape::line(
                vec![
                    pos2(r.left() + s * 0.12, r.top() + s * 0.14),
                    pos2(r.left() + s * 0.24, r.center().y),
                    pos2(r.left() + s * 0.12, r.bottom() - s * 0.14),
                ],
                stroke,
            ));
            painter.line_segment(
                [pos2(r.left() + s * 0.32, r.bottom() - s * 0.14), pos2(r.left() + s * 0.5, r.bottom() - s * 0.14)],
                stroke,
            );
        }
        Icon::NewFile | Icon::NewFolder => {
            // A page (or a folder) with a small plus at its bottom right.
            let r = Rect::from_center_size(pos2(c.x - s * 0.06, c.y), vec2(s * 0.5, s * 0.62));
            if icon == Icon::NewFile {
                let fold = s * 0.16;
                painter.add(Shape::line(
                    vec![
                        pos2(r.center().x + s * 0.02, r.bottom()),
                        r.left_bottom(),
                        r.left_top(),
                        pos2(r.right() - fold, r.top()),
                        pos2(r.right(), r.top() + fold),
                        pos2(r.right(), r.center().y - s * 0.02),
                    ],
                    stroke,
                ));
            } else {
                let r = Rect::from_center_size(pos2(c.x - s * 0.05, c.y + s * 0.02), vec2(s * 0.62, s * 0.46));
                painter.add(Shape::line(
                    vec![
                        pos2(r.center().x + s * 0.02, r.bottom()),
                        r.left_bottom(),
                        pos2(r.left(), r.top() - s * 0.08),
                        pos2(r.left() + s * 0.2, r.top() - s * 0.08),
                        pos2(r.left() + s * 0.26, r.top()),
                        r.right_top(),
                        pos2(r.right(), r.center().y - s * 0.02),
                    ],
                    stroke,
                ));
            }
            let p = pos2(c.x + s * 0.22, c.y + s * 0.22);
            let d = s * 0.14;
            painter.line_segment([pos2(p.x - d, p.y), pos2(p.x + d, p.y)], stroke);
            painter.line_segment([pos2(p.x, p.y - d), pos2(p.x, p.y + d)], stroke);
        }
        Icon::Trash => {
            let top = c.y - s * 0.2;
            painter.line_segment([pos2(c.x - s * 0.26, top), pos2(c.x + s * 0.26, top)], stroke);
            painter.line_segment([pos2(c.x - s * 0.08, top - s * 0.08), pos2(c.x + s * 0.08, top - s * 0.08)], stroke);
            painter.add(Shape::closed_line(
                vec![
                    pos2(c.x - s * 0.19, top),
                    pos2(c.x - s * 0.15, c.y + s * 0.28),
                    pos2(c.x + s * 0.15, c.y + s * 0.28),
                    pos2(c.x + s * 0.19, top),
                ],
                stroke,
            ));
        }
    }
}

/// A square, borderless icon button with a hover background.
pub fn button(ui: &mut Ui, icon: Icon, color: Color32, size: f32, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                5.0,
                if response.is_pointer_button_down_on() { theme::BG_ACTIVE } else { theme::BG_HOVER },
            );
        }
        let color = if ui.is_enabled() { color } else { theme::TEXT_FAINT };
        paint(ui.painter(), icon, rect.shrink(size * 0.12), color);
    }
    // A hand over a button that does something, as on the web.
    let response = if ui.is_enabled() { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    if tooltip.is_empty() { response } else { response.on_hover_text(tooltip) }
}

/// A small icon drawn inline, not clickable.
pub fn inline(ui: &mut Ui, icon: Icon, color: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), icon, rect, color);
    response
}

/// Same, but greyed out and inert when `enabled` is false.
pub fn button_enabled(ui: &mut Ui, enabled: bool, icon: Icon, color: Color32, size: f32, tooltip: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| button(ui, icon, color, size, tooltip)).inner
}
