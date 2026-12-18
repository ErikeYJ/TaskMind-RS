use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use taskmind_core::settings::ThemeMode;

use crate::ui_kit;

static DARK: AtomicBool = AtomicBool::new(false);

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn bg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x0b, 0x12, 0x20)
    } else {
        Color32::from_rgb(0xf3, 0xf5, 0xf7)
    }
}

pub fn surface() -> Color32 {
    if dark() {
        Color32::from_rgb(0x11, 0x1a, 0x2e)
    } else {
        Color32::from_rgb(0xff, 0xff, 0xff)
    }
}

pub fn surface_soft() -> Color32 {
    if dark() {
        Color32::from_rgb(0x0d, 0x16, 0x28)
    } else {
        Color32::from_rgb(0xf8, 0xfa, 0xfc)
    }
}

pub fn surface_hover() -> Color32 {
    if dark() {
        Color32::from_rgb(0x1a, 0x27, 0x40)
    } else {
        Color32::from_rgb(0xf1, 0xf5, 0xf9)
    }
}

pub fn border() -> Color32 {
    if dark() {
        Color32::from_rgb(0x1e, 0x29, 0x3b)
    } else {
        Color32::from_rgb(0xe2, 0xe8, 0xf0)
    }
}

pub fn border_strong() -> Color32 {
    if dark() {
        Color32::from_rgb(0x33, 0x41, 0x55)
    } else {
        Color32::from_rgb(0xcb, 0xd5, 0xe1)
    }
}

pub fn fg() -> Color32 {
    if dark() {
        Color32::from_rgb(0xe5, 0xed, 0xf7)
    } else {
        Color32::from_rgb(0x0f, 0x17, 0x2a)
    }
}

pub fn muted() -> Color32 {
    if dark() {
        Color32::from_rgb(0x8e, 0xa0, 0xb8)
    } else {
        Color32::from_rgb(0x64, 0x74, 0x8b)
    }
}

pub fn primary() -> Color32 {
    if dark() {
        Color32::from_rgb(0x2d, 0xd4, 0xbf)
    } else {
        Color32::from_rgb(0x0f, 0x76, 0x6e)
    }
}

pub fn primary_hover() -> Color32 {
    if dark() {
        Color32::from_rgb(0x5e, 0xea, 0xd4)
    } else {
        Color32::from_rgb(0x0d, 0x94, 0x88)
    }
}

pub fn primary_soft() -> Color32 {
    if dark() {
        Color32::from_rgba_unmultiplied(45, 212, 191, 31)
    } else {
        Color32::from_rgb(0xcc, 0xfb, 0xf1)
    }
}

pub fn primary_fg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x04, 0x2f, 0x2e)
    } else {
        Color32::WHITE
    }
}

pub fn danger() -> Color32 {
    if dark() {
        Color32::from_rgb(0xf8, 0x71, 0x71)
    } else {
        Color32::from_rgb(0xdc, 0x26, 0x26)
    }
}

pub fn danger_soft() -> Color32 {
    if dark() {
        Color32::from_rgba_unmultiplied(248, 113, 113, 31)
    } else {
        Color32::from_rgb(0xfe, 0xe2, 0xe2)
    }
}

pub fn warning() -> Color32 {
    if dark() {
        Color32::from_rgb(0xfb, 0xbf, 0x24)
    } else {
        Color32::from_rgb(0xb4, 0x53, 0x09)
    }
}


pub fn success() -> Color32 {
    if dark() {
        Color32::from_rgb(0x34, 0xd3, 0x99)
    } else {
        Color32::from_rgb(0x04, 0x78, 0x57)
    }
}

pub fn success_bg() -> Color32 {
    if dark() {
        Color32::from_rgba_unmultiplied(52, 211, 153, 31)
    } else {
        Color32::from_rgb(0xd1, 0xfa, 0xe5)
    }
}

pub fn apply_style(ctx: &Context, mode: ThemeMode) {
    let is_dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => ctx.system_theme() == Some(egui::Theme::Dark),
    };
    DARK.store(is_dark, Ordering::Relaxed);
    let mut visuals = if is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = bg();
    visuals.window_fill = surface();
    visuals.window_stroke = Stroke::new(1.0, border());
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.window_shadow = ui_kit::shadow_strong();
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.popup_shadow = ui_kit::shadow_soft();
    visuals.faint_bg_color = surface_soft();
    visuals.extreme_bg_color = surface();
    visuals.text_edit_bg_color = Some(surface());
    visuals.hyperlink_color = primary();
    visuals.warn_fg_color = warning();
    visuals.error_fg_color = danger();
    visuals.override_text_color = Some(fg());
    visuals.widgets.noninteractive.bg_fill = surface();
    visuals.widgets.noninteractive.weak_bg_fill = surface_soft();
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = surface();
    visuals.widgets.inactive.weak_bg_fill = surface();
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border());
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = surface_hover();
    visuals.widgets.hovered.weak_bg_fill = surface_hover();
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, border_strong());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = primary_soft();
    visuals.widgets.active.weak_bg_fill = primary_soft();
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, primary());
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, primary());
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = surface_hover();
    visuals.widgets.open.weak_bg_fill = surface_hover();
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, border_strong());
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(13, 148, 136, 58);
    visuals.selection.stroke = Stroke::new(1.0, primary());
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = eframe::egui::vec2(8.0, 8.0);
        style.spacing.button_padding = eframe::egui::vec2(10.0, 5.0);
        style.spacing.interact_size = eframe::egui::vec2(32.0, 32.0);
        style.spacing.icon_width = 16.0;
        style.spacing.icon_width_inner = 10.0;
        style.spacing.icon_spacing = 6.0;
        style.spacing.menu_margin = eframe::egui::Margin::same(6);
        style.spacing.window_margin = eframe::egui::Margin::same(12);
        style.spacing.slider_width = 140.0;
        style.spacing.slider_rail_height = 4.0;
        style.text_styles.insert(
            TextStyle::Body,
            FontId::proportional(13.0),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(12.0, FontFamily::Name("bold".into())),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::proportional(11.0),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(18.0, FontFamily::Name("bold".into())),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::monospace(12.0),
        );
    });
}
