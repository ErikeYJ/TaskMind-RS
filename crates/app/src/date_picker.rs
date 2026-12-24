use std::hash::Hash;

use chrono::{Datelike, Duration as ChronoDuration, NaiveDate};
use eframe::egui::{
    self, Align, Align2, Context, Frame, Margin, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use taskmind_core::date::{is_valid_date_string, now_local, parse_local_date};

use crate::theme;
use crate::ui_kit::{self, ButtonSize, ButtonVariant, Icon};

fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta;
    (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
}

fn popup_position(anchor: Rect, screen: Rect, width: f32, height: f32) -> Pos2 {
    let x = anchor
        .left()
        .min(screen.right() - width - 8.0)
        .max(screen.left() + 8.0);
    let mut y = anchor.bottom() + 4.0;
    if y + height > screen.bottom() - 8.0 {
        y = (anchor.top() - 4.0 - height).max(screen.top() + 8.0);
    }
    Pos2::new(x, y)
}

fn clicked_outside(ctx: &Context, area_rect: Rect, anchor: Rect) -> bool {
    let clicked_pos = ctx.input(|i| {
        if i.pointer.any_click() {
            i.pointer.interact_pos()
        } else {
            None
        }
    });
    clicked_pos.is_some_and(|pos| !area_rect.contains(pos) && !anchor.contains(pos))
}

fn consume_escape(ctx: &Context) -> bool {
    ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

fn paint_day_cell(
    ui: &mut Ui,
    date: NaiveDate,
    selected: bool,
    is_today: bool,
    in_month: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 8.0, theme::primary());
    } else if hovered {
        painter.rect_filled(rect, 8.0, theme::surface_hover());
    }
    if is_today && !selected {
        painter.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.2, theme::primary()),
            StrokeKind::Inside,
        );
    }
    let color = if selected {
        theme::primary_fg()
    } else if !in_month {
        theme::faint()
    } else {
        theme::fg()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        format!("{}", date.day()),
        ui_kit::medium(12.5),
        color,
    );
    let date_text = date.format("%Y-%m-%d").to_string();
    let label = format!("选择日期 {date_text}");
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, selected, &label)
    });
    let response = response.accessible_name(label);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

