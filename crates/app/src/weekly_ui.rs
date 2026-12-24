use std::collections::HashMap;

use chrono::{Duration, Local, NaiveDate, TimeZone, Utc};
use eframe::egui::{
    self, Color32, Context, Frame, Id, Margin, RichText, ScrollArea, Stroke, Vec2,
};
use taskmind_core::core::Core;
use taskmind_core::date::{format_timestamp, now_local, parse_local_date};
use taskmind_core::models::{Project, Task, TaskActivityEntry, TaskStatus};
use taskmind_core::weekly_report::{
    build_weekly_report, week_range, BuildWeeklyReportOptions, WeeklyReport, WeeklyReportFormat,
    WeeklyReportGroup,
};

use crate::theme;
use crate::ui_kit::{self, ButtonSize, ButtonVariant, Icon};

pub enum WeeklyAction {
    None,
    Notice(String, bool),
}

pub struct WeeklyUi {
    pub open: bool,
    week_offset: i32,
    custom_mode: bool,
    custom_start: String,
    custom_end: String,
    format: WeeklyReportFormat,
    summary_overrides: HashMap<String, String>,
    error: String,
    report: Option<WeeklyReport>,
    dirty: bool,
}

impl Default for WeeklyUi {
    fn default() -> Self {
        Self {
            open: false,
            week_offset: 0,
            custom_mode: false,
            custom_start: String::new(),
            custom_end: String::new(),
            format: WeeklyReportFormat::Text,
            summary_overrides: HashMap::new(),
            error: String::new(),
            report: None,
            dirty: true,
        }
    }
}

impl WeeklyUi {
    pub fn open(&mut self) {
        self.open = true;
        self.week_offset = 0;
        self.custom_mode = false;
        self.error.clear();
        self.dirty = true;
    }

    fn to_local_day_start_iso(date: NaiveDate) -> String {
        let naive = date.and_hms_opt(0, 0, 0).expect("midnight");
        match Local.from_local_datetime(&naive) {
            chrono::LocalResult::Single(dt) => dt
                .with_timezone(&Utc)
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string(),
            chrono::LocalResult::Ambiguous(a, _) => a
                .with_timezone(&Utc)
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string(),
            chrono::LocalResult::None => Utc
                .from_utc_datetime(&naive)
                .format("%Y-%m-%dT%H:%M:%S%.3fZ")
                .to_string(),
        }
    }

    fn resolve_range(&self) -> Result<(NaiveDate, NaiveDate), String> {
        if self.custom_mode {
            let start = parse_local_date(Some(self.custom_start.trim()))
                .ok_or_else(|| "自定义开始日期格式应为 YYYY-MM-DD".to_string())?;
            let end = parse_local_date(Some(self.custom_end.trim()))
                .ok_or_else(|| "自定义结束日期格式应为 YYYY-MM-DD".to_string())?;
            if start > end {
                return Err("开始日期不能晚于结束日期".to_string());
            }
            Ok((start, end + Duration::days(1)))
        } else {
            Ok(week_range(now_local(), self.week_offset))
        }
    }

    fn rebuild(&mut self, core: &Core) -> Result<(), String> {
        let (start, end) = self.resolve_range()?;
        let tasks: Vec<Task> = core.list_all_tasks().map_err(|e| e.0)?;
        let projects: Vec<Project> = core.list_projects(true).map_err(|e| e.0)?;
        let start_iso = Self::to_local_day_start_iso(start);
        let end_iso = Self::to_local_day_start_iso(end);
        let activities: Vec<TaskActivityEntry> = core
            .activity_between(&start_iso, &end_iso)
            .unwrap_or_default();
        let report = build_weekly_report(
            &tasks,
            &projects,
            &BuildWeeklyReportOptions {
                week_offset: if self.custom_mode {
                    None
                } else {
                    Some(self.week_offset)
                },
                week_start: start,
                week_end: end,
                activities: &activities,
                summary_overrides: &self.summary_overrides,
            },
        );
        self.report = Some(report);
        self.error.clear();
        self.dirty = false;
        Ok(())
    }

