use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle,
};
use taskmind_core::settings::ThemeMode;

use crate::ui_kit;

static DARK: AtomicBool = AtomicBool::new(false);

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

// ---------------- 温润纸感 · 基础色板 ----------------
//
// 浅色：暖米纸画布 + 纸白表面 + 暖墨文字 + 松柏绿主色 + 琥珀/陶土强调
// 深色：深石墨绿而非默认蓝黑，保留同一套松柏绿体温

pub fn bg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x12, 0x15, 0x10)
    } else {
        Color32::from_rgb(0xf3, 0xee, 0xe4)
    }
}

pub fn surface() -> Color32 {
    if dark() {
        Color32::from_rgb(0x19, 0x1e, 0x18)
    } else {
        Color32::from_rgb(0xff, 0xfd, 0xf8)
    }
}

pub fn surface_soft() -> Color32 {
    if dark() {
        Color32::from_rgb(0x15, 0x1a, 0x14)
    } else {
        Color32::from_rgb(0xfa, 0xf5, 0xeb)
    }
}

pub fn surface_hover() -> Color32 {
    if dark() {
        Color32::from_rgb(0x22, 0x2a, 0x22)
    } else {
        Color32::from_rgb(0xef, 0xe8, 0xda)
    }
}

pub fn border() -> Color32 {
    if dark() {
        Color32::from_rgb(0x2a, 0x33, 0x2a)
    } else {
        Color32::from_rgb(0xe5, 0xdc, 0xcb)
    }
}

pub fn border_strong() -> Color32 {
    if dark() {
        Color32::from_rgb(0x3d, 0x4a, 0x3d)
    } else {
        Color32::from_rgb(0xcf, 0xc2, 0xab)
    }
}

pub fn fg() -> Color32 {
    if dark() {
        Color32::from_rgb(0xf0, 0xeb, 0xdf)
    } else {
        Color32::from_rgb(0x23, 0x23, 0x1f)
    }
}

pub fn muted() -> Color32 {
    if dark() {
        Color32::from_rgb(0xab, 0xa3, 0x94)
    } else {
        Color32::from_rgb(0x66, 0x5f, 0x54)
    }
}

pub fn faint() -> Color32 {
    if dark() {
        Color32::from_rgb(0x9c, 0x95, 0x87)
    } else {
        Color32::from_rgb(0x69, 0x63, 0x57)
    }
}

pub fn primary() -> Color32 {
    if dark() {
        Color32::from_rgb(0x7a, 0xc7, 0xa5)
    } else {
        Color32::from_rgb(0x1f, 0x6b, 0x58)
    }
}

pub fn primary_hover() -> Color32 {
    if dark() {
        Color32::from_rgb(0x93, 0xd8, 0xb9)
    } else {
        Color32::from_rgb(0x18, 0x58, 0x47)
    }
}

pub fn primary_soft() -> Color32 {
    if dark() {
        Color32::from_rgb(0x1c, 0x32, 0x28)
    } else {
        Color32::from_rgb(0xe3, 0xef, 0xe9)
    }
}

pub fn primary_fg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x0e, 0x20, 0x19)
    } else {
        Color32::from_rgb(0xff, 0xfd, 0xf8)
    }
}

pub fn danger() -> Color32 {
    if dark() {
        Color32::from_rgb(0xe8, 0x87, 0x72)
    } else {
        Color32::from_rgb(0xb3, 0x3a, 0x2b)
    }
}

pub fn danger_fg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x22, 0x12, 0x0e)
    } else {
        Color32::from_rgb(0xff, 0xfd, 0xf8)
    }
}

pub fn danger_soft() -> Color32 {
    if dark() {
        Color32::from_rgb(0x3a, 0x23, 0x1e)
    } else {
        Color32::from_rgb(0xf7, 0xe4, 0xde)
    }
}

pub fn danger_border() -> Color32 {
    if dark() {
        Color32::from_rgb(0x56, 0x34, 0x2c)
    } else {
        Color32::from_rgb(0xec, 0xcd, 0xc4)
    }
}

pub fn warning() -> Color32 {
    if dark() {
        Color32::from_rgb(0xe2, 0xa5, 0x5e)
    } else {
        Color32::from_rgb(0x9a, 0x57, 0x13)
    }
}

pub fn warning_soft() -> Color32 {
    if dark() {
        Color32::from_rgb(0x35, 0x28, 0x1a)
    } else {
        Color32::from_rgb(0xf7, 0xec, 0xd9)
    }
}

