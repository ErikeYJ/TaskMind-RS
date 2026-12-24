#![allow(dead_code)]

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontFamily, FontId, Frame, Layout, Margin, Pos2,
    Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};
use eframe::egui::epaint::Shadow;

use crate::theme;

pub fn medium_family() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn display_family() -> FontFamily {
    FontFamily::Name("display".into())
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, medium_family())
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, display_family())
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn shadow_soft() -> Shadow {
    Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: if theme::dark() {
            Color32::from_black_alpha(78)
        } else {
            Color32::from_rgba_unmultiplied(52, 42, 27, 22)
        },
    }
}

pub fn shadow_strong() -> Shadow {
    Shadow {
        offset: [0, 14],
        blur: 38,
        spread: 0,
        color: if theme::dark() {
            Color32::from_black_alpha(135)
        } else {
            Color32::from_rgba_unmultiplied(44, 35, 22, 46)
        },
    }
}

pub fn shadow_button() -> Shadow {
    Shadow {
        offset: [0, 2],
        blur: 6,
        spread: 0,
        color: if theme::dark() {
            Color32::from_black_alpha(88)
        } else {
            Color32::from_rgba_unmultiplied(31, 107, 88, 48)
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
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ExternalLink,
    Info,
    Copy,
    Folder,
    FileText,
}

fn icon_glyph(icon: Icon) -> &'static str {
    use egui_phosphor::regular as ph;
    match icon {
        Icon::CalendarDays => ph::CALENDAR_DOTS,
        Icon::Inbox => ph::TRAY,
        Icon::Play => ph::PLAY,
        Icon::Check => ph::CHECK,
        Icon::Pause => ph::PAUSE,
        Icon::ClipboardList => ph::CLIPBOARD_TEXT,
        Icon::Plus => ph::PLUS,
        Icon::CircleDashed => ph::CIRCLE_DASHED,
        Icon::Pin => ph::PUSH_PIN,
        Icon::Pencil => ph::PENCIL,
        Icon::Archive => ph::ARCHIVE,
        Icon::Sparkles => ph::SPARKLE,
        Icon::Settings => ph::GEAR,
        Icon::Settings2 => ph::SLIDERS_HORIZONTAL,
        Icon::Search => ph::MAGNIFYING_GLASS,
        Icon::Download => ph::DOWNLOAD,
        Icon::X => ph::X,
        Icon::CheckSquare => ph::CHECK_SQUARE,
        Icon::UserRound => ph::USER,
        Icon::Image => ph::IMAGE,
        Icon::ListChecks => ph::LIST_CHECKS,
        Icon::AlertTriangle => ph::WARNING,
        Icon::Clock => ph::CLOCK,
        Icon::RotateCcw => ph::ARROW_COUNTER_CLOCKWISE,
        Icon::Trash2 => ph::TRASH,
        Icon::Bell => ph::BELL,
        Icon::Repeat => ph::REPEAT,
        Icon::ArrowUp => ph::ARROW_UP,
        Icon::ArrowDown => ph::ARROW_DOWN,
        Icon::ChevronLeft => ph::CARET_LEFT,
        Icon::ChevronRight => ph::CARET_RIGHT,
        Icon::ChevronDown => ph::CARET_DOWN,
        Icon::ExternalLink => ph::ARROW_SQUARE_OUT,
        Icon::Info => ph::INFO,
        Icon::Copy => ph::COPY,
        Icon::Folder => ph::FOLDER,
        Icon::FileText => ph::FILE_TEXT,
    }
}

fn paint_icon_in(
    painter: &egui::Painter,
    icon: Icon,
    rect: Rect,
    color: Color32,
    filled: bool,
) {
    let family = if filled {
        FontFamily::Name("icons_fill".into())
    } else {
        FontFamily::Name("icons".into())
    };
    let size = rect.width().min(rect.height()) * 1.12;
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon_glyph(icon),
        FontId::new(size.max(8.0), family),
        color,
    );
}

pub fn paint_icon(
    painter: &egui::Painter,
    icon: Icon,
    rect: Rect,
    color: Color32,
    _width: f32,
) {
    paint_icon_in(painter, icon, rect, color, false);
}

