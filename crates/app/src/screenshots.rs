use eframe::egui::{
    self, Align2, Color32, Context, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use taskmind_core::media::MediaService;
use taskmind_core::models::{ScreenshotMeta, Task};

use crate::theme;
use crate::ui_kit::{self, ButtonSize, ButtonVariant, Icon};
use crate::media::ImageCache;


#[derive(Default)]
pub struct ScreenshotOutcome {
    pub pick_files: bool,
    pub open_lightbox: Option<usize>,
    pub delete_request: Option<ScreenshotMeta>,
}

pub struct LightboxState {
    pub task_id: String,
    pub index: usize,
    pub zoom: f32,
}

impl LightboxState {
    pub fn new(task_id: String, index: usize) -> Self {
        Self {
            task_id,
            index,
            zoom: 1.0,
        }
    }
}

pub enum LightboxOutcome {
    Keep,
    Close,
}

fn paint_cover(
    painter: &egui::Painter,
    texture: &egui::TextureHandle,
    rect: Rect,
    natural: Vec2,
) {
    if natural.x <= 0.0 || natural.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let target_ratio = rect.width() / rect.height();
    let tex_ratio = natural.x / natural.y;
    let uv = if tex_ratio > target_ratio {
        let frac = target_ratio / tex_ratio;
        let offset = (1.0 - frac) * 0.5;
        Rect::from_min_max(Pos2::new(offset, 0.0), Pos2::new(offset + frac, 1.0))
    } else {
        let frac = tex_ratio / target_ratio;
        let offset = (1.0 - frac) * 0.5;
        Rect::from_min_max(Pos2::new(0.0, offset), Pos2::new(1.0, offset + frac))
    };
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

pub fn show_screenshot_section(
    ui: &mut Ui,
    task: &Task,
    cache: &mut ImageCache,
    media: &MediaService,
) -> ScreenshotOutcome {
    let ctx = ui.ctx().clone();
    let mut outcome = ScreenshotOutcome::default();
    let count = task.screenshots.len();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        ui_kit::paint_icon(ui.painter(), Icon::Image, icon_rect, theme::primary(), 1.4);
        ui.label(
            RichText::new(format!("截图（{count}）"))
                .size(14.0)
                .family(ui_kit::bold_family())
                .color(theme::fg()),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui_kit::button(
                ui,
                "添加截图",
                Some(Icon::Plus),
                ButtonVariant::Secondary,
                ButtonSize::Xs,
            )
            .clicked()
            {
                outcome.pick_files = true;
            }
        });
    });
    ui.add_space(8.0);

    if count == 0 {
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 126.0), Sense::click());
        let hovered = response.hovered();
        let fill = if hovered {
            theme::primary_soft()
        } else {
            theme::surface_soft()
        };
        let border = if hovered {
            theme::primary()
        } else {
            theme::border_strong()
        };
        crate::ui_kit::dashed_panel_frame(
            ui,
            rect,
            14.0,
            fill,
            Stroke::new(1.0, border),
        );
        let painter = ui.painter().clone();
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.center().y - 26.0),
            Vec2::splat(26.0),
        );
        ui_kit::paint_icon(&painter, Icon::Image, icon_rect, theme::primary(), 1.5);
        painter.text(
            Pos2::new(rect.center().x, rect.center().y + 6.0),
            Align2::CENTER_CENTER,
            "点击添加截图",
            ui_kit::medium(12.5),
            theme::fg(),
        );
        painter.text(
            Pos2::new(rect.center().x, rect.center().y + 25.0),
            Align2::CENTER_CENTER,
            "也可以直接 Ctrl+V 粘贴微信截图",
            ui_kit::font(11.5),
            theme::muted(),
        );
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::accesskit::Role::Button,
                true,
                "点击添加截图",
            )
        });
        if response.clicked() {
            outcome.pick_files = true;
        }
        return outcome;
    }

    let gap = 8.0;
    let cell_w = ((ui.available_width() - gap) / 2.0).max(110.0);
    let cell_h = (cell_w * 0.75).max(80.0);
    let mut open_index: Option<usize> = None;
    let mut delete_shot: Option<ScreenshotMeta> = None;

    egui::Grid::new(ui.scope_id().with("tm_shots_grid"))
        .num_columns(2)
        .spacing([gap, gap])
        .show(ui, |ui| {
            for (index, shot) in task.screenshots.iter().enumerate() {
                let tex = cache.thumb(&ctx, media, shot);
                let (cell_rect, response) =
                    ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());
                let cell_id = response.id;
                let del_rect = Rect::from_min_size(
                    Pos2::new(cell_rect.right() - 34.0, cell_rect.top() + 6.0),
                    Vec2::splat(28.0),
                );
                let del_response = ui.interact(
                    del_rect,
                    cell_id.with("delete"),
                    Sense::click(),
                );
                let cell_hovered = response.hovered() || del_response.hovered();
                let painter = ui.painter();
                painter.rect_filled(cell_rect, 14.0, theme::surface_soft());
                if let Some(tex) = tex {
                    let natural = tex.resolution_vec2();
                    paint_cover(painter, &tex, cell_rect, natural);
                    // Clip corners by painting a rounded border on top.
                } else {
                    painter.text(
                        cell_rect.center(),
                        Align2::CENTER_CENTER,
                        "无法预览",
                        ui_kit::font(11.5),
                        theme::muted(),
                    );
                }
                painter.rect_stroke(
                    cell_rect,
                    14.0,
                    Stroke::new(
                        1.0,
                        if cell_hovered {
                            theme::primary()
                        } else {
                            theme::border()
                        },
                    ),
                    StrokeKind::Inside,
                );
                if cell_hovered || del_response.hovered() {
                    let bg = if del_response.hovered() {
                        Color32::from_black_alpha(165)
                    } else {
                        Color32::from_black_alpha(115)
                    };
                    painter.rect_filled(del_rect, 9.0, bg);
                    ui_kit::paint_icon(
                        painter,
                        Icon::Trash2,
                        del_rect.shrink(7.0),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 230),
                        1.3,
                    );
                }
                let accessible = format!("截图 {}", index + 1);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::accesskit::Role::Button,
                        true,
                        &accessible,
                    )
                });
                let response = response.accessible_name(accessible);
                let del_label = format!("删除截图 {}", index + 1);
                del_response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::accesskit::Role::Button,
                        true,
                        &del_label,
                    )
                });
                let del_response = del_response.accessible_name(del_label);
                if del_response.clicked() {
                    delete_shot = Some(shot.clone());
                } else if response.clicked() {
                    open_index = Some(index);
                }
                if cell_hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if (index + 1) % 2 == 0 {
                    ui.end_row();
                }
            }
        });

    ui.add_space(8.0);
    ui.label(
        RichText::new("按 Ctrl+V 可以继续追加截图。")
            .size(11.5)
            .color(theme::faint()),
    );
    outcome.open_lightbox = open_index;
    outcome.delete_request = delete_shot;
    outcome
}