    pub fn show(&mut self, ctx: &Context, core: &Core) -> WeeklyAction {
        if !self.open {
            return WeeklyAction::None;
        }
        if self.dirty {
            if let Err(error) = self.rebuild(core) {
                self.error = error;
                self.report = None;
                self.dirty = false;
            }
        }

        let report = self.report.clone();
        let mut close = false;
        let mut action = WeeklyAction::None;
        let mut toggle_custom = false;
        let mut apply_custom = false;
        let mut prev_week = false;
        let mut next_week = false;
        let mut back_to_now = false;
        let mut format_changed = false;
        let mut copy_text = false;
        let mut save_text = false;
        let mut override_updates: Vec<(String, String)> = Vec::new();
        let mut override_resets: Vec<String> = Vec::new();

        let modal = egui::Modal::new(Id::unique("tm_weekly_report"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(20.0)
                    .shadow(ui_kit::shadow_strong())
                    .inner_margin(Margin::same(24))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(820.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            report
                                .as_ref()
                                .map(|r| r.title.clone())
                                .unwrap_or_else(|| "工作小结".to_string()),
                        )
                        .font(ui_kit::display(24.0))
                        .color(theme::fg()),
                    );
                    if let Some(report) = &report {
                        ui.label(
                            RichText::new(format!(
                                "{} · 完成 {} 项 · 推进中 {} 项",
                                report.range_label,
                                report.total_tasks,
                                report.advanced_total
                            ))
                            .size(12.0)
                            .color(theme::muted()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "关闭",
                            Some(Icon::X),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(10.0);

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    if ui_kit::button(
                        ui,
                        "上一周",
                        Some(Icon::ChevronLeft),
                        ButtonVariant::Secondary,
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        prev_week = true;
                    }
                    if ui_kit::button(
                        ui,
                        "下一周",
                        Some(Icon::ChevronRight),
                        ButtonVariant::Secondary,
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        next_week = true;
                    }
                    if ui_kit::button(
                        ui,
                        "回到本周",
                        None,
                        ButtonVariant::Ghost,
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        back_to_now = true;
                    }
                    if ui_kit::button(
                        ui,
                        "周视图",
                        None,
                        if !self.custom_mode {
                            ButtonVariant::Soft
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        toggle_custom = false;
                    }
                    if ui_kit::button(
                        ui,
                        "自定义范围",
                        None,
                        if self.custom_mode {
                            ButtonVariant::Soft
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        toggle_custom = true;
                    }
                });
                if self.custom_mode {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui_kit::text_input(
                            ui,
                            Id::unique("tm_weekly_custom_start"),
                            &mut self.custom_start,
                            "开始 YYYY-MM-DD",
                            136.0,
                        );
                        ui.label(RichText::new("至").size(12.0).color(theme::muted()));
                        ui_kit::text_input(
                            ui,
                            Id::unique("tm_weekly_custom_end"),
                            &mut self.custom_end,
                            "结束 YYYY-MM-DD",
                            136.0,
                        );
                        if ui_kit::button(
                            ui,
                            "应用范围",
                            None,
                            ButtonVariant::Primary,
                            ButtonSize::Xs,
                        )
                        .clicked()
                        {
                            apply_custom = true;
                        }
                    });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui_kit::field_label(ui, "格式");
                    let text_mode = self.format == WeeklyReportFormat::Text;
                    if ui_kit::button(
                        ui,
                        "纯文本",
                        None,
                        if text_mode {
                            ButtonVariant::Soft
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonSize::Xs,
                    )
                    .clicked()
                        && !text_mode
                    {
                        format_changed = true;
                    }
                    if ui_kit::button(
                        ui,
                        "Markdown",
                        None,
                        if !text_mode {
                            ButtonVariant::Soft
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonSize::Xs,
                    )
                    .clicked()
                        && text_mode
                    {
                        format_changed = true;
                    }
                });
                if !self.error.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.add_space(8.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);

                let report_for_view = report.clone();
                let weekly_body_h = (ctx.content_rect().height() * 0.56).clamp(220.0, 440.0);
                ScrollArea::vertical()
                    .max_height(weekly_body_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let Some(report) = &report_for_view else {
                            ui.label(
                                RichText::new("请调整时间范围或日期后重试")
                                    .size(12.5)
                                    .color(theme::muted()),
                            );
                            return;
                        };
                        let complete_label = if self.custom_mode {
                            "范围内完成"
                        } else {
                            "本周完成"
                        };
                        let advanced_label = if self.custom_mode {
                            "范围内仍在推进"
                        } else {
                            "仍在推进"
                        };
                        for (label, groups) in [
                            (complete_label, &report.groups),
                            (advanced_label, &report.advanced_groups),
                        ] {
                            if groups.is_empty() {
                                continue;
                            }
                            ui.label(
                                RichText::new(label)
                                    .size(12.5)
                                    .family(ui_kit::medium_family())
                                    .color(theme::primary()),
                            );
                            ui.add_space(6.0);
                            for group in groups {
                                draw_group(
                                    ui,
                                    group,
                                    &self.summary_overrides,
                                    &mut override_updates,
                                    &mut override_resets,
                                );
                            }
                            ui.add_space(4.0);
                        }
                        if report.groups.is_empty() && report.advanced_groups.is_empty() {
                            ui.label(
                                RichText::new("这段时间还没有完成或推进中的任务")
                                    .size(12.5)
                                    .color(theme::muted()),
                            );
                        }
                    });

                ui.add_space(10.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui_kit::button(
                        ui,
                        "复制全文",
                        Some(Icon::Copy),
                        ButtonVariant::Primary,
                        ButtonSize::Sm,
                    )
                    .clicked()
                    {
                        copy_text = true;
                    }
                    if ui_kit::button(
                        ui,
                        "保存为文件",
                        Some(Icon::FileText),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                    )
                    .clicked()
                    {
                        save_text = true;
                    }
                    ui.label(
                        RichText::new("分组小结可编辑，修改后全文同步更新")
                            .size(11.5)
                            .color(theme::faint()),
                    );
                });
            });
        if modal.backdrop_response.clicked() {
            close = true;
        }

