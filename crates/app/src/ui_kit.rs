#![allow(dead_code)]

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontFamily, FontId, Layout, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use eframe::egui::epaint::Shadow;

use crate::theme;

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn shadow_soft() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: if theme::dark() {
            Color32::from_black_alpha(70)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 26)
        },
    }
}

pub fn shadow_strong() -> Shadow {
    Shadow {
        offset: [0, 12],
        blur: 30,
        spread: 0,
        color: if theme::dark() {
            Color32::from_black_alpha(110)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 42)
        },
    }
}

pub fn text(
    ui: &mut Ui,
    value: impl Into<String>,
    size: f32,
    is_bold: bool,
    color: Color32,
) -> Response {
    let mut rich = RichText::new(value.into()).size(size).color(color);
    if is_bold {
        rich = rich.family(bold_family());
    }
    ui.label(rich)
}

pub fn text_color(alpha: u8) -> Color32 {
    theme::fg().linear_multiply(alpha as f32 / 255.0)
}

pub fn fade(color: Color32, opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        ((color.a() as f32) * opacity.clamp(0.0, 1.0)).round() as u8,
    )
}

pub fn paint_dashed_rounded_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke: Stroke,
) {
    let path = rounded_rect_path(rect, radius);
    painter.extend(Shape::dashed_line(&path, stroke, 5.0, 4.0));
}

pub fn rounded_rect_path(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let mut points = Vec::new();
    let corners = [
        (rect.left() + r, rect.top() + r, std::f32::consts::PI, 1.5 * std::f32::consts::PI),
        (rect.right() - r, rect.top() + r, 1.5 * std::f32::consts::PI, 2.0 * std::f32::consts::PI),
        (rect.right() - r, rect.bottom() - r, 0.0, 0.5 * std::f32::consts::PI),
        (rect.left() + r, rect.bottom() - r, 0.5 * std::f32::consts::PI, std::f32::consts::PI),
    ];
    for (cx, cy, start, end) in corners {
        let steps = 5;
        for index in 0..=steps {
            let t = index as f32 / steps as f32;
            let angle = start + (end - start) * t;
            points.push(Pos2::new(cx + angle.cos() * r, cy + angle.sin() * r));
        }
    }
    points.push(points[0]);
    points
}

// ---------------- 图标 ----------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    CalendarDays,
    Inbox,
    Play,
    Check,
    Pause,
    ClipboardList,
    Plus,
    CircleDashed,
    Pin,
    Pencil,
    Archive,
    Sparkles,
    Settings,
    Settings2,
    Search,
    Download,
    X,
    CheckSquare,
    UserRound,
    Image,
    ListChecks,
    AlertTriangle,
    Clock,
    RotateCcw,
    Trash2,
    Bell,
    Repeat,
    ArrowUp,
    ArrowDown,
    ChevronRight,
    ChevronDown,
    ExternalLink,
    Info,
}

fn p(rect: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        rect.left() + x / 24.0 * rect.width(),
        rect.top() + y / 24.0 * rect.height(),
    )
}

fn stroke_line(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32, width: f32) {
    painter.line_segment([a, b], Stroke::new(width, color));
    painter.circle_filled(a, width * 0.5, color);
    painter.circle_filled(b, width * 0.5, color);
}

fn polyline(
    painter: &egui::Painter,
    rect: Rect,
    points: &[(f32, f32)],
    color: Color32,
    width: f32,
    closed: bool,
    round_caps: bool,
) {
    if points.len() < 2 {
        return;
    }
    let mut pts: Vec<Pos2> = points.iter().map(|(x, y)| p(rect, *x, *y)).collect();
    if closed {
        pts.push(pts[0]);
    }
    painter.add(Shape::line(pts.clone(), Stroke::new(width, color)));
    if round_caps {
        for point in [pts[0], *pts.last().unwrap()] {
            painter.circle_filled(point, width * 0.5, color);
        }
    }
}

fn circle_outline(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, width: f32) {
    painter.circle_stroke(center, radius, Stroke::new(width, color));
}

fn arc_points(
    rect: Rect,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_deg: f32,
    end_deg: f32,
    steps: usize,
) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(steps + 1);
    for index in 0..=steps {
        let t = index as f32 / steps as f32;
        let angle = (start_deg + (end_deg - start_deg) * t).to_radians();
        out.push((cx + angle.cos() * rx, cy + angle.sin() * ry));
    }
    let _ = rect;
    out
}

