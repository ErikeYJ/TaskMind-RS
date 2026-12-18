use eframe::egui::{
    self, Context, Frame, Id, Margin, RichText, ScrollArea, Stroke,
};
use taskmind_core::core::Core;
use taskmind_core::csv_export::{
    build_project_csv, build_task_csv, filter_tasks_for_export, ProjectCsvField, TaskCsvField,
    TaskExportScope,
};
use taskmind_core::date::{get_today_string, now_local};
use taskmind_core::models::TaskView;

use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportTab {
    Tasks,
    Projects,
}

pub enum ExportAction {
    None,
    Notice(String, bool),
}

pub struct ExportUi {
    pub open: bool,
    tab: ExportTab,
    scope: TaskExportScope,
    task_fields: Vec<TaskCsvField>,
    project_fields: Vec<ProjectCsvField>,
    error: String,
}

impl Default for ExportUi {
    fn default() -> Self {
        Self {
            open: false,
            tab: ExportTab::Tasks,
            scope: TaskExportScope::All,
            task_fields: TaskCsvField::default_fields(),
            project_fields: ProjectCsvField::default_fields(),
            error: String::new(),
        }
    }
}

impl ExportUi {
    pub fn open(&mut self) {
        self.open = true;
        self.error.clear();
    }

    fn build_tasks_csv(
        &self,
        core: &Core,
        view: TaskView,
        project_filter: Option<&str>,
    ) -> Result<String, String> {
        if self.task_fields.is_empty() {
            return Err("请至少勾选一个任务字段".to_string());
        }
        let tasks = core.list_all_tasks().map_err(|e| e.0)?;
        let projects = core.list_projects(true).map_err(|e| e.0)?;
        let today = get_today_string(now_local());
        let scoped = filter_tasks_for_export(
            &tasks,
            self.scope,
            view,
            project_filter,
            Some(&today),
        );
        Ok(build_task_csv(&scoped, &projects, &self.task_fields))
    }