pub fn warning_border() -> Color32 {
    if dark() {
        Color32::from_rgb(0x4d, 0x3d, 0x28)
    } else {
        Color32::from_rgb(0xe9, 0xd3, 0xb0)
    }
}

pub fn success() -> Color32 {
    if dark() {
        Color32::from_rgb(0x7b, 0xc7, 0xa1)
    } else {
        Color32::from_rgb(0x2b, 0x6f, 0x51)
    }
}

pub fn success_bg() -> Color32 {
    if dark() {
        Color32::from_rgb(0x1c, 0x32, 0x27)
    } else {
        Color32::from_rgb(0xe3, 0xf0, 0xe7)
    }
}

pub fn accent() -> Color32 {
    if dark() {
        Color32::from_rgb(0xe0, 0xa1, 0x5b)
    } else {
        Color32::from_rgb(0xb0, 0x73, 0x25)
    }
}

pub fn overlay() -> Color32 {
    if dark() {
        Color32::from_rgba_unmultiplied(4, 7, 4, 162)
    } else {
        Color32::from_rgba_unmultiplied(35, 31, 24, 104)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Progress,
    Plum,
    Success,
    Danger,
    Warning,
    Info,
}

#[derive(Clone, Copy, Debug)]
pub struct ToneColors {
    pub fg: Color32,
    pub bg: Color32,
    pub border: Color32,
    pub dot: Color32,
}

pub fn tone(tone: Tone) -> ToneColors {
    if dark() {
        match tone {
            Tone::Neutral => ToneColors {
                fg: Color32::from_rgb(0xd0, 0xc8, 0xb8),
                bg: Color32::from_rgb(0x25, 0x2a, 0x22),
                border: Color32::from_rgb(0x3a, 0x42, 0x38),
                dot: Color32::from_rgb(0xa0, 0x98, 0x88),
            },
            Tone::Progress => ToneColors {
                fg: Color32::from_rgb(0xe5, 0xae, 0x6a),
                bg: Color32::from_rgb(0x30, 0x27, 0x1a),
                border: Color32::from_rgb(0x4b, 0x3c, 0x25),
                dot: Color32::from_rgb(0xd3, 0x96, 0x45),
            },
            Tone::Plum => ToneColors {
                fg: Color32::from_rgb(0xc9, 0xb5, 0xde),
                bg: Color32::from_rgb(0x29, 0x22, 0x32),
                border: Color32::from_rgb(0x3f, 0x34, 0x4b),
                dot: Color32::from_rgb(0xa5, 0x8b, 0xc0),
            },
            Tone::Success => ToneColors {
                fg: Color32::from_rgb(0x8d, 0xd1, 0xae),
                bg: Color32::from_rgb(0x1d, 0x30, 0x26),
                border: Color32::from_rgb(0x2e, 0x4b, 0x3a),
                dot: Color32::from_rgb(0x62, 0xb5, 0x8e),
            },
            Tone::Danger => ToneColors {
                fg: Color32::from_rgb(0xeb, 0x91, 0x7d),
                bg: Color32::from_rgb(0x38, 0x22, 0x1d),
                border: Color32::from_rgb(0x56, 0x34, 0x2c),
                dot: Color32::from_rgb(0xd8, 0x75, 0x5f),
            },
            Tone::Warning => ToneColors {
                fg: Color32::from_rgb(0xe4, 0xaf, 0x6e),
                bg: Color32::from_rgb(0x32, 0x27, 0x1a),
                border: Color32::from_rgb(0x4d, 0x3d, 0x28),
                dot: Color32::from_rgb(0xd4, 0x97, 0x4c),
            },
            Tone::Info => ToneColors {
                fg: Color32::from_rgb(0x9a, 0xc8, 0xd2),
                bg: Color32::from_rgb(0x1c, 0x2b, 0x2e),
                border: Color32::from_rgb(0x2c, 0x42, 0x46),
                dot: Color32::from_rgb(0x6f, 0xa9, 0xb3),
            },
        }
    } else {
        match tone {
            Tone::Neutral => ToneColors {
                fg: Color32::from_rgb(0x5d, 0x59, 0x4f),
                bg: Color32::from_rgb(0xf2, 0xec, 0xe1),
                border: Color32::from_rgb(0xe3, 0xd9, 0xc8),
                dot: Color32::from_rgb(0xa3, 0x9b, 0x8b),
            },
            Tone::Progress => ToneColors {
                fg: Color32::from_rgb(0x9a, 0x57, 0x13),
                bg: Color32::from_rgb(0xf8, 0xed, 0xd9),
                border: Color32::from_rgb(0xea, 0xd3, 0xac),
                dot: Color32::from_rgb(0xc6, 0x8a, 0x3a),
            },
            Tone::Plum => ToneColors {
                fg: Color32::from_rgb(0x66, 0x51, 0x7f),
                bg: Color32::from_rgb(0xf0, 0xea, 0xf4),
                border: Color32::from_rgb(0xdc, 0xcf, 0xe6),
                dot: Color32::from_rgb(0x8c, 0x76, 0xa8),
            },
            Tone::Success => ToneColors {
                fg: Color32::from_rgb(0x2b, 0x6f, 0x51),
                bg: Color32::from_rgb(0xe3, 0xf0, 0xe7),
                border: Color32::from_rgb(0xc6, 0xe0, 0xd0),
                dot: Color32::from_rgb(0x4c, 0x99, 0x75),
            },
            Tone::Danger => ToneColors {
                fg: Color32::from_rgb(0xa6, 0x3a, 0x2b),
                bg: Color32::from_rgb(0xf8, 0xe5, 0xdf),
                border: Color32::from_rgb(0xec, 0xcd, 0xc4),
                dot: Color32::from_rgb(0xc4, 0x5c, 0x4b),
            },
            Tone::Warning => ToneColors {
                fg: Color32::from_rgb(0x95, 0x56, 0x0f),
                bg: Color32::from_rgb(0xf8, 0xee, 0xdc),
                border: Color32::from_rgb(0xe9, 0xd3, 0xb0),
                dot: Color32::from_rgb(0xc4, 0x8a, 0x3a),
            },
            Tone::Info => ToneColors {
                fg: Color32::from_rgb(0x35, 0x60, 0x6b),
                bg: Color32::from_rgb(0xe7, 0xf0, 0xf0),
                border: Color32::from_rgb(0xc8, 0xdd, 0xde),
                dot: Color32::from_rgb(0x57, 0x8b, 0x92),
            },
        }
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
    visuals.window_corner_radius = CornerRadius::same(18);
    visuals.window_shadow = ui_kit::shadow_strong();
    visuals.menu_corner_radius = CornerRadius::same(12);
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
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = surface_hover();
    visuals.widgets.hovered.weak_bg_fill = surface_hover();
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, border_strong());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = primary_soft();
    visuals.widgets.active.weak_bg_fill = primary_soft();
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, primary());
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, primary());
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = surface();
    visuals.widgets.open.weak_bg_fill = surface();
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, primary());
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, fg());
    visuals.widgets.open.corner_radius = CornerRadius::same(10);

    visuals.selection.bg_fill = if is_dark {
        Color32::from_rgba_unmultiplied(0x7a, 0xc7, 0xa5, 58)
    } else {
        Color32::from_rgba_unmultiplied(0x1f, 0x6b, 0x58, 52)
    };
    visuals.selection.stroke = Stroke::new(1.0, primary());
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.handle_shape = egui::style::HandleShape::Circle;
    visuals.slider_trailing_fill = true;
    ctx.set_theme(if is_dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = eframe::egui::vec2(8.0, 8.0);
        style.spacing.button_padding = eframe::egui::vec2(10.0, 5.0);
        style.spacing.interact_size = eframe::egui::vec2(34.0, 34.0);
        style.spacing.icon_width = 16.0;
        style.spacing.icon_width_inner = 10.0;
        style.spacing.icon_spacing = 6.0;
        style.spacing.menu_margin = eframe::egui::Margin::same(8);
        style.spacing.window_margin = eframe::egui::Margin::same(14);
        style.spacing.slider_width = 140.0;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 7.0,
            handle_min_length: 28.0,
            floating_width: 3.0,
            floating_allocated_width: 3.0,
            dormant_handle_opacity: 0.24,
            active_handle_opacity: 0.45,
            interact_handle_opacity: 0.72,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.10,
            interact_background_opacity: 0.24,
            ..egui::style::ScrollStyle::floating()
        };
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(13.5, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Button, FontId::new(12.5, FontFamily::Proportional));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::new(11.5, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(21.0, ui_kit::display_family()),
        );
        style
            .text_styles
            .insert(TextStyle::Monospace, ui_kit::mono(12.5));
    });
}