pub fn show_lightbox(
    ctx: &Context,
    task: &Task,
    state: &mut LightboxState,
    cache: &mut ImageCache,
    media: &MediaService,
) -> LightboxOutcome {
    let count = task.screenshots.len();
    if count == 0 {
        return LightboxOutcome::Close;
    }
    if state.index >= count {
        state.index = 0;
        state.zoom = 1.0;
    }

    let (left, right) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
        )
    });
    if left {
        state.index = (state.index + count - 1) % count;
        state.zoom = 1.0;
    }
    if right {
        state.index = (state.index + 1) % count;
        state.zoom = 1.0;
    }

    let current = task.screenshots[state.index].clone();
    let screen = ctx.content_rect();
    let mut close = false;
    let mut prev = false;
    let mut next = false;
    let mut zoom_out = false;
    let mut zoom_in = false;
    let mut reset_zoom = false;

    let modal = egui::Modal::new(Id::unique("tm_lightbox"))
        .backdrop_color(Color32::from_black_alpha(210))
        .frame(
            Frame::new()
                .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 235))
                .inner_margin(Margin::symmetric(14, 10)),
        )
        .show(ctx, |ui| {
            ui.set_width((screen.width() - 48.0).max(480.0));
            ui.set_height((screen.height() - 48.0).max(360.0));

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} / {} · 截图预览",
                        state.index + 1,
                        count
                    ))
                    .font(ui_kit::medium(12.5))
                    .color(Color32::from_gray(232)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if lightbox_button(ui, "关闭", Some(Icon::X)) {
                        close = true;
                    }
                    if lightbox_button(ui, "重置", Some(Icon::RotateCcw)) {
                        reset_zoom = true;
                    }
                    if lightbox_button(ui, "+", Some(Icon::Plus)) {
                        zoom_in = true;
                    }
                    ui.label(
                        RichText::new(format!("{}%", (state.zoom * 100.0).round() as i32))
                            .font(ui_kit::mono(12.0))
                            .color(Color32::from_gray(220)),
                    );
                    if lightbox_button(ui, "-", None) {
                        zoom_out = true;
                    }
                    if count > 1 {
                        if lightbox_button(ui, "下一张", Some(Icon::ChevronRight)) {
                            next = true;
                        }
                        if lightbox_button(ui, "上一张", Some(Icon::ChevronLeft)) {
                            prev = true;
                        }
                    }
                });
            });
            ui.add_space(6.0);

            let tex = cache.full(ctx, media, &current);
            let avail = ui.available_size();
            if let Some(tex) = tex {
                let natural = tex.resolution_vec2();
                if natural.x > 0.0 && natural.y > 0.0 {
                    let fit = ((avail.x * 0.9) / natural.x)
                        .min((avail.y * 0.95) / natural.y)
                        .min(1.0)
                        .max(0.05);
                    let display = natural * (fit * state.zoom);
                    egui::ScrollArea::both()
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.add(
                                    egui::Image::new((tex.id(), natural))
                                        .fit_to_exact_size(display),
                                );
                            });
                        });
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("截图文件缺失或无法读取")
                            .size(14.0)
                            .color(Color32::from_gray(200)),
                    );
                });
            }
        });

    if modal.backdrop_response.clicked() {
        close = true;
    }
    if prev {
        state.index = (state.index + count - 1) % count;
        state.zoom = 1.0;
    }
    if next {
        state.index = (state.index + 1) % count;
        state.zoom = 1.0;
    }
    if zoom_in {
        state.zoom = (state.zoom + 0.5).min(3.0);
    }
    if zoom_out {
        state.zoom = (state.zoom - 0.5).max(1.0);
    }
    if reset_zoom {
        state.zoom = 1.0;
    }
    if close {
        LightboxOutcome::Close
    } else {
        LightboxOutcome::Keep
    }
}