pub fn paint_icon(
    painter: &egui::Painter,
    icon: Icon,
    rect: Rect,
    color: Color32,
    width: f32,
) {
    let scale = rect.width().min(rect.height()) / 24.0;
    let sw = width.max(1.0);
    match icon {
        Icon::Check => polyline(painter, rect, &[(20.0, 6.0), (9.0, 17.0), (4.0, 12.0)], color, sw, false, true),
        Icon::X => {
            stroke_line(painter, p(rect, 18.0, 6.0), p(rect, 6.0, 18.0), color, sw);
            stroke_line(painter, p(rect, 6.0, 6.0), p(rect, 18.0, 18.0), color, sw);
        }
        Icon::Plus => {
            stroke_line(painter, p(rect, 5.0, 12.0), p(rect, 19.0, 12.0), color, sw);
            stroke_line(painter, p(rect, 12.0, 5.0), p(rect, 12.0, 19.0), color, sw);
        }
        Icon::Search => {
            circle_outline(painter, p(rect, 11.0, 11.0), 8.0 * scale, color, sw);
            stroke_line(painter, p(rect, 16.65, 16.65), p(rect, 21.0, 21.0), color, sw);
        }
        Icon::CalendarDays => {
            let body = Rect::from_min_max(p(rect, 3.0, 4.0), p(rect, 21.0, 20.0));
            painter.rect_stroke(body, 2.0 * scale, Stroke::new(sw, color), StrokeKind::Middle);
            stroke_line(painter, p(rect, 8.0, 2.0), p(rect, 8.0, 6.0), color, sw);
            stroke_line(painter, p(rect, 16.0, 2.0), p(rect, 16.0, 6.0), color, sw);
            stroke_line(painter, p(rect, 3.0, 10.0), p(rect, 21.0, 10.0), color, sw);
            for (x, y) in [(8.0, 14.0), (12.0, 14.0), (16.0, 14.0), (8.0, 17.5), (12.0, 17.5), (16.0, 17.5)] {
                painter.circle_filled(p(rect, x, y), sw * 0.75, color);
            }
        }
        Icon::Inbox => {
            polyline(
                painter,
                rect,
                &[(22.0, 12.0), (16.0, 12.0), (14.0, 15.0), (10.0, 15.0), (8.0, 12.0), (2.0, 12.0)],
                color,
                sw,
                false,
                true,
            );
            polyline(
                painter,
                rect,
                &[
                    (2.0, 12.0),
                    (5.45, 5.11),
                    (7.24, 4.0),
                    (16.76, 4.0),
                    (18.55, 5.11),
                    (22.0, 12.0),
                    (22.0, 18.0),
                    (20.0, 20.0),
                    (4.0, 20.0),
                    (2.0, 18.0),
                    (2.0,12.0),
                ],
                color,
                sw,
                false,
                false,
            );
        }
        Icon::Play => polyline(
            painter,
            rect,
            &[(6.0, 3.0), (20.0, 12.0), (6.0, 21.0)],
            color,
            sw,
            true,
            true,
        ),
        Icon::Pause => {
            let wider = sw + 0.2;
            stroke_line(painter, p(rect, 9.0, 4.0), p(rect, 9.0, 20.0), color, wider);
            stroke_line(painter, p(rect, 15.0, 4.0), p(rect, 15.0, 20.0), color, wider);
        }
        Icon::ClipboardList => {
            let clip = Rect::from_min_max(p(rect, 8.0, 2.0), p(rect, 16.0, 6.0));
            painter.rect_stroke(clip, 1.0 * scale, Stroke::new(sw, color), StrokeKind::Middle);
            polyline(
                painter,
                rect,
                &[
                    (16.0, 4.0),
                    (18.0, 4.0),
                    (20.0, 6.0),
                    (20.0, 20.0),
                    (18.0, 22.0),
                    (6.0, 22.0),
                    (4.0, 20.0),
                    (4.0, 6.0),
                    (6.0, 4.0),
                    (8.0, 4.0),
                ],
                color,
                sw,
                false,
                true,
            );
            stroke_line(painter, p(rect, 12.0, 11.0), p(rect, 16.0, 11.0), color, sw);
            stroke_line(painter, p(rect, 12.0, 16.0), p(rect, 16.0, 16.0), color, sw);
            painter.circle_filled(p(rect, 8.0, 11.0), sw * 0.7, color);
            painter.circle_filled(p(rect, 8.0, 16.0), sw * 0.7, color);
        }
        Icon::CircleDashed => {
            let center = p(rect, 12.0, 12.0);
            let radius = 9.0 * scale;
            for segment in 0..8 {
                let start = segment as f32 * 45.0 + 6.0;
                let end = start + 28.0;
                let pts: Vec<Pos2> = (0..=4)
                    .map(|i| {
                        let angle = (start + (end - start) * i as f32 / 4.0).to_radians();
                        Pos2::new(center.x + angle.cos() * radius, center.y + angle.sin() * radius)
                    })
                    .collect();
                painter.add(Shape::line(pts, Stroke::new(sw, color)));
            }
        }
        Icon::Pin => {
            polyline(
                painter,
                rect,
                &[(9.0, 3.0), (15.0, 3.0), (15.0, 9.0), (18.0, 14.0), (6.0, 14.0), (9.0, 9.0)],
                color,
                sw,
                true,
                true,
            );
            stroke_line(painter, p(rect, 12.0, 14.0), p(rect, 12.0, 21.0), color, sw);
        }
        Icon::Pencil => {
            polyline(
                painter,
                rect,
                &[(4.0, 20.0), (4.6, 15.4), (15.6, 4.4), (19.6, 8.4), (8.6, 19.4)],
                color,
                sw,
                true,
                true,
            );
            stroke_line(painter, p(rect, 13.5, 6.5), p(rect, 17.5, 10.5), color, sw);
        }
        Icon::Archive => {
            let top = Rect::from_min_max(p(rect, 2.0, 3.0), p(rect, 22.0, 8.0));
            painter.rect_stroke(top, 1.0 * scale, Stroke::new(sw, color), StrokeKind::Middle);
            polyline(
                painter,
                rect,
                &[(4.0, 8.0), (4.0, 19.0), (6.0, 21.0), (18.0, 21.0), (20.0, 19.0), (20.0, 8.0)],
                color,
                sw,
                false,
                false,
            );
            stroke_line(painter, p(rect, 10.0, 12.0), p(rect, 14.0, 12.0), color, sw);
        }
        Icon::Sparkles => {
            polyline(
                painter,
                rect,
                &[
                    (10.0, 3.0),
                    (11.8, 8.2),
                    (17.0, 10.0),
                    (11.8, 11.8),
                    (10.0, 17.0),
                    (8.2, 11.8),
                    (3.0, 10.0),
                    (8.2, 8.2),
                ],
                color,
                sw,
                true,
                false,
            );
            polyline(
                painter,
                rect,
                &[
                    (18.2, 2.0),
                    (19.0, 4.0),
                    (21.0, 4.8),
                    (19.0, 5.6),
                    (18.2, 7.6),
                    (17.4, 5.6),
                    (15.4, 4.8),
                    (17.4, 4.0),
                ],
                color,
                sw,
                true,
                false,
            );
            painter.circle_filled(p(rect, 18.8, 17.2), sw * 0.7, color);
        }
        Icon::Settings => {
            let center = p(rect, 12.0, 12.0);
            let mut gear = Vec::new();
            for index in 0..16 {
                let angle = index as f32 / 16.0 * std::f32::consts::TAU;
                let radius = if index % 2 == 0 { 8.2 } else { 6.0 } * scale;
                gear.push(Pos2::new(center.x + angle.cos() * radius, center.y + angle.sin() * radius));
            }
            painter.add(Shape::closed_line(gear, Stroke::new(sw, color)));
            circle_outline(painter, center, 2.8 * scale, color, sw);
        }
        Icon::Settings2 => {
            let y_positions = [6.0, 12.0, 18.0];
            let knob_x = [8.0, 16.0, 10.0];
            for (y, kx) in y_positions.into_iter().zip(knob_x) {
                stroke_line(painter, p(rect, 4.0, y), p(rect, kx - 2.0, y), color, sw);
                stroke_line(painter, p(rect, kx + 2.0, y), p(rect, 20.0, y), color, sw);
                circle_outline(painter, p(rect, kx, y), 2.2 * scale, color, sw);
            }
        }
        Icon::Download => {
            polyline(
                painter,
                rect,
                &[(21.0, 15.0), (21.0, 19.0), (19.0, 21.0), (5.0, 21.0), (3.0, 19.0), (3.0, 15.0)],
                color,
                sw,
                false,
                false,
            );
            polyline(painter, rect, &[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)], color, sw, false, true);
            stroke_line(painter, p(rect, 12.0, 15.0), p(rect, 12.0, 3.0), color, sw);
        }
        Icon::CheckSquare => {
            let body = Rect::from_min_max(p(rect, 3.0, 3.0), p(rect, 21.0, 21.0));
            painter.rect_stroke(body, 2.0 * scale, Stroke::new(sw, color), StrokeKind::Middle);
            polyline(painter, rect, &[(8.0, 12.0), (11.0, 15.0), (16.0, 9.0)], color, sw, false, true);
        }
        Icon::UserRound => {
            circle_outline(painter, p(rect, 12.0, 8.0), 4.5 * scale, color, sw);
            let arc = arc_points(rect, 12.0, 21.0, 8.0, 8.0, 180.0, 360.0, 12);
            polyline(painter, rect, &arc, color, sw, false, true);
        }
        Icon::Image => {
            let body = Rect::from_min_max(p(rect, 3.0, 3.0), p(rect, 21.0, 21.0));
            painter.rect_stroke(body, 2.0 * scale, Stroke::new(sw, color), StrokeKind::Middle);
            circle_outline(painter, p(rect, 9.0, 9.0), 1.6 * scale, color, sw);
            polyline(
                painter,
                rect,
                &[(4.0, 19.0), (9.0, 14.0), (13.0, 18.0), (16.0, 15.0), (21.0, 20.0)],
                color,
                sw,
                false,
                true,
            );
        }
        Icon::ListChecks => {
            for y in [6.0, 12.0, 18.0] {
                stroke_line(painter, p(rect, 10.0, y), p(rect, 21.0, y), color, sw);
            }
            polyline(painter, rect, &[(3.0, 6.0), (4.5, 7.5), (7.0, 5.0)], color, sw, false, true);
            polyline(painter, rect, &[(3.0, 12.0), (4.5, 13.5), (7.0, 11.0)], color, sw, false, true);
            polyline(painter, rect, &[(3.0, 18.0), (4.5, 19.5), (7.0, 17.0)], color, sw, false, true);
        }
        Icon::AlertTriangle => {
            polyline(
                painter,
                rect,
                &[(12.0, 3.0), (22.0, 20.0), (2.0, 20.0)],
                color,
                sw,
                true,
                true,
            );
            stroke_line(painter, p(rect, 12.0, 9.0), p(rect, 12.0, 14.5), color, sw);
            painter.circle_filled(p(rect, 12.0, 17.3), sw * 0.75, color);
        }
        Icon::Clock => {
            circle_outline(painter, p(rect, 12.0, 12.0), 9.0 * scale, color, sw);
            polyline(painter, rect, &[(12.0, 7.0), (12.0, 12.0), (16.0, 14.0)], color, sw, false, true);
        }
        Icon::RotateCcw => {
            let arc = arc_points(rect, 12.0, 12.0, 8.0, 8.0, -50.0, 250.0, 18);
            polyline(painter, rect, &arc, color, sw, false, true);
            polyline(
                painter,
                rect,
                &[(3.0, 4.0), (3.0, 9.0), (8.0, 9.0)],
                color,
                sw,
                false,
                true,
            );
        }
        Icon::Trash2 => {
            stroke_line(painter, p(rect, 3.0, 6.0), p(rect, 21.0, 6.0), color, sw);
            polyline(
                painter,
                rect,
                &[(9.0, 6.0), (9.0, 4.0), (10.0, 3.0), (14.0, 3.0), (15.0, 4.0), (15.0, 6.0)],
                color,
                sw,
                false,
                true,
            );
            polyline(
                painter,
                rect,
                &[(5.0, 6.0), (5.0, 19.0), (7.0, 21.0), (17.0, 21.0), (19.0, 19.0), (19.0, 6.0)],
                color,
                sw,
                false,
                true,
            );
            stroke_line(painter, p(rect, 10.0, 11.0), p(rect, 10.0, 17.0), color, sw);
            stroke_line(painter, p(rect, 14.0, 11.0), p(rect, 14.0, 17.0), color, sw);
        }
        Icon::Bell => {
            let cubic = |points: [(f32, f32); 4]| {
                egui::epaint::CubicBezierShape::from_points_stroke(
                    [p(rect, points[0].0, points[0].1), p(rect, points[1].0, points[1].1), p(rect, points[2].0, points[2].1), p(rect, points[3].0, points[3].1)],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(sw, color),
                )
            };
            painter.add(cubic([(6.0, 8.0), (6.0, 4.4), (8.6, 2.0), (12.0, 2.0)]));
            painter.add(cubic([(12.0, 2.0), (15.4, 2.0), (18.0, 4.4), (18.0, 8.0)]));
            painter.add(cubic([(18.0, 8.0), (18.0, 14.2), (21.0, 16.0), (21.0, 17.0)]));
            stroke_line(painter, p(rect, 21.0, 17.0), p(rect, 3.0, 17.0), color, sw);
            painter.add(cubic([(3.0, 17.0), (3.0, 16.0), (6.0, 14.2), (6.0, 8.0)]));
            painter.add(cubic([(10.2, 20.6), (10.9, 22.2), (13.1, 22.2), (13.8, 20.6)]));
        }
        Icon::Repeat => {
            polyline(painter, rect, &[(17.0, 2.0), (21.0, 6.0), (17.0, 10.0)], color, sw, false, true);
            polyline(
                painter,
                rect,
                &[(21.0, 6.0), (8.0, 6.0), (4.0, 8.0), (3.0, 11.0)],
                color,
                sw,
                false,
                false,
            );
            polyline(painter, rect, &[(7.0, 14.0), (3.0, 18.0), (7.0, 22.0)], color, sw, false, true);
            polyline(
                painter,
                rect,
                &[(3.0, 18.0), (16.0, 18.0), (20.0, 16.0), (21.0, 13.0)],
                color,
                sw,
                false,
                false,
            );
        }
        Icon::ArrowUp => {
            stroke_line(painter, p(rect, 12.0, 19.0), p(rect, 12.0, 5.0), color, sw);
            polyline(painter, rect, &[(5.0, 12.0), (12.0, 5.0), (19.0, 12.0)], color, sw, false, true);
        }
        Icon::ArrowDown => {
            stroke_line(painter, p(rect, 12.0, 5.0), p(rect, 12.0, 19.0), color, sw);
            polyline(painter, rect, &[(19.0, 12.0), (12.0, 19.0), (5.0, 12.0)], color, sw, false, true);
        }
        Icon::ChevronRight => polyline(
            painter,
            rect,
            &[(9.0, 18.0), (15.0, 12.0), (9.0, 6.0)],
            color,
            sw,
            false,
            true,
        ),
        Icon::ChevronDown => polyline(
            painter,
            rect,
            &[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)],
            color,
            sw,
            false,
            true,
        ),
        Icon::ExternalLink => {
            polyline(
                painter,
                rect,
                &[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)],
                color,
                sw,
                false,
                true,
            );
            stroke_line(painter, p(rect, 10.0, 14.0), p(rect, 21.0, 3.0), color, sw);
            polyline(
                painter,
                rect,
                &[
                    (18.0, 13.0),
                    (18.0, 19.0),
                    (16.0, 21.0),
                    (5.0, 21.0),
                    (3.0, 19.0),
                    (3.0, 8.0),
                    (5.0, 6.0),
                    (10.0, 6.0),
                ],
                color,
                sw,
                false,
                false,
            );
        }
        Icon::Info => {
            circle_outline(painter, p(rect, 12.0, 12.0), 9.0 * scale, color, sw);
            stroke_line(painter, p(rect, 12.0, 11.0), p(rect, 12.0, 16.0), color, sw);
            painter.circle_filled(p(rect, 12.0, 8.0), sw * 0.75, color);
        }
    }
}