        if toggle_custom {
            self.custom_mode = !self.custom_mode;
            if self.custom_mode && self.custom_start.is_empty() {
                let (start, end) = week_range(now_local(), self.week_offset);
                self.custom_start = start.format("%Y-%m-%d").to_string();
                self.custom_end = (end - Duration::days(1))
                    .format("%Y-%m-%d")
                    .to_string();
            }
            self.dirty = true;
        }
        if apply_custom {
            self.dirty = true;
        }
        if prev_week {
            if self.custom_mode {
                self.custom_mode = false;
                self.dirty = true;
            } else {
                self.week_offset -= 1;
                self.dirty = true;
            }
        }
        if next_week {
            if self.custom_mode {
                self.custom_mode = false;
                self.dirty = true;
            } else {
                self.week_offset = (self.week_offset + 1).min(0);
                self.dirty = true;
            }
        }
        if back_to_now {
            self.week_offset = 0;
            self.custom_mode = false;
            self.dirty = true;
        }
        if format_changed {
            self.format = if self.format == WeeklyReportFormat::Text {
                WeeklyReportFormat::Markdown
            } else {
                WeeklyReportFormat::Text
            };
        }
        for (key, value) in override_updates {
            self.summary_overrides.insert(key, value);
            self.dirty = true;
        }
        for key in override_resets {
            if self.summary_overrides.remove(&key).is_some() {
                self.dirty = true;
            }
        }
        if self.dirty {
            if let Err(error) = self.rebuild(core) {
                self.error = error;
            }
        }

