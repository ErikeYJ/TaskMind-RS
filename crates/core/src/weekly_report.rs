use crate::activities::is_progress_activity;
use crate::date::{parse_iso_to_local, parse_local_date, to_date_string};
use crate::models::{Project, Task, TaskActivityEntry, TaskActivityType, TaskStatus};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeeklyReportFormat {
    Text,
    Markdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeeklyReportSectionKind {
    Completed,
    Advanced,
}

impl WeeklyReportSectionKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Advanced => "advanced",
        }
    }
}

#[derive(Debug, Clone)]
pub struct WeeklyReportGroup {
    pub key: String,
    pub override_key: String,
    pub kind: WeeklyReportSectionKind,
    pub project_id: Option<String>,
    pub name: String,
    pub color: String,
    pub is_unassigned: bool,
    pub tasks: Vec<Task>,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct WeeklyReport {
    pub title: String,
    pub week_word: String,
    pub range_label: String,
    pub groups: Vec<WeeklyReportGroup>,
    pub advanced_groups: Vec<WeeklyReportGroup>,
    pub total_tasks: usize,
    pub project_count: usize,
    pub unassigned_count: usize,
    pub advanced_total: usize,
    pub advanced_project_count: usize,
    pub advanced_unassigned_count: usize,
    pub text: String,
    pub markdown: String,
}

pub struct BuildWeeklyReportOptions<'a> {
    pub week_offset: Option<i32>,
    pub week_start: NaiveDate,
    pub week_end: NaiveDate,
    pub activities: &'a [TaskActivityEntry],
    pub summary_overrides: &'a HashMap<String, String>,
}

struct ReportTaskEntry {
    task: Task,
    at: String,
}

fn limited_join(values: &[String], limit: usize) -> String {
    if values.len() <= limit {
        values.join("、")
    } else {
        format!("{}等", values[..limit].join("、"))
    }
}