// ---------------- 按钮 ----------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Soft,
    Danger,
    GhostDanger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Xs,
    Sm,
    Md,
    Icon,
}

#[derive(Clone, Copy)]
struct ButtonMetrics {
    height: f32,
    width: Option<f32>,
    pad_x: f32,
    font_size: f32,
    icon_size: f32,
    gap: f32,
    radius: f32,
}

fn button_metrics(size: ButtonSize) -> ButtonMetrics {
    match size {
        ButtonSize::Xs => ButtonMetrics { height: 28.0, width: None, pad_x: 8.0, font_size: 11.0, icon_size: 12.0, gap: 4.0, radius: 8.0 },
        ButtonSize::Sm => ButtonMetrics { height: 32.0, width: None, pad_x: 10.0, font_size: 12.0, icon_size: 14.0, gap: 6.0, radius: 8.0 },
        ButtonSize::Md => ButtonMetrics { height: 40.0, width: None, pad_x: 16.0, font_size: 14.0, icon_size: 16.0, gap: 8.0, radius: 12.0 },
        ButtonSize::Icon => ButtonMetrics { height: 36.0, width: Some(36.0), pad_x: 0.0, font_size: 12.0, icon_size: 16.0, gap: 0.0, radius: 12.0 },
    }
}

pub fn measure_text(ui: &Ui, value: &str, font_id: FontId) -> Vec2 {
    ui.painter()
        .layout_no_wrap(value.to_string(), font_id, Color32::WHITE)
        .size()
}