pub fn paint_icon_fill(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    paint_icon_in(painter, icon, rect, color, true);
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
        ButtonSize::Xs => ButtonMetrics { height: 28.0, width: None, pad_x: 9.0, font_size: 11.5, icon_size: 13.0, gap: 5.0, radius: 8.0 },
        ButtonSize::Sm => ButtonMetrics { height: 34.0, width: None, pad_x: 12.0, font_size: 12.5, icon_size: 15.0, gap: 6.0, radius: 10.0 },
        ButtonSize::Md => ButtonMetrics { height: 42.0, width: None, pad_x: 18.0, font_size: 14.0, icon_size: 17.0, gap: 8.0, radius: 12.0 },
        ButtonSize::Icon => ButtonMetrics { height: 38.0, width: Some(38.0), pad_x: 0.0, font_size: 12.5, icon_size: 17.0, gap: 0.0, radius: 11.0 },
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
        measure_text(ui, label, medium(m.font_size)).x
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
        ButtonVariant::Soft => {
            let fill = if pressed {
                fade(theme::primary(), 0.28)
            } else if hovered {
                fade(theme::primary(), if theme::dark() { 0.20 } else { 0.14 })
            } else {
                theme::primary_soft()
            };
            (fill, theme::primary(), Some(fade(theme::primary(), 0.22)))
        }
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
        ButtonVariant::Danger => (theme::danger(), theme::danger_fg(), None),
        ButtonVariant::GhostDanger => {
            let fill = if hovered { theme::danger_soft() } else { Color32::TRANSPARENT };
            (fill, theme::danger(), None)
        }
    };
    if enabled {
        (fill, text, border)
    } else {
        (fade(fill, 0.42), fade(text, 0.42), border.map(|c| fade(c, 0.42)))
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
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            m.radius,
            Stroke::new(1.5, theme::primary()),
            StrokeKind::Inside,
        );
    }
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
    if enabled && response.has_focus() {
        painter.rect_stroke(
            rect,
            m.radius,
            Stroke::new(1.5, theme::primary()),
            StrokeKind::Inside,
        );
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
    if accessible_label.is_empty() {
        response
    } else {
        response.on_hover_text(accessible_label)
    }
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
        if border.is_none() && (fill == theme::primary() || fill == theme::primary_hover()) {
            painter.add(shadow_button().as_shape(rect, m.radius));
        }
        painter.rect_filled(rect, m.radius, fill);
    }
    if let Some(border) = border {
        painter.rect_stroke(rect, m.radius, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    let text_w = if label.is_empty() {
        0.0
    } else {
        measure_text_painter(painter, label, medium(m.font_size)).x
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
            medium(m.font_size),
            text_color,
        );
    }
}

fn measure_text_painter(painter: &egui::Painter, value: &str, font_id: FontId) -> Vec2 {
    painter
        .layout_no_wrap(value.to_string(), font_id, Color32::WHITE)
        .size()
}

// ---------------- 输入控件与下拉 ----------------

pub fn combo_icon(
    ui: &Ui,
    rect: Rect,
    visuals: &egui::style::WidgetVisuals,
    open: bool,
) {
    let glyph = if open {
        egui_phosphor::regular::CARET_UP
    } else {
        egui_phosphor::regular::CARET_DOWN
    };
    let size = rect.height().clamp(10.0, 14.0);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::new(size, FontFamily::Name("icons".into())),
        visuals.fg_stroke.color,
    );
}

pub fn text_input(
    ui: &mut Ui,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .hint_text(RichText::new(hint).color(theme::faint()))
            .desired_width(width)
            .margin(egui::Margin::symmetric(11, 9)),
    )
}

pub fn text_input_limited(
    ui: &mut Ui,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    width: f32,
    max_chars: usize,
) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .hint_text(RichText::new(hint).color(theme::faint()))
            .desired_width(width)
            .char_limit(max_chars)
            .margin(egui::Margin::symmetric(11, 9)),
    )
}

pub fn text_area_limited(
    ui: &mut Ui,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    width: f32,
    rows: usize,
    max_chars: usize,
) -> Response {
    ui.add(
        egui::TextEdit::multiline(value)
            .id(id)
            .hint_text(RichText::new(hint).color(theme::faint()))
            .desired_width(width)
            .desired_rows(rows)
            .char_limit(max_chars)
            .margin(egui::Margin::same(10)),
    )
}

