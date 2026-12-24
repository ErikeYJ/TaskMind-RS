use crate::constants::UNASSIGNED_PROJECT_FILTER;
use crate::date::{format_timestamp, get_today_string, now_local};
use crate::models::{Project, Task, TaskView};
use crate::status::task_belongs_to_view;
use chrono::{DateTime, Local};
use std::collections::HashMap;

pub const UTF8_BOM: char = '\u{feff}';

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskCsvField {
    Title,
    Project,
    Client,
    Status,
    DueDate,
    DueTime,
    Repeat,
    ChecklistProgress,
    Checklist,
    CreatedAt,
    StartedAt,
    CompletedAt,
    Content,
    Notes,
}

impl TaskCsvField {
    pub const ALL: [TaskCsvField; 14] = [
        TaskCsvField::Title,
        TaskCsvField::Project,
        TaskCsvField::Client,
        TaskCsvField::Status,
        TaskCsvField::DueDate,
        TaskCsvField::DueTime,
        TaskCsvField::Repeat,
        TaskCsvField::ChecklistProgress,
        TaskCsvField::Checklist,
        TaskCsvField::CreatedAt,
        TaskCsvField::StartedAt,
        TaskCsvField::CompletedAt,
        TaskCsvField::Content,
        TaskCsvField::Notes,
    ];