pub fn button_width(ui: &Ui, label: &str, icon: Option<Icon>, size: ButtonSize) -> f32 {
    let m = button_metrics(size);
    if let Some(width) = m.width {
        return width;
    }
    let text_w = if label.is_empty() {
        0.0
    } else {
        measure_text(ui, label, bold(m.font_size)).x
    };
    let icon_w = if icon.is_some() && !label.is_empty() {
        m.icon_size + m.gap
    } else if icon.is_some() {
        m.icon_size
    } else {
        0.0
    };
    m.pad_x * 2.0 + text_w + icon_w
}

fn button_colors(variant: ButtonVariant, hovered: bool, pressed: bool, enabled: bool) -> (Color32, Color32, Option<Color32>) {
    let (fill, text, border) = match variant {
        ButtonVariant::Primary => {
            let fill = if pressed || hovered { theme::primary_hover() } else { theme::primary() };
            (fill, theme::primary_fg(), None)
        }
        ButtonVariant::Soft => (theme::primary_soft(), theme::primary(), None),
        ButtonVariant::Secondary => {
            let fill = if hovered { theme::surface_hover() } else { theme::surface() };
            let border = if hovered { theme::border_strong() } else { theme::border() };
            (fill, theme::fg(), Some(border))
        }
        ButtonVariant::Ghost => {
            let fill = if hovered { theme::surface_hover() } else { Color32::TRANSPARENT };
            let text = if hovered { theme::fg() } else { theme::muted() };
            (fill, text, None)
        }
        ButtonVariant::Danger => (theme::danger(), Color32::WHITE, None),
        ButtonVariant::GhostDanger => {
            let fill = if hovered { theme::danger_soft() } else { Color32::TRANSPARENT };
            (fill, theme::danger(), None)
        }
    };
    if enabled {
        (fill, text, border)
    } else {
        (fade(fill, 0.5), fade(text, 0.5), border.map(|c| fade(c, 0.5)))
    }
}