fn task_line(task: &Task) -> String {
    let completed = task
        .completed_at
        .as_deref()
        .and_then(|iso| parse_iso_to_local(Some(iso)))
        .map(|dt| dt.format("%m-%d").to_string())
        .unwrap_or_default();
    [
        completed,
        task.title.clone(),
        task.client
            .as_deref()
            .map(|c| format!("客户：{c}"))
            .unwrap_or_default(),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn build_summary(
    week_word: &str,
    group_name: &str,
    unassigned: bool,
    tasks: &[Task],
    kind: WeeklyReportSectionKind,
) -> String {
    let names: Vec<String> = tasks.iter().map(|t| t.title.clone()).collect();
    let task_part = limited_join(&names, 3);
    let mut clients: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for task in tasks {
        if let Some(client) = task.client.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            if seen.insert(client.to_string()) {
                clients.push(client.to_string());
            }
        }
    }
    let client_part = if clients.is_empty() {
        String::new()
    } else {
        format!("，涉及客户：{}", limited_join(&clients, 3))
    };
    let count = tasks.len();
    match kind {
        WeeklyReportSectionKind::Advanced => {
            if unassigned {
                format!("{week_word}推进了 {count} 项未关联项目的工作（尚未完成）：{task_part}{client_part}。")
            } else {
                format!("{week_word}在「{group_name}」推进了 {count} 项工作（尚未完成）：{task_part}{client_part}。")
            }
        }
        WeeklyReportSectionKind::Completed => {
            if unassigned {
                format!("{week_word}完成了 {count} 项未关联项目的工作：{task_part}{client_part}。")
            } else {
                format!("{week_word}在「{group_name}」完成了 {count} 项工作：{task_part}{client_part}。")
            }
        }
    }
}

fn build_groups(
    entries: &[ReportTaskEntry],
    projects: &[Project],
    kind: WeeklyReportSectionKind,
    week_word: &str,
    override_scope: &str,
    overrides: &HashMap<String, String>,
) -> Vec<WeeklyReportGroup> {
    let project_by_id: HashMap<&str, &Project> =
        projects.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut groups_by_project: HashMap<String, WeeklyReportGroup> = HashMap::new();
    let mut unassigned_tasks: Vec<Task> = Vec::new();

    for entry in entries {
        let task = &entry.task;
        let project = task
            .project_id
            .as_deref()
            .and_then(|id| project_by_id.get(id).copied());
        let Some(project) = project else {
            unassigned_tasks.push(task.clone());
            continue;
        };
        let group = groups_by_project
            .entry(project.id.clone())
            .or_insert_with(|| WeeklyReportGroup {
                key: project.id.clone(),
                override_key: format!(
                    "{}:{}:{}",
                    kind.as_str(),
                    override_scope,
                    project.id
                ),
                kind,
                project_id: Some(project.id.clone()),
                name: project.name.clone(),
                color: project.color.clone(),
                is_unassigned: false,
                tasks: Vec::new(),
                summary: String::new(),
            });
        group.tasks.push(task.clone());
    }

    let mut groups = Vec::new();
    for project in projects {
        let Some(mut group) = groups_by_project.remove(&project.id) else {
            continue;
        };
        let built = build_summary(week_word, &group.name, false, &group.tasks, kind);
        group.summary = overrides
            .get(&group.override_key)
            .cloned()
            .unwrap_or(built);
        groups.push(group);
    }
    if !unassigned_tasks.is_empty() {
        let override_key = format!(
            "{}:{}:__unassigned__",
            kind.as_str(),
            override_scope
        );
        let built = build_summary(week_word, "未关联项目", true, &unassigned_tasks, kind);
        groups.push(WeeklyReportGroup {
            key: "__unassigned__".into(),
            override_key: override_key.clone(),
            kind,
            project_id: None,
            name: "未关联项目".into(),
            color: "#94a3b8".into(),
            is_unassigned: true,
            tasks: unassigned_tasks,
            summary: overrides.get(&override_key).cloned().unwrap_or(built),
        });
    }
    groups
}

fn parse_bound(date: NaiveDate) -> Option<DateTime<Local>> {
    use chrono::{LocalResult, TimeZone};
    let naive = date.and_hms_opt(0, 0, 0)?;
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(dt) => Some(dt),
        LocalResult::Ambiguous(dt, _) => Some(dt),
        LocalResult::None => None,
    }
}