pub fn text_area(
    ui: &mut Ui,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    width: f32,
    rows: usize,
) -> Response {
    ui.add(
        egui::TextEdit::multiline(value)
            .id(id)
            .hint_text(RichText::new(hint).color(theme::faint()))
            .desired_width(width)
            .desired_rows(rows)
            .margin(egui::Margin::same(10)),
    )
}

pub fn field_label(ui: &mut Ui, label: &str) -> Response {
    ui.label(
        RichText::new(label)
            .size(12.0)
            .family(medium_family())
            .color(theme::muted()),
    )
}

pub fn section_title(ui: &mut Ui, label: &str) -> Response {
    ui.label(
        RichText::new(label)
            .size(15.0)
            .family(display_family())
            .color(theme::fg()),
    )
}

/// 自绘下拉选择器：点击后在 Tooltip 层弹出选项，避免被 Modal 层级遮挡。
/// 返回新选中的下标。
pub fn take_select_popup_open(ctx: &egui::Context) -> bool {
    let id = egui::Id::unique("tm_select_popup_open");
    let open = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    ctx.data_mut(|d| d.insert_temp(id, false));
    open
}

pub fn mark_popup_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("tm_select_popup_open"), true));
}

pub fn select(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    selected: Option<usize>,
    placeholder: &str,
    options: &[String],
    width: f32,
) -> Option<usize> {
    let base_id = ui.make_persistent_id(id_salt);
    let state_id = base_id.with("open");
    let was_open = ui.ctx().data(|d| d.get_temp::<bool>(state_id).unwrap_or(false));
    let selected_text = selected
        .and_then(|index| options.get(index))
        .map(String::as_str)
        .unwrap_or(placeholder);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        10.0,
        if was_open {
            theme::surface()
        } else if hovered {
            theme::surface_hover()
        } else {
            theme::surface()
        },
    );
    painter.rect_stroke(
        rect,
        10.0,
        Stroke::new(
            1.0,
            if was_open {
                theme::primary()
            } else if hovered {
                theme::border_strong()
            } else {
                theme::border()
            },
        ),
        StrokeKind::Inside,
    );
    let text_color = if selected.is_some() {
        theme::fg()
    } else {
        theme::muted()
    };
    let selected_galley = truncate_galley(
        ui,
        selected_text,
        medium(13.0),
        text_color,
        (width - 42.0).max(24.0),
        1,
        None,
    );
    painter.galley(
        Pos2::new(rect.left() + 12.0, rect.center().y - selected_galley.size().y * 0.5),
        selected_galley,
        text_color,
    );
    let caret = if was_open {
        egui_phosphor::regular::CARET_UP
    } else {
        egui_phosphor::regular::CARET_DOWN
    };
    painter.text(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Align2::CENTER_CENTER,
        caret,
        FontId::new(12.0, FontFamily::Name("icons".into())),
        if hovered || was_open {
            theme::fg()
        } else {
            theme::muted()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, selected_text)
    });
    let response = response.accessible_name(selected_text.to_string());
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let mut open = was_open;
    let mut opened_now = false;
    if response.clicked() {
        open = !open;
        opened_now = open;
    }
    if open {
        // 下拉开启时 Esc 只关闭下拉，不能穿透到弹窗关闭逻辑。
        let esc = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if esc {
            open = false;
            opened_now = false;
        }
    }
    let mut chosen = None;
    if open {
        mark_popup_open(ui.ctx());
        let screen = ui.ctx().content_rect();
        let item_h = 34.0;
        let pad = 6.0;
        let max_list_h = 260.0;
        let list_h = (item_h + 2.0) * options.len() as f32;
        let est_h = pad * 2.0 + list_h.min(max_list_h);
        let mut y = rect.bottom() + 4.0;
        if y + est_h > screen.bottom() - 8.0 {
            y = (rect.top() - 4.0 - est_h).max(screen.top() + 8.0);
        }
        let area_id = base_id.with("popup_area");
        let area_response = egui::Area::new(area_id)
            .order(egui::Order::Tooltip)
            .fixed_pos(Pos2::new(rect.left(), y))
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border_strong()))
                    .corner_radius(12.0)
                    .shadow(shadow_soft())
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(width - 2.0);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        ScrollArea::vertical()
                            .max_height(max_list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                for (index, option) in options.iter().enumerate() {
                                    let is_selected = selected == Some(index);
                                    let (option_rect, option_response) = ui.allocate_exact_size(
                                        Vec2::new((width - 14.0).max(80.0), item_h),
                                        Sense::click(),
                                    );
                                    let option_hovered = option_response.hovered();
                                    if is_selected || option_hovered {
                                        ui.painter().rect_filled(
                                            option_rect,
                                            8.0,
                                            if is_selected {
                                                theme::primary_soft()
                                            } else {
                                                theme::surface_hover()
                                            },
                                        );
                                    }
                                    let option_color = if is_selected {
                                        theme::primary()
                                    } else {
                                        theme::fg()
                                    };
                                    let max_text_w = (option_rect.width() - 20.0
                                        - if is_selected { 18.0 } else { 2.0 })
                                    .max(20.0);
                                    let galley = truncate_galley(
                                        ui,
                                        option.as_str(),
                                        medium(12.5),
                                        option_color,
                                        max_text_w,
                                        1,
                                        None,
                                    );
                                    ui.painter().galley(
                                        Pos2::new(
                                            option_rect.left() + 10.0,
                                            option_rect.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        option_color,
                                    );
                                    if is_selected {
                                        let check_rect = Rect::from_center_size(
                                            Pos2::new(
                                                option_rect.right() - 14.0,
                                                option_rect.center().y,
                                            ),
                                            Vec2::splat(14.0),
                                        );
                                        paint_icon(
                                            ui.painter(),
                                            Icon::Check,
                                            check_rect,
                                            theme::primary(),
                                            1.4,
                                        );
                                    }
                                    if option_hovered {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    option_response.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::accesskit::Role::Button,
                                            true,
                                            option.as_str(),
                                        )
                                    });
                                    let option_response =
                                        option_response.accessible_name(option.clone());
                                    if option_response.clicked() {
                                        chosen = Some(index);
                                    }
                                }
                            });
                    });
            });
        let area_rect = area_response.response.rect;
        if chosen.is_some() {
            open = false;
        } else if !opened_now {
            let clicked_pos = ui.ctx().input(|i| {
                if i.pointer.any_click() {
                    i.pointer.interact_pos()
                } else {
                    None
                }
            });
            if let Some(pos) = clicked_pos {
                if !area_rect.contains(pos) && !rect.contains(pos) {
                    open = false;
                }
            }
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, open));
    chosen
}