pub fn button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    variant: ButtonVariant,
    size: ButtonSize,
) -> Response {
    button_enabled(ui, label, icon, variant, size, true)
}

pub fn button_enabled(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    variant: ButtonVariant,
    size: ButtonSize,
    enabled: bool,
) -> Response {
    let m = button_metrics(size);
    let width = button_width(ui, label, icon, size);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, m.height), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (fill, text_color, border) = button_colors(variant, hovered, pressed, enabled);
    paint_button_in_rect(ui.painter(), rect, label, icon, fill, text_color, border, m);
    if enabled && hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let accessible = if label.is_empty() { String::new() } else { label.to_string() };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, &accessible)
    });
    if !accessible.is_empty() {
        return response.accessible_name(accessible);
    }
    response
}

pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    accessible_label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
) -> Response {
    icon_button_enabled(ui, icon, accessible_label, variant, size, true)
}

pub fn icon_button_enabled(
    ui: &mut Ui,
    icon: Icon,
    accessible_label: &str,
    variant: ButtonVariant,
    size: ButtonSize,
    enabled: bool,
) -> Response {
    let m = button_metrics(size);
    let width = m.width.unwrap_or(m.height);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, m.height), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (fill, color, border) = button_colors(variant, hovered, pressed, enabled);
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, m.radius, fill);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, m.radius, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(m.icon_size));
    paint_icon(painter, icon, icon_rect, color, icon_stroke(m.icon_size));
    if enabled && hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, accessible_label)
    });
    let response = response.accessible_name(accessible_label.to_string());
    response
}