pub fn date_input(
    ui: &mut Ui,
    id_salt: impl Hash + std::fmt::Debug,
    value: &mut String,
    width: f32,
    today: &str,
) -> Response {
    let base_id = ui.make_persistent_id(id_salt);
    let open_id = base_id.with("open");
    let was_open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let mut open = was_open;
    let mut opened_now = false;

    let input_w = (width - 32.0).max(70.0);
    let (response, trigger_rect) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let resp = ui_kit::text_input(
                ui,
                base_id.with("input"),
                value,
                "YYYY-MM-DD",
                input_w,
            );
            let trigger = ui_kit::icon_button(
                ui,
                Icon::CalendarDays,
                "选择日期",
                ButtonVariant::Secondary,
                ButtonSize::Xs,
            );
            if trigger.clicked() {
                open = !open;
                opened_now = open;
            }
            (resp, trigger.rect)
        })
        .inner;
    let anchor = response.rect.union(trigger_rect);

    if open && consume_escape(ui.ctx()) {
        open = false;
        opened_now = false;
    }

    if open {
        ui_kit::mark_popup_open(ui.ctx());
        let today_date = parse_local_date(Some(today)).unwrap_or_else(|| now_local().date_naive());
        let selected = parse_local_date(Some(value.trim()));
        let initial = selected.unwrap_or(today_date);
        let view_id = base_id.with("cal_view");
        let (mut year, mut month) = ui.ctx().data(|d| {
            if was_open {
                d.get_temp::<(i32, u32)>(view_id)
                    .unwrap_or((initial.year(), initial.month()))
            } else {
                (initial.year(), initial.month())
            }
        });
        let popup_w = 284.0;
        let popup_h = 330.0;
        let screen = ui.ctx().content_rect();
        let pos = popup_position(anchor, screen, popup_w, popup_h);
        let mut chosen: Option<NaiveDate> = None;
        let mut set_today = false;
        let mut clear = false;
        let mut close = false;

        let area_response = egui::Area::new(base_id.with("calendar_popup"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border_strong()))
                    .corner_radius(14.0)
                    .shadow(ui_kit::shadow_soft())
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(popup_w - 20.0);
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if ui_kit::button(
                                ui,
                                "«",
                                None,
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .on_hover_text("上一年")
                            .clicked()
                            {
                                let (y, m) = shift_month(year, month, -12);
                                year = y;
                                month = m;
                            }
                            if ui_kit::icon_button(
                                ui,
                                Icon::ChevronLeft,
                                "上个月",
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                let (y, m) = shift_month(year, month, -1);
                                year = y;
                                month = m;
                            }
                            let label = format!("{year}年{month}月");
                            ui.allocate_ui_with_layout(
                                Vec2::new(ui.available_width() - 58.0, 26.0),
                                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(label)
                                            .size(13.0)
                                            .family(ui_kit::bold_family())
                                            .color(theme::fg()),
                                    );
                                },
                            );
                            if ui_kit::icon_button(
                                ui,
                                Icon::ChevronRight,
                                "下个月",
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                let (y, m) = shift_month(year, month, 1);
                                year = y;
                                month = m;
                            }
                            if ui_kit::button(
                                ui,
                                "»",
                                None,
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .on_hover_text("下一年")
                            .clicked()
                            {
                                let (y, m) = shift_month(year, month, 12);
                                year = y;
                                month = m;
                            }
                        });
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for weekday in ["一", "二", "三", "四", "五", "六", "日"] {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(34.0, 20.0),
                                    egui::Layout::centered_and_justified(
                                        egui::Direction::LeftToRight,
                                    ),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(weekday)
                                                .size(11.0)
                                                .color(theme::muted()),
                                        );
                                    },
                                );
                            }
                        });
                        let first = NaiveDate::from_ymd_opt(year, month, 1)
                            .unwrap_or(today_date);
                        let offset = first.weekday().num_days_from_monday() as i64;
                        let start = first - ChronoDuration::days(offset);
                        for week in 0..6 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for weekday in 0..7 {
                                    let date =
                                        start + ChronoDuration::days(week * 7 + weekday);
                                    let in_month =
                                        date.year() == year && date.month() == month;
                                    if paint_day_cell(
                                        ui,
                                        date,
                                        selected == Some(date),
                                        date == today_date,
                                        in_month,
                                    ) {
                                        chosen = Some(date);
                                    }
                                }
                            });
                        }
                        ui.add_space(2.0);
                        ui_kit::hairline(ui, theme::border());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui_kit::button(
                                ui,
                                "今天",
                                None,
                                ButtonVariant::Secondary,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                set_today = true;
                            }
                            if ui_kit::button(
                                ui,
                                "清除",
                                None,
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                clear = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::button(
                                    ui,
                                    "关闭",
                                    None,
                                    ButtonVariant::Ghost,
                                    ButtonSize::Xs,
                                )
                                .clicked()
                                {
                                    close = true;
                                }
                            });
                        });
                    });
            });
        ui.ctx()
            .data_mut(|d| d.insert_temp(view_id, (year, month)));
        let area_rect = area_response.response.rect;
        if let Some(date) = chosen {
            *value = date.format("%Y-%m-%d").to_string();
            open = false;
        } else if set_today {
            *value = today.to_string();
            open = false;
        } else if clear {
            value.clear();
            open = false;
        } else if close {
            open = false;
        } else if !opened_now && clicked_outside(ui.ctx(), area_rect, anchor) {
            open = false;
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
    response
}

fn parse_time_parts(value: &str) -> Option<(u32, u32)> {
    let (hour, minute) = value.trim().split_once(':')?;
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    ((0..=23).contains(&hour) && (0..=59).contains(&minute)).then_some((hour, minute))
}

fn time_option(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    accessible: &str,
    scroll_into_view: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let hovered = response.hovered();
    if selected || hovered {
        ui.painter().rect_filled(
            rect,
            7.0,
            if selected {
                theme::primary_soft()
            } else {
                theme::surface_hover()
            },
        );
    }
    let color = if selected {
        theme::primary()
    } else {
        theme::fg()
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        ui_kit::medium(12.5),
        color,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, accessible)
    });
    let response = response.accessible_name(accessible.to_string());
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if selected && scroll_into_view {
        response.scroll_to_me(Some(Align::Center));
    }
    response.clicked()
}