    pub const DISPLAY_ORDER: [TaskCsvField; 14] = [
        TaskCsvField::Title,
        TaskCsvField::Project,
        TaskCsvField::Client,
        TaskCsvField::Status,
        TaskCsvField::DueDate,
        TaskCsvField::DueTime,
        TaskCsvField::Repeat,
        TaskCsvField::ChecklistProgress,
        TaskCsvField::CompletedAt,
        TaskCsvField::CreatedAt,
        TaskCsvField::StartedAt,
        TaskCsvField::Checklist,
        TaskCsvField::Content,
        TaskCsvField::Notes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "任务名称",
            Self::Project => "项目",
            Self::Client => "客户 / 来源",
            Self::Status => "状态",
            Self::DueDate => "截止日期",
            Self::DueTime => "截止时间",
            Self::Repeat => "重复规则",
            Self::ChecklistProgress => "清单进度",
            Self::Checklist => "清单明细（可选）",
            Self::CreatedAt => "创建时间",
            Self::StartedAt => "开始时间",
            Self::CompletedAt => "完成时间",
            Self::Content => "任务内容（可选）",
            Self::Notes => "备注（可选）",
        }
    }

    pub fn default_selected(self) -> bool {
        !matches!(
            self,
            Self::StartedAt | Self::Checklist | Self::Content | Self::Notes
        )
    }

    pub fn default_fields() -> Vec<Self> {
        Self::DISPLAY_ORDER
            .into_iter()
            .filter(|field| field.default_selected())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectCsvField {
    Name,
    Color,
    Pinned,
    Archived,
    OpenTaskCount,
    TotalTaskCount,
    CreatedAt,
}

impl ProjectCsvField {
    pub const ALL: [ProjectCsvField; 7] = [
        ProjectCsvField::Name,
        ProjectCsvField::Color,
        ProjectCsvField::Archived,
        ProjectCsvField::Pinned,
        ProjectCsvField::OpenTaskCount,
        ProjectCsvField::TotalTaskCount,
        ProjectCsvField::CreatedAt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "项目名称",
            Self::Color => "颜色",
            Self::Pinned => "是否置顶",
            Self::Archived => "归档状态",
            Self::OpenTaskCount => "未完成任务数",
            Self::TotalTaskCount => "总任务数",
            Self::CreatedAt => "创建时间",
        }
    }

    pub fn default_selected(self) -> bool {
        true
    }

    pub fn default_fields() -> Vec<Self> {
        Self::ALL.to_vec()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskExportScope {
    All,
    CurrentView,
    CurrentProject,
}

fn escape_csv(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\r') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn csv_document(header: &[String], rows: &[Vec<String>]) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(rows.len() + 1);
    lines.push(header.iter().map(|v| escape_csv(v)).collect::<Vec<_>>().join(","));
    for row in rows {
        lines.push(row.iter().map(|v| escape_csv(v)).collect::<Vec<_>>().join(","));
    }
    format!("{UTF8_BOM}{}\r\n", lines.join("\r\n"))
}

fn task_field_value(
    task: &Task,
    field: TaskCsvField,
    project_names: &HashMap<&str, &str>,
) -> String {
    match field {
        TaskCsvField::Title => task.title.clone(),
        TaskCsvField::Project => task
            .project_id
            .as_deref()
            .and_then(|id| project_names.get(id).copied())
            .unwrap_or("未关联项目")
            .to_string(),
        TaskCsvField::Client => task.client.clone().unwrap_or_default(),
        TaskCsvField::Status => task.status.label().to_string(),
        TaskCsvField::DueDate => task.due_date.clone().unwrap_or_default(),
        TaskCsvField::DueTime => task.due_time.clone().unwrap_or_default(),
        TaskCsvField::Repeat => task
            .repeat_rule
            .map(|r| r.label().to_string())
            .unwrap_or_default(),
        TaskCsvField::ChecklistProgress => {
            if task.checklist.is_empty() {
                String::new()
            } else {
                let done = task.checklist.iter().filter(|item| item.done).count();
                format!("{done}/{}", task.checklist.len())
            }
        }
        TaskCsvField::Checklist => task
            .checklist
            .iter()
            .map(|item| format!("{} {}", if item.done { "[x]" } else { "[ ]" }, item.title))
            .collect::<Vec<_>>()
            .join("；"),
        TaskCsvField::CreatedAt => format_timestamp(Some(&task.created_at)),
        TaskCsvField::StartedAt => format_timestamp(task.started_at.as_deref()),
        TaskCsvField::CompletedAt => format_timestamp(task.completed_at.as_deref()),
        TaskCsvField::Content => task.content.clone(),
        TaskCsvField::Notes => task.notes.clone(),
    }
}

pub fn build_task_csv(tasks: &[Task], projects: &[Project], fields: &[TaskCsvField]) -> String {
    let project_names: HashMap<&str, &str> = projects
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    let header: Vec<String> = fields.iter().map(|f| f.label().to_string()).collect();
    let rows: Vec<Vec<String>> = tasks
        .iter()
        .map(|task| {
            fields
                .iter()
                .map(|field| task_field_value(task, *field, &project_names))
                .collect()
        })
        .collect();
    csv_document(&header, &rows)
}

fn project_field_value(project: &Project, field: ProjectCsvField) -> String {
    match field {
        ProjectCsvField::Name => project.name.clone(),
        ProjectCsvField::Color => project.color.clone(),
        ProjectCsvField::Pinned => if project.pinned { "是" } else { "否" }.to_string(),
        ProjectCsvField::Archived => if project.archived_at.is_some() { "已归档" } else { "正常" }.to_string(),
        ProjectCsvField::OpenTaskCount => project.open_task_count.to_string(),
        ProjectCsvField::TotalTaskCount => project.total_task_count.to_string(),
        ProjectCsvField::CreatedAt => format_timestamp(Some(&project.created_at)),
    }
}

pub fn build_project_csv(projects: &[Project], fields: &[ProjectCsvField]) -> String {
    let header: Vec<String> = fields.iter().map(|f| f.label().to_string()).collect();
    let rows: Vec<Vec<String>> = projects
        .iter()
        .map(|project| {
            fields
                .iter()
                .map(|field| project_field_value(project, *field))
                .collect()
        })
        .collect();
    csv_document(&header, &rows)
}

pub fn filter_tasks_for_export(
    tasks: &[Task],
    scope: TaskExportScope,
    view: TaskView,
    project_filter_id: Option<&str>,
    today: Option<&str>,
) -> Vec<Task> {
    if scope == TaskExportScope::All {
        return tasks.to_vec();
    }
    let matches_project = |task: &Task| -> bool {
        match project_filter_id {
            None => true,
            Some(UNASSIGNED_PROJECT_FILTER) => task.project_id.is_none(),
            Some(id) => task.project_id.as_deref() == Some(id),
        }
    };
    if scope == TaskExportScope::CurrentProject {
        // 没有项目筛选时，“当前项目”没有可导出的范围，不能静默回退成全部任务。
        let Some(filter) = project_filter_id else {
            return Vec::new();
        };
        return tasks
            .iter()
            .filter(|task| match filter {
                UNASSIGNED_PROJECT_FILTER => task.project_id.is_none(),
                id => task.project_id.as_deref() == Some(id),
            })
            .cloned()
            .collect();
    }
    let today_owned;
    let today: &str = match today {
        Some(v) => v,
        None => {
            today_owned = get_today_string(now_local());
            &today_owned
        }
    };
    tasks
        .iter()
        .filter(|task| matches_project(task) && task_belongs_to_view(task, view, today))
        .cloned()
        .collect()
}

#[allow(dead_code)]
pub fn default_today(now: DateTime<Local>) -> String {
    get_today_string(now)
}