fn icon_stroke(icon_size: f32) -> f32 {
    (icon_size * 2.0 / 24.0).max(1.15)
}

fn paint_button_in_rect(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    icon: Option<Icon>,
    fill: Color32,
    text_color: Color32,
    border: Option<Color32>,
    m: ButtonMetrics,
) {
    if fill != Color32::TRANSPARENT {
        if matches!(fill, _) && border.is_none() && fill == theme::primary() {
            painter.add(shadow_soft().as_shape(rect, m.radius));
        }
        painter.rect_filled(rect, m.radius, fill);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, m.radius, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let text_w = if label.is_empty() {
        0.0
    } else {
        measure_text_painter(painter, label, bold(m.font_size)).x
    };
    let icon_w = icon.map_or(0.0, |_| m.icon_size);
    let gap = if icon.is_some() && !label.is_empty() { m.gap } else { 0.0 };
    let total = icon_w + gap + text_w;
    let mut x = rect.center().x - total * 0.5;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + m.icon_size * 0.5, rect.center().y),
            Vec2::splat(m.icon_size),
        );
        paint_icon(painter, icon, icon_rect, text_color, icon_stroke(m.icon_size));
        x += m.icon_size + gap;
    }
    if !label.is_empty() {
        painter.text(
            Pos2::new(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            bold(m.font_size),
            text_color,
        );
    }
}