    fn build_projects_csv(&self, core: &Core) -> Result<String, String> {
        if self.project_fields.is_empty() {
            return Err("请至少勾选一个项目字段".to_string());
        }
        let projects = core.list_projects(true).map_err(|e| e.0)?;
        Ok(build_project_csv(&projects, &self.project_fields))
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        core: &Core,
        view: TaskView,
        project_filter: Option<&str>,
    ) -> ExportAction {
        if !self.open {
            return ExportAction::None;
        }
        let mut close = false;
        let mut save = false;
        let mut action = ExportAction::None;
        let today = get_today_string(now_local());
        let task_count = core
            .list_all_tasks()
            .map(|tasks| {
                filter_tasks_for_export(&tasks, self.scope, view, project_filter, Some(&today))
                    .len()
            })
            .unwrap_or(0);
        let project_count = core.list_projects(true).map(|p| p.len()).unwrap_or(0);

        egui::Modal::new(Id::unique("tm_export_dialog"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(16.0)
                    .shadow(crate::ui_kit::shadow_strong())
                    .inner_margin(Margin::same(18))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(660.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("导出数据")
                            .size(17.0)
                            .strong().family(crate::ui_kit::bold_family())
                            .color(theme::fg()),
                    );
                    ui.label(
                        RichText::new("CSV 文件带 UTF-8 BOM，可直接用 Excel 打开")
                            .size(11.0)
                            .color(theme::muted()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.tab == ExportTab::Tasks, "任务 CSV")
                        .clicked()
                    {
                        self.tab = ExportTab::Tasks;
                    }
                    if ui
                        .selectable_label(self.tab == ExportTab::Projects, "项目 CSV")
                        .clicked()
                    {
                        self.tab = ExportTab::Projects;
                    }
                });
                ui.separator();

                match self.tab {
                    ExportTab::Tasks => {
                        ui.label(RichText::new("导出范围").size(11.5).color(theme::muted()));
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(
                                &mut self.scope,
                                TaskExportScope::All,
                                "全部任务",
                            );
                            ui.selectable_value(
                                &mut self.scope,
                                TaskExportScope::CurrentView,
                                "当前视图",
                            );
                            ui.selectable_value(
                                &mut self.scope,
                                TaskExportScope::CurrentProject,
                                "当前项目",
                            );
                        });
                        ui.label(RichText::new("导出字段").size(11.5).color(theme::muted()));
                        ScrollArea::vertical()
                            .max_height(320.0)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                ui.columns(2, |cols| {
                                    for (index, field) in
                                        TaskCsvField::DISPLAY_ORDER.iter().enumerate()
                                    {
                                        let col = &mut cols[index % 2];
                                        let mut checked = self.task_fields.contains(field);
                                        if col.checkbox(&mut checked, field.label()).changed() {
                                            if checked {
                                                if !self.task_fields.contains(field) {
                                                    self.task_fields.push(*field);
                                                }
                                            } else {
                                                self.task_fields.retain(|f| f != field);
                                            }
                                        }
                                    }
                                });
                            });
                    }
                    ExportTab::Projects => {
                        ui.label(RichText::new("导出字段").size(11.5).color(theme::muted()));
                        ScrollArea::vertical()
                            .max_height(320.0)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                ui.columns(2, |cols| {
                                    for (index, field) in
                                        ProjectCsvField::ALL.iter().enumerate()
                                    {
                                        let col = &mut cols[index % 2];
                                        let mut checked = self.project_fields.contains(field);
                                        if col.checkbox(&mut checked, field.label()).changed() {
                                            if checked {
                                                if !self.project_fields.contains(field) {
                                                    self.project_fields.push(*field);
                                                }
                                            } else {
                                                self.project_fields.retain(|f| f != field);
                                            }
                                        }
                                    }
                                });
                            });
                    }
                }
                if !self.error.is_empty() {
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let summary = match self.tab {
                        ExportTab::Tasks => format!(
                            "将导出 {task_count} 个任务 · 已选 {} 个字段",
                            self.task_fields.len()
                        ),
                        ExportTab::Projects => format!(
                            "将导出 {project_count} 个项目 · 已选 {} 个字段",
                            self.project_fields.len()
                        ),
                    };
                    ui.label(RichText::new(summary).size(11.5).color(theme::muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("保存 CSV…").clicked() {
                            save = true;
                        }
                    });
                });
            });

        if save {
            let stem = format!(
                "{}-{}",
                match self.tab {
                    ExportTab::Tasks => "TaskMind-任务",
                    ExportTab::Projects => "TaskMind-项目",
                },
                today.replace('-', "")
            );
            let result = match self.tab {
                ExportTab::Tasks => self.build_tasks_csv(core, view, project_filter),
                ExportTab::Projects => self.build_projects_csv(core),
            };
            match result {
                Ok(csv) => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("CSV 文件", &["csv"])
                        .set_file_name(format!("{stem}.csv"))
                        .save_file()
                    {
                        match std::fs::write(&path, csv.as_bytes()) {
                            Ok(()) => {
                                self.error.clear();
                                action = ExportAction::Notice("CSV 已导出".into(), false);
                            }
                            Err(error) => {
                                self.error = format!("保存 CSV 失败：{error}");
                            }
                        }
                    }
                }
                Err(error) => self.error = error,
            }
        }
        if close {
            self.open = false;
        }
        action
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use taskmind_core::models::CreateTaskInput;

    #[test]
    fn builds_task_and_project_csv_from_core() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let project = core
            .create_project(taskmind_core::models::CreateProjectInput {
                name: "导出项目".into(),
                color: Some("#2563eb".into()),
            })
            .unwrap();
        core.create_task(CreateTaskInput {
            title: "导出任务".into(),
            project_id: Some(project.id.clone()),
            client: Some("客户甲".into()),
            ..Default::default()
        })
        .unwrap();
        let mut ui = ExportUi::default();
        ui.open = true;
        let csv = ui
            .build_tasks_csv(&core, TaskView::AllOpen, None)
            .unwrap();
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("任务名称"));
        assert!(csv.contains("导出任务"));
        assert!(csv.contains("导出项目"));
        assert!(csv.contains("客户甲"));
        let project_csv = ui.build_projects_csv(&core).unwrap();
        assert!(project_csv.contains("导出项目"));
        ui.task_fields.clear();
        assert_eq!(
            ui.build_tasks_csv(&core, TaskView::AllOpen, None).unwrap_err(),
            "请至少勾选一个任务字段"
        );
        ui.project_fields.clear();
        assert_eq!(
            ui.build_projects_csv(&core).unwrap_err(),
            "请至少勾选一个项目字段"
        );
    }
}