pub fn time_input(
    ui: &mut Ui,
    id_salt: impl Hash + std::fmt::Debug,
    date: &mut String,
    value: &mut String,
    width: f32,
    today: &str,
) -> Response {
    let base_id = ui.make_persistent_id(id_salt);
    let open_id = base_id.with("open");
    let was_open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let mut open = was_open;
    let mut opened_now = false;

    let input_w = (width - 32.0).max(52.0);
    let (response, trigger_rect) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let resp = ui_kit::text_input(ui, base_id.with("input"), value, "HH:MM", input_w);
            let trigger = ui_kit::icon_button(
                ui,
                Icon::Clock,
                "选择时间",
                ButtonVariant::Secondary,
                ButtonSize::Xs,
            );
            if trigger.clicked() {
                open = !open;
                opened_now = open;
            }
            (resp, trigger.rect)
        })
        .inner;
    let anchor = response.rect.union(trigger_rect);

    if open && consume_escape(ui.ctx()) {
        open = false;
        opened_now = false;
    }

    if open {
        ui_kit::mark_popup_open(ui.ctx());
        let current = parse_time_parts(value);
        let popup_w = 252.0;
        let popup_h = 300.0;
        let screen = ui.ctx().content_rect();
        let pos = popup_position(anchor, screen, popup_w, popup_h);
        let mut close = false;
        let mut clear = false;

        let area_response = egui::Area::new(base_id.with("time_popup"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border_strong()))
                    .corner_radius(14.0)
                    .shadow(ui_kit::shadow_soft())
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(popup_w - 20.0);
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        ui.label(
                            egui::RichText::new("常用时间")
                                .size(11.5)
                                .color(theme::muted()),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for preset in ["09:00", "12:00", "18:00", "21:00"] {
                                if ui_kit::button(
                                    ui,
                                    preset,
                                    None,
                                    if value.trim() == preset {
                                        ButtonVariant::Soft
                                    } else {
                                        ButtonVariant::Secondary
                                    },
                                    ButtonSize::Xs,
                                )
                                .clicked()
                                {
                                    *value = preset.to_string();
                                    if !is_valid_date_string(Some(date.trim())) {
                                        *date = today.to_string();
                                    }
                                    close = true;
                                }
                            }
                        });
                        ui.add_space(2.0);
                        ui_kit::hairline(ui, theme::border());
                        ui.add_space(4.0);
                        ui_kit::left_columns(ui, 2, |cols| {
                            cols[0].label(
                                egui::RichText::new("时").size(11.5).color(theme::muted()),
                            );
                            cols[1].label(
                                egui::RichText::new("分").size(11.5).color(theme::muted()),
                            );
                            let hour_col = &mut cols[0];
                            egui::ScrollArea::vertical()
                                .id_salt(base_id.with("hours"))
                                .max_height(168.0)
                                .auto_shrink([false, true])
                                .show(hour_col, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for hour in 0..=23u32 {
                                        let selected = current.map(|(h, _)| h) == Some(hour);
                                        if time_option(
                                            ui,
                                            &format!("{hour:02}"),
                                            selected,
                                            &format!("选择小时 {hour:02}"),
                                            selected && opened_now,
                                        ) {
                                            let minute = current.map(|(_, m)| m).unwrap_or(0);
                                            *value = format!("{hour:02}:{minute:02}");
                                            if !is_valid_date_string(Some(date.trim())) {
                                                *date = today.to_string();
                                            }
                                        }
                                    }
                                });
                            let minute_col = &mut cols[1];
                            egui::ScrollArea::vertical()
                                .id_salt(base_id.with("minutes"))
                                .max_height(168.0)
                                .auto_shrink([false, true])
                                .show(minute_col, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let mut minutes: Vec<u32> = (0..60).step_by(5).collect();
                                    if let Some((_, minute)) = current {
                                        if !minutes.contains(&minute) {
                                            minutes.push(minute);
                                            minutes.sort_unstable();
                                        }
                                    }
                                    for minute in minutes {
                                        let selected =
                                            current.map(|(_, m)| m) == Some(minute);
                                        if time_option(
                                            ui,
                                            &format!("{minute:02}"),
                                            selected,
                                            &format!("选择分钟 {minute:02}"),
                                            selected && opened_now,
                                        ) {
                                            let hour = current.map(|(h, _)| h).unwrap_or(9);
                                            *value = format!("{hour:02}:{minute:02}");
                                            if !is_valid_date_string(Some(date.trim())) {
                                                *date = today.to_string();
                                            }
                                            close = true;
                                        }
                                    }
                                });
                        });
                        ui.add_space(2.0);
                        ui_kit::hairline(ui, theme::border());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui_kit::button(
                                ui,
                                "清除时间",
                                None,
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                clear = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::button(
                                    ui,
                                    "完成",
                                    None,
                                    ButtonVariant::Primary,
                                    ButtonSize::Xs,
                                )
                                .clicked()
                                {
                                    close = true;
                                }
                            });
                        });
                    });
            });
        let area_rect = area_response.response.rect;
        if clear {
            value.clear();
            open = false;
        } else if close {
            open = false;
        } else if !opened_now && clicked_outside(ui.ctx(), area_rect, anchor) {
            open = false;
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
    response
}