fn measure_text_painter(painter: &egui::Painter, value: &str, font_id: FontId) -> Vec2 {
    painter
        .layout_no_wrap(value.to_string(), font_id, Color32::WHITE)
        .size()
}

// ---------------- 胶囊 / 徽标 ----------------

pub fn pill(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    font_size: f32,
    height: f32,
    pad_x: f32,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
    is_bold: bool,
) -> (Rect, Response) {
    let font_id = if is_bold { bold(font_size) } else { font(font_size) };
    let text_w = measure_text(ui, label, font_id.clone()).x;
    let icon_size = if icon.is_some() { (font_size + 1.0).max(11.0) } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() { 4.0 } else { 0.0 };
    let width = pad_x * 2.0 + text_w + icon_size + gap;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, height * 0.5, bg);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, height * 0.5, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let mut x = rect.left() + pad_x;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint_icon(painter, icon, icon_rect, fg, icon_stroke(icon_size));
        x += icon_size + gap;
    }
    if !label.is_empty() {
        painter.text(
            Pos2::new(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font_id.clone(),
            fg,
        );
    }
    if !label.is_empty() {
        let accessible = label.to_string();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &accessible)
        });
    }
    (rect, response)
}

pub fn pill_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    font_size: f32,
    height: f32,
    pad_x: f32,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
    is_bold: bool,
) -> Response {
    let font_id = if is_bold { bold(font_size) } else { font(font_size) };
    let text_w = measure_text(ui, label, font_id.clone()).x;
    let icon_size = if icon.is_some() { (font_size + 1.0).max(11.0) } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() { 4.0 } else { 0.0 };
    let width = pad_x * 2.0 + text_w + icon_size + gap;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    let bg = if hovered { fade(bg, 0.75) } else { bg };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, height * 0.5, bg);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, height * 0.5, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let mut x = rect.left() + pad_x;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint_icon(painter, icon, icon_rect, fg, icon_stroke(icon_size));
        x += icon_size + gap;
    }
    if !label.is_empty() {
        painter.text(
            Pos2::new(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font_id,
            fg,
        );
    }
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label)
    });
    response.accessible_name(label.to_string())
}

pub fn dot_pill(
    ui: &mut Ui,
    label: &str,
    dot_color: Color32,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
    font_size: f32,
    is_bold: bool,
) -> Rect {
    let font_id = if is_bold { bold(font_size) } else { font(font_size) };
    let text_w = measure_text(ui, label, font_id.clone()).x;
    let height = 20.0;
    let pad_x = 8.0;
    let dot = 8.0;
    let gap = 6.0;
    let width = pad_x * 2.0 + dot + gap + text_w;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, 10.0, bg);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, 10.0, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    painter.circle_filled(
        Pos2::new(rect.left() + pad_x + dot * 0.5, rect.center().y),
        dot * 0.5,
        dot_color,
    );
    painter.text(
        Pos2::new(rect.left() + pad_x + dot + gap, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font_id,
        fg,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, label)
    });
    rect
}