        let current_text = self.report.as_ref().map(|r| {
            if self.format == WeeklyReportFormat::Markdown {
                r.markdown.clone()
            } else {
                r.text.clone()
            }
        });
        if copy_text {
            if let Some(text) = current_text.clone() {
                if !text.trim().is_empty() {
                    ctx.copy_text(text);
                    action = WeeklyAction::Notice("已复制周总结".into(), false);
                }
            }
        }
        if save_text {
            if let Some(text) = current_text.clone() {
                let ext = if self.format == WeeklyReportFormat::Markdown {
                    "md"
                } else {
                    "txt"
                };
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("文本文件", &[ext])
                    .set_file_name(format!("TaskMind-工作小结.{ext}"))
                    .save_file()
                {
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => action = WeeklyAction::Notice("周总结已保存".into(), false),
                        Err(error) => {
                            action = WeeklyAction::Notice(format!("保存失败：{error}"), true)
                        }
                    }
                }
            }
        }
        if close {
            self.open = false;
        }
        action
    }
}

fn draw_group(
    ui: &mut egui::Ui,
    group: &WeeklyReportGroup,
    overrides: &HashMap<String, String>,
    updates: &mut Vec<(String, String)>,
    resets: &mut Vec<String>,
) {
    let color = if group.is_unassigned {
        theme::muted()
    } else {
        parse_hex_color(&group.color)
    };
    Frame::new()
        .fill(theme::surface_soft())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(14.0)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, color);
                ui.label(
                    RichText::new(format!("{} · {} 项", group.name, group.tasks.len()))
                        .size(13.0)
                        .family(ui_kit::bold_family())
                        .color(theme::fg()),
                );
            });
            ui.add_space(4.0);
            for task in &group.tasks {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let at = format_timestamp(
                        task.completed_at
                            .as_deref()
                            .or(Some(task.updated_at.as_str())),
                    );
                    ui.label(
                        RichText::new(at)
                            .font(ui_kit::mono(11.0))
                            .color(theme::faint()),
                    );
                    ui.label(
                        RichText::new(&task.title)
                            .size(12.5)
                            .color(if task.status == TaskStatus::Done {
                                theme::fg()
                            } else {
                                theme::muted()
                            }),
                    );
                    if let Some(client) = task.client.as_deref().filter(|c| !c.trim().is_empty()) {
                        ui.label(
                            RichText::new(client)
                                .size(11.5)
                                .color(theme::muted()),
                        );
                    }
                });
            }
            let mut summary = overrides
                .get(&group.override_key)
                .cloned()
                .unwrap_or_else(|| group.summary.clone());
            ui.add_space(8.0);
            let resp = ui_kit::text_area(
                ui,
                Id::unique(("tm_weekly_summary", group.override_key.as_str())),
                &mut summary,
                "本组小结",
                f32::INFINITY,
                2,
            );
            if resp.changed() {
                updates.push((group.override_key.clone(), summary.clone()));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if ui_kit::button(
                    ui,
                    "复制本组小结",
                    Some(Icon::Copy),
                    ButtonVariant::Secondary,
                    ButtonSize::Xs,
                )
                .clicked()
                {
                    ui.ctx().copy_text(summary.clone());
                }
                if overrides.contains_key(&group.override_key)
                    && ui_kit::button(
                        ui,
                        "恢复默认",
                        Some(Icon::RotateCcw),
                        ButtonVariant::Ghost,
                        ButtonSize::Xs,
                    )
                    .clicked()
                {
                    resets.push(group.override_key.clone());
                }
            });
        });
    ui.add_space(8.0);
}

fn parse_hex_color(hex: &str) -> Color32 {
    let value = hex.trim().trim_start_matches('#');
    if value.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&value[0..2], 16),
            u8::from_str_radix(&value[2..4], 16),
            u8::from_str_radix(&value[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    theme::primary()
}