/// 左对齐的两栏/多栏布局；与 `Ui::columns` 不同，不启用 justified 排版，
/// 避免换行文本被两端对齐拉出异常字间距。
pub fn left_columns<R>(
    ui: &mut Ui,
    num_columns: usize,
    add_contents: impl FnOnce(&mut [Ui]) -> R,
) -> R {
    let num_columns = num_columns.max(1);
    let spacing = ui.spacing().item_spacing.x;
    let total_spacing = spacing * (num_columns.saturating_sub(1)) as f32;
    let column_width = (ui.available_width() - total_spacing) / num_columns as f32;
    let top_left = ui.cursor().min;
    let bottom = ui.max_rect().bottom();
    let mut columns: Vec<Ui> = (0..num_columns)
        .map(|index| {
            let pos = top_left + Vec2::new(index as f32 * (column_width + spacing), 0.0);
            let child_rect = Rect::from_min_max(
                pos,
                Pos2::new(pos.x + column_width, bottom),
            );
            let mut column = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(child_rect)
                    .layout(Layout::top_down(Align::LEFT)),
            );
            column.set_width(column_width);
            column
        })
        .collect();
    let result = add_contents(&mut columns[..]);
    let mut max_column_width = column_width;
    let mut max_height = 0.0_f32;
    for column in &columns {
        max_column_width = max_column_width.max(column.min_rect().width());
        max_height = max_height.max(column.min_size().y);
    }
    let total_required_width = total_spacing + max_column_width * num_columns as f32;
    let size = Vec2::new(
        ui.available_width().max(total_required_width),
        max_height,
    );
    ui.advance_cursor_after_rect(Rect::from_min_size(top_left, size));
    result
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
    let text_w = measure_text(ui, &text, medium(10.5)).x;
    let width = if active {
        (text_w + 13.0).max(20.0)
    } else {
        text_w + 4.0
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 19.0), Sense::hover());
    let fg = if active {
        theme::primary_fg()
    } else if count > 0 {
        theme::muted()
    } else {
        theme::faint()
    };
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 9.5, theme::primary());
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        medium(10.5),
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
    let font_size = 11.5;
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