pub fn build_weekly_report(
    tasks: &[Task],
    projects: &[Project],
    options: &BuildWeeklyReportOptions<'_>,
) -> WeeklyReport {
    let custom = options.week_offset.is_none();
    let week_word = if custom {
        "这段时间"
    } else {
        match options.week_offset {
            Some(0) => "本周",
            Some(-1) => "上周",
            _ => "这一周",
        }
    };
    let title = if custom {
        "工作小结"
    } else {
        match options.week_offset {
            Some(0) => "本周工作小结",
            Some(-1) => "上周工作小结",
            _ => "工作小结",
        }
    };
    let display_end = options.week_end - Duration::days(1);
    let range_label = format!(
        "{} - {}",
        options.week_start.format("%Y.%m.%d"),
        display_end.format("%m.%d")
    );
    let start_dt = parse_bound(options.week_start);
    let end_dt = parse_bound(options.week_end);
    let overrides = options.summary_overrides;
    let override_scope = format!(
        "{}_{}",
        options.week_start.format("%Y-%m-%d"),
        options.week_end.format("%Y-%m-%d")
    );

    let in_range = |iso: &str| -> bool {
        let Some(dt) = parse_iso_to_local(Some(iso)) else {
            return false;
        };
        match (start_dt, end_dt) {
            (Some(start), Some(end)) => dt >= start && dt < end,
            _ => false,
        }
    };

    let mut completed_by_id: HashMap<String, ReportTaskEntry> = HashMap::new();
    for task in tasks {
        if task.status != TaskStatus::Done {
            continue;
        }
        let Some(completed_at) = task.completed_at.as_deref() else {
            continue;
        };
        if !in_range(completed_at) {
            continue;
        }
        completed_by_id.insert(
            task.id.clone(),
            ReportTaskEntry {
                task: task.clone(),
                at: completed_at.to_string(),
            },
        );
    }
    for entry in options.activities {
        if entry.activity.kind != TaskActivityType::Completed {
            continue;
        }
        let at = &entry.activity.created_at;
        if !in_range(at) {
            continue;
        }
        if let Some(existing) = completed_by_id.get(&entry.task.id) {
            if existing.at.as_str() >= at.as_str() {
                continue;
            }
        }
        let mut task = entry.task.clone();
        task.status = TaskStatus::Done;
        task.completed_at = Some(at.clone());
        completed_by_id.insert(
            entry.task.id.clone(),
            ReportTaskEntry {
                task,
                at: at.clone(),
            },
        );
    }
    let mut completed_entries: Vec<ReportTaskEntry> = completed_by_id.into_values().collect();
    completed_entries.sort_by(|a, b| a.at.cmp(&b.at));

    let mut advanced_by_id: HashMap<String, ReportTaskEntry> = HashMap::new();
    for entry in options.activities {
        if !is_progress_activity(entry.activity.kind) {
            continue;
        }
        let at = entry.activity.created_at.clone();
        match advanced_by_id.get_mut(&entry.task.id) {
            None => {
                advanced_by_id.insert(
                    entry.task.id.clone(),
                    ReportTaskEntry {
                        task: entry.task.clone(),
                        at,
                    },
                );
            }
            Some(existing) => {
                if at > existing.at {
                    existing.at = at;
                }
            }
        }
    }
    let completed_ids: HashSet<&str> = completed_by_id_keys(&completed_entries);
    let mut advanced_entries: Vec<ReportTaskEntry> = advanced_by_id
        .into_values()
        .filter(|entry| entry.task.status != TaskStatus::Done && !completed_ids.contains(entry.task.id.as_str()))
        .collect();
    advanced_entries.sort_by(|a, b| a.at.cmp(&b.at));

    let groups = build_groups(
        &completed_entries,
        projects,
        WeeklyReportSectionKind::Completed,
        week_word,
        &override_scope,
        overrides,
    );
    let advanced_groups = build_groups(
        &advanced_entries,
        projects,
        WeeklyReportSectionKind::Advanced,
        week_word,
        &override_scope,
        overrides,
    );

    let total_tasks = completed_entries.len();
    let project_count = groups.iter().filter(|g| !g.is_unassigned).count();
    let unassigned_count = groups
        .iter()
        .find(|g| g.is_unassigned)
        .map(|g| g.tasks.len())
        .unwrap_or(0);
    let advanced_total = advanced_entries.len();
    let advanced_project_count = advanced_groups.iter().filter(|g| !g.is_unassigned).count();
    let advanced_unassigned_count = advanced_groups
        .iter()
        .find(|g| g.is_unassigned)
        .map(|g| g.tasks.len())
        .unwrap_or(0);

    let mut text_lines: Vec<String> = vec![
        title.to_string(),
        format!("日期：{range_label}"),
        String::new(),
    ];
    let mut markdown_lines: Vec<String> = vec![
        format!("## {title}"),
        format!("**日期：{range_label}**"),
        String::new(),
    ];
    if total_tasks == 0 && advanced_total == 0 {
        text_lines.push(format!("{week_word}没有已完成的任务。"));
        markdown_lines.push(format!("{week_word}没有已完成的任务。"));
    } else {
        let completed_overview = if total_tasks > 0 {
            format!(
                "{week_word}完成 {total_tasks} 项工作，涉及 {project_count} 个项目{}。",
                if unassigned_count > 0 {
                    format!("，另有 {unassigned_count} 项未关联项目")
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let advanced_overview = if advanced_total > 0 {
            format!(
                "{week_word}有 {advanced_total} 项工作有推进但尚未完成{}{}。",
                if advanced_project_count > 0 {
                    format!("，涉及 {advanced_project_count} 个项目")
                } else {
                    String::new()
                },
                if advanced_unassigned_count > 0 {
                    format!("，另有 {advanced_unassigned_count} 项未关联项目")
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let mut overview = format!("{completed_overview}{advanced_overview}");
        if overview.is_empty() {
            overview = format!("{week_word}没有已完成的任务。");
        }
        text_lines.push(overview.clone());
        text_lines.push(String::new());
        markdown_lines.push(overview);
        markdown_lines.push(String::new());

        if total_tasks > 0 {
            if advanced_total > 0 {
                text_lines.push(format!("【{week_word}完成】"));
                text_lines.push(String::new());
                markdown_lines.push(format!("## {week_word}完成"));
                markdown_lines.push(String::new());
            }
            for group in &groups {
                text_lines.push(format!(
                    "【{}】完成 {} 项",
                    group.name,
                    group.tasks.len()
                ));
                markdown_lines.push(format!(
                    "### {} · 完成 {} 项",
                    group.name,
                    group.tasks.len()
                ));
                markdown_lines.push(String::new());
                for task in &group.tasks {
                    let line = task_line(task);
                    text_lines.push(format!("- {line}"));
                    markdown_lines.push(format!("- {line}"));
                }
                text_lines.push(format!("一句话：{}", group.summary));
                text_lines.push(String::new());
                markdown_lines.push(format!("> {}", group.summary));
                markdown_lines.push(String::new());
            }
        }

        if advanced_total > 0 {
            text_lines.push(format!("【{week_word}推进（尚未完成）】"));
            text_lines.push(String::new());
            markdown_lines.push(format!("## {week_word}推进（尚未完成）"));
            markdown_lines.push(String::new());
            for group in &advanced_groups {
                text_lines.push(format!(
                    "【{}】推进 {} 项（尚未完成）",
                    group.name,
                    group.tasks.len()
                ));
                markdown_lines.push(format!(
                    "### {} · 推进 {} 项（尚未完成）",
                    group.name,
                    group.tasks.len()
                ));
                markdown_lines.push(String::new());
                for task in &group.tasks {
                    let line = task_line(task);
                    text_lines.push(format!("- {line}"));
                    markdown_lines.push(format!("- {line}"));
                }
                text_lines.push(format!("一句话：{}", group.summary));
                text_lines.push(String::new());
                markdown_lines.push(format!("> {}", group.summary));
                markdown_lines.push(String::new());
            }
        }
    }

    WeeklyReport {
        title: title.to_string(),
        week_word: week_word.to_string(),
        range_label,
        groups,
        advanced_groups,
        total_tasks,
        project_count,
        unassigned_count,
        advanced_total,
        advanced_project_count,
        advanced_unassigned_count,
        text: text_lines.join("\n").trim().to_string(),
        markdown: markdown_lines.join("\n").trim().to_string(),
    }
}

fn completed_by_id_keys(entries: &[ReportTaskEntry]) -> HashSet<&str> {
    entries.iter().map(|e| e.task.id.as_str()).collect()
}

/// 辅助：从周偏移计算周一起始日期（周一为一周开始），结果用于 UI 生成周报参数。
pub fn week_range(now: DateTime<Local>, week_offset: i32) -> (NaiveDate, NaiveDate) {
    let base = now.date_naive();
    let from_monday = base.weekday().num_days_from_monday() as i64;
    let monday = base - Duration::days(from_monday);
    let start = monday + Duration::days(week_offset as i64 * 7);
    let end = start + Duration::days(7);
    (start, end)
}

#[allow(dead_code)]
pub fn custom_range(label_start: &str, label_end: &str) -> Option<(NaiveDate, NaiveDate)> {
    let start = parse_local_date(Some(label_start))?;
    let end = parse_local_date(Some(label_end))?;
    if start > end {
        return None;
    }
    Some((start, end + Duration::days(1)))
}

#[allow(dead_code)]
pub fn format_date_display(date: NaiveDate) -> String {
    to_date_string(date)
}