pub fn static_label(ui: &mut Ui, label: &str, font_id: FontId, color: Color32) -> Response {
    let size = measure_text(ui, label, font_id.clone());
    let (rect, response) = ui.allocate_exact_size(size.max(Vec2::new(1.0, 1.0)), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font_id,
        color,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, label)
    });
    response
}

pub fn count_badge(ui: &mut Ui, count: i64, active: bool) -> Rect {
    let text = count.to_string();
    let text_w = measure_text(ui, &text, bold(10.0)).x;
    let width = (text_w + 12.0).max(20.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    let bg = if active { theme::primary() } else { theme::surface_hover() };
    let fg = if active { theme::primary_fg() } else { theme::muted() };
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, bg);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        bold(10.0),
        fg,
    );
    let _ = response;
    rect
}

pub fn hairline(ui: &mut Ui, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

pub fn badge_row_item(ui: &mut Ui, label: &str, icon: Option<Icon>, fg: Color32, bg: Color32, border: Option<Color32>) -> Rect {
    let font_size = 11.0;
    let height = 20.0;
    let pad_x = 8.0;
    let font_id = font(font_size);
    let text_w = measure_text(ui, label, font_id.clone()).x;
    let icon_size = if icon.is_some() { 12.0 } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() { 4.0 } else { 0.0 };
    let width = pad_x * 2.0 + text_w + icon_size + gap;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, 10.0, bg);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, 10.0, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let mut x = rect.left() + pad_x;
    if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(x + icon_size * 0.5, rect.center().y),
            Vec2::splat(icon_size),
        );
        paint_icon(painter, icon, icon_rect, fg, icon_stroke(icon_size));
        x += icon_size + gap;
    }
    painter.text(
        Pos2::new(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font_id,
        fg,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, label)
    });
    rect
}

pub fn layout_job_single_or_wrapped(
    ui: &Ui,
    text: &str,
    font_id: FontId,
    color: Color32,
    max_width: f32,
    max_rows: usize,
    line_height: Option<f32>,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_string(),
        font_id,
        color,
        max_width,
    );
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = true;
    if let Some(format) = job.sections.first_mut().map(|section| &mut section.format) {
        format.line_height = line_height;
    }
    ui.painter().layout_job(job)
}

pub fn truncate_galley(ui: &Ui, text: &str, font_id: FontId, color: Color32, max_width: f32, max_rows: usize, line_height: Option<f32>) -> std::sync::Arc<egui::Galley> {
    layout_job_single_or_wrapped(ui, text, font_id, color, max_width, max_rows, line_height)
}

pub fn allocate_and_paint_bg(
    ui: &mut Ui,
    rect: Rect,
    radius: f32,
    fill: Color32,
    border: Option<Color32>,
    shadow: Option<Shadow>,
) {
    let painter = ui.painter();
    if let Some(shadow) = shadow {
        painter.add(shadow.as_shape(rect, radius));
    }
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
    }
}

pub fn dashed_panel_frame(ui: &mut Ui, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    paint_dashed_rounded_rect(painter, rect, radius, stroke);
}

pub fn hline_at(painter: &egui::Painter, rect: Rect, color: Color32) {
    painter.hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

pub fn vline_at(painter: &egui::Painter, x: f32, top: f32, bottom: f32, color: Color32) {
    painter.vline(x, egui::Rangef::new(top, bottom), Stroke::new(1.0, color));
}

pub fn label_alt(ui: &mut Ui, value: impl Into<String>, size: f32, is_bold: bool, color: Color32) -> Response {
    let value = value.into();
    let font_id = if is_bold { bold(size) } else { font(size) };
    let galley = ui.painter().layout_no_wrap(value.clone(), font_id, color);
    let size_vec = galley.size();
    let (rect, response) = ui.allocate_exact_size(size_vec, Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &value)
    });
    response
}

pub fn horizontal_centered_not_used(_ui: &mut Ui) {
    let _ = (Layout::top_down(Align::Center), Align::Center);
}