pub enum DeleteConfirmOutcome {
    None,
    Cancel,
    Confirm,
}

pub fn show_delete_confirm(ctx: &Context, shot: &ScreenshotMeta) -> DeleteConfirmOutcome {
    let mut confirm = false;
    let mut cancel = false;
    let name = shot.file_name.clone();
    let modal = egui::Modal::new(Id::unique("tm_shot_delete_confirm"))
        .frame(
            Frame::new()
                .fill(theme::surface())
                .corner_radius(20.0)
                .shadow(ui_kit::shadow_strong())
                .inner_margin(Margin::same(24))
                .stroke(Stroke::new(1.0, theme::border())),
        )
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                RichText::new("删除这张截图？")
                    .font(ui_kit::display(21.0))
                    .color(theme::fg()),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new("截图文件会从本地删除，无法恢复。")
                    .size(12.5)
                    .color(theme::muted()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("文件：{name}"))
                    .font(ui_kit::mono(11.0))
                    .color(theme::faint()),
            );
            ui.add_space(12.0);
            ui_kit::hairline(ui, theme::border());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::button(
                        ui,
                        "删除",
                        Some(Icon::Trash2),
                        ButtonVariant::Danger,
                        ButtonSize::Sm,
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    if ui_kit::button(
                        ui,
                        "取消",
                        None,
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                    )
                    .clicked()
                    {
                        cancel = true;
                    }
                });
            });
        });
    if modal.backdrop_response.clicked() {
        cancel = true;
    }
    if confirm {
        DeleteConfirmOutcome::Confirm
    } else if cancel {
        DeleteConfirmOutcome::Cancel
    } else {
        DeleteConfirmOutcome::None
    }
}

fn lightbox_button(ui: &mut Ui, label: &str, _icon: Option<Icon>) -> bool {
    let button = egui::Button::new(
        RichText::new(label)
            .font(ui_kit::medium(12.0))
            .color(Color32::from_gray(232)),
    )
    .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 16))
    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)))
    .corner_radius(8.0);
    ui.add(button).clicked()
}
