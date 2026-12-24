use crate::backup::{
    is_auto_backup_due, prune_backup_files, sqlite_snapshot, timestamp_for_file, write_backup_zip,
};
use crate::constants::{
    DEFAULT_PROJECT_COLOR, MAX_SCREENSHOTS_PER_TASK, MAX_SEARCH_QUERY_CHARS,
    MAX_TASK_CLIENT_CHARS, MAX_TASK_CONTENT_CHARS, MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS,
    UNDO_TIMEOUT_MS, UNASSIGNED_PROJECT_FILTER,
};
use crate::date::{
    format_timestamp, get_today_string, is_valid_date_string, is_valid_time_string, now_iso,
    now_local, parse_iso_to_local, to_date_string,
};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::media::{MediaService, SavedImage};
use crate::models::{
    parse_repeat_rule, BackupResult, BallTopTask, BatchDeleteResult, BatchTaskResult, ChecklistRow,
    CreateProjectInput, CreateTaskInput, DeleteUndoResult, Project, ProjectRow, ProjectSuggestion,
    ScreenshotMeta, ScreenshotRow, SnoozeOption, SuggestProjectInput, Task,
    TaskAction, TaskActivity, TaskActivityEntry, TaskActivityType, TaskCounts, TaskRow,
    TaskStatus, TaskView, UndoResult, UpdateProjectInput, UpdateTaskInput,
};
use crate::repeat::next_occurrence_date;
use crate::settings::Settings;
use crate::snooze::snooze_until;
use crate::status::{next_status_for_action, task_belongs_to_view};
use chrono::{DateTime, Local, Utc};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct DeletedTaskSnapshot {
    pub task: TaskRow,
    pub screenshots: Vec<ScreenshotRow>,
    pub activities: Vec<TaskActivity>,
    pub checklist: Vec<ChecklistRow>,
}

#[derive(Debug, Clone)]
pub struct DeletedProjectSnapshot {
    pub project: ProjectRow,
    pub task_ids: Vec<String>,
}

enum UndoKind {
    Task(DeletedTaskSnapshot),
    Project(DeletedProjectSnapshot),
}

struct UndoEntry {
    kind: UndoKind,
    deadline: Instant,
}

pub struct Core {
    pub db: Db,
    pub settings: Settings,
    pub media: MediaService,
    undo_entries: HashMap<String, UndoEntry>,
    undo_timeout: Duration,
    auto_backup_running: bool,
}

struct PreparedTask {
    row: TaskRow,
    saved_images: Vec<SavedImage>,
}

fn check_text_limit(value: &str, max_chars: usize, label: &str) -> AppResult<()> {
    if value.chars().count() > max_chars {
        return Err(AppError::new(format!("{label}最多 {max_chars} 个字")));
    }
    Ok(())
}

fn clean_title(title: &str) -> AppResult<String> {
    let value = title.trim();
    if value.is_empty() {
        return Err(AppError::new("任务名称不能为空"));
    }
    check_text_limit(value, MAX_TASK_TITLE_CHARS, "任务名称")?;
    Ok(value.to_string())
}

fn clean_checklist_title(title: &str) -> AppResult<String> {
    let value = title.trim();
    if value.is_empty() {
        return Err(AppError::new("子项内容不能为空"));
    }
    if value.chars().count() > 200 {
        return Err(AppError::new("子项内容最多 200 个字"));
    }
    Ok(value.to_string())
}

fn clean_project_name(name: &str) -> AppResult<String> {
    let value = name.trim();
    if value.is_empty() {
        return Err(AppError::new("项目名称不能为空"));
    }
    if value.chars().count() > 60 {
        return Err(AppError::new("项目名称最多 60 个字"));
    }
    Ok(value.to_string())
}

fn hex_color_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^#[0-9a-fA-F]{6}$").unwrap())
}

fn clean_color(color: Option<&str>) -> AppResult<String> {
    let Some(value) = color.filter(|v| !v.trim().is_empty()) else {
        return Ok(DEFAULT_PROJECT_COLOR.to_string());
    };
    if !hex_color_regex().is_match(value) {
        return Err(AppError::new("项目颜色格式不正确"));
    }
    Ok(value.to_lowercase())
}

fn normalize_due(
    due_date: Option<&str>,
    due_time: Option<&str>,
) -> AppResult<(Option<String>, Option<String>)> {
    let date = due_date.map(str::trim).filter(|v| !v.is_empty());
    let mut time = due_time.map(str::trim).filter(|v| !v.is_empty());
    if let Some(d) = date {
        if !is_valid_date_string(Some(d)) {
            return Err(AppError::new("截止日期格式不正确"));
        }
    }
    if let Some(t) = time {
        if !is_valid_time_string(Some(t)) {
            return Err(AppError::new("截止时间格式不正确"));
        }
    }
    if date.is_none() {
        time = None;
    }
    Ok((
        date.map(str::to_string),
        time.map(str::to_string),
    ))
}

fn due_label(due_date: Option<&str>, due_time: Option<&str>) -> Option<String> {
    let date = due_date?;
    Some(match due_time {
        Some(time) if !time.is_empty() => format!("{date} {time}"),
        _ => date.to_string(),
    })
}

fn to_utc_iso(dt: DateTime<Local>) -> String {
    dt.with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

fn normalize_iso_bound(value: &str) -> AppResult<String> {
    let parsed = DateTime::parse_from_rfc3339(value.trim())
        .map_err(|_| AppError::new("时间范围无效"))?;
    Ok(parsed
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string())
}

impl Core {
    pub fn open(data_dir: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("taskmind.db");
        let db = Db::open(&db_path.to_string_lossy())?;
        let settings = Settings::load(data_dir)?;
        let media = MediaService::new(data_dir);
        Ok(Self {
            db,
            settings,
            media,
            undo_entries: HashMap::new(),
            undo_timeout: Duration::from_millis(UNDO_TIMEOUT_MS),
            auto_backup_running: false,
        })
    }

    pub fn open_in_memory(data_dir: &Path) -> AppResult<Self> {
        std::fs::create_dir_all(data_dir)?;
        let db = Db::open_memory()?;
        let settings = Settings::load(data_dir)?;
        let media = MediaService::new(data_dir);
        Ok(Self {
            db,
            settings,
            media,
            undo_entries: HashMap::new(),
            undo_timeout: Duration::from_millis(UNDO_TIMEOUT_MS),
            auto_backup_running: false,
        })
    }

    pub fn set_undo_timeout(&mut self, timeout: Duration) {
        self.undo_timeout = timeout;
    }

    fn transaction<T>(&mut self, f: impl FnOnce(&mut Self) -> AppResult<T>) -> AppResult<T> {
        self.db.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(value) => {
                self.db.conn.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(error) => {
                let _ = self.db.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    fn record_activity(
        &self,
        task_id: &str,
        kind: TaskActivityType,
        from_value: Option<String>,
        to_value: Option<String>,
        created_at: &str,
    ) -> AppResult<()> {
        self.db.activity_insert(&TaskActivity {
            id: Uuid::new_v4().to_string(),
            task_id: task_id.to_string(),
            kind,
            from_value,
            to_value,
            created_at: created_at.to_string(),
        })
    }

    fn normalize_project_id(&self, project_id: Option<&str>) -> AppResult<Option<String>> {
        let Some(id) = project_id.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        if !self.db.project_exists(id)? {
            return Err(AppError::new("项目不存在"));
        }
        Ok(Some(id.to_string()))
    }

    fn project_name(&self, project_id: Option<&str>) -> AppResult<Option<String>> {
        self.db.project_name(project_id)
    }

    // ---------------- Task queries ----------------

    pub fn list_tasks(&self, view: TaskView, project_filter: Option<&str>) -> AppResult<Vec<Task>> {
        let today = get_today_string(Local::now());
        self.db.task_list(view, &today, project_filter)
    }

    pub fn list_tasks_with_today(
        &self,
        view: TaskView,
        project_filter: Option<&str>,
        today: &str,
    ) -> AppResult<Vec<Task>> {
        self.db.task_list(view, today, project_filter)
    }

    pub fn list_all_tasks(&self) -> AppResult<Vec<Task>> {
        self.db.task_list_all()
    }

    pub fn counts(&self, project_filter: Option<&str>) -> AppResult<TaskCounts> {
        let today = get_today_string(Local::now());
        self.db.task_counts(&today, project_filter)
    }

    pub fn completed_between(&self, start_iso: &str, end_iso: &str) -> AppResult<Vec<Task>> {
        let start = normalize_iso_bound(start_iso)?;
        let end = normalize_iso_bound(end_iso)?;
        if start >= end {
            return Err(AppError::new("时间范围无效"));
        }
        self.db.task_list_completed_between(&start, &end)
    }

    pub fn activities(&self, task_id: &str) -> AppResult<Vec<TaskActivity>> {
        self.db.activity_list_by_task(task_id)
    }

    pub fn activity_between(
        &self,
        start_iso: &str,
        end_iso: &str,
    ) -> AppResult<Vec<TaskActivityEntry>> {
        let start = normalize_iso_bound(start_iso)?;
        let end = normalize_iso_bound(end_iso)?;
        if start >= end {
            return Err(AppError::new("时间范围无效"));
        }
        self.db.activity_entries_between(&start, &end)
    }

    pub fn search_tasks(&self, query: &str) -> AppResult<Vec<Task>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        check_text_limit(trimmed, MAX_SEARCH_QUERY_CHARS, "搜索关键词")?;
        self.db.task_search(trimmed, 50)
    }

    pub fn get_task(&self, id: &str) -> AppResult<Option<Task>> {
        self.db.task_get(id)
    }

    pub fn suggest_project(&self, input: &SuggestProjectInput) -> AppResult<Option<ProjectSuggestion>> {
        let client = input.client.as_deref().map(str::trim).unwrap_or("");
        if !client.is_empty() {
            let found: Option<String> = self
                .db
                .conn
                .query_row(
                    "SELECT t.project_id FROM tasks t
                     INNER JOIN projects p ON p.id = t.project_id
                     WHERE t.client = ? COLLATE NOCASE AND t.project_id IS NOT NULL AND p.archived_at IS NULL
                     ORDER BY t.updated_at DESC
                     LIMIT 1",
                    rusqlite::params![client],
                    |row| row.get(0),
                )
                .ok();
            if let Some(project_id) = found {
                return Ok(Some(ProjectSuggestion {
                    project_id,
                    reason: "client".into(),
                }));
            }
        }

        let parts = [
            input.client.as_deref(),
            input.title.as_deref(),
            input.content.as_deref(),
            input.notes.as_deref(),
        ];
        let text = parts
            .iter()
            .flatten()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("");
        if text.chars().count() < 2 {
            return Ok(None);
        }

        let mut stmt = self
            .db
            .conn
            .prepare("SELECT id, name FROM projects WHERE archived_at IS NULL")?;
        let projects: Vec<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut best: Option<(String, i64)> = None;
        for (id, name_raw) in projects {
            let name: String = name_raw
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("");
            let name_len = name.chars().count() as i64;
            if name_len < 2 {
                continue;
            }
            let mut score: i64 = 0;
            if text.contains(&name) {
                score = 1000 + name_len;
            } else if name_len >= 4 {
                let chars: Vec<char> = name.chars().collect();
                let grams: HashSet<String> = chars
                    .windows(2)
                    .map(|pair| pair.iter().collect::<String>())
                    .collect();
                let mut matches = 0i64;
                for gram in &grams {
                    if text.contains(gram) {
                        matches += 1;
                    }
                }
                if matches >= 2 && (matches as f64) / (grams.len() as f64) >= 0.4 {
                    score = matches * 10 + name_len;
                }
            }
            if score > 0 && best.as_ref().map(|b| score > b.1).unwrap_or(true) {
                best = Some((id, score));
            }
        }
        Ok(best.map(|(project_id, _)| ProjectSuggestion {
            project_id,
            reason: "content".into(),
        }))
    }

    // ---------------- Task mutations ----------------

    fn cleanup_images(&self, images: &[SavedImage]) {
        for image in images {
            self.media
                .delete_files(&image.file_name, image.thumb_name.as_deref());
        }
    }

    fn prepare_create(&self, input: &CreateTaskInput, now: &str) -> AppResult<PreparedTask> {
        let title = clean_title(&input.title)?;
        let content = input.content.as_deref().unwrap_or("").trim();
        check_text_limit(content, MAX_TASK_CONTENT_CHARS, "任务内容")?;
        let client = input
            .client
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if let Some(client) = client {
            check_text_limit(client, MAX_TASK_CLIENT_CHARS, "客户 / 来源")?;
        }
        let notes = input.notes.as_deref().unwrap_or("").trim();
        check_text_limit(notes, MAX_TASK_NOTES_CHARS, "备注")?;
        let due = normalize_due(input.due_date.as_deref(), input.due_time.as_deref())?;
        if input.screenshots.len() > MAX_SCREENSHOTS_PER_TASK {
            return Err(AppError::new(format!(
                "每个任务最多 {MAX_SCREENSHOTS_PER_TASK} 张截图"
            )));
        }
        let project_id = self.normalize_project_id(input.project_id.as_deref())?;
        let repeat_rule = input.repeat_rule;
        let mut saved_images = Vec::new();
        for screenshot in &input.screenshots {
            match self.media.save_image(&screenshot.data_url) {
                Ok(image) => saved_images.push(image),
                Err(error) => {
                    self.cleanup_images(&saved_images);
                    return Err(error);
                }
            }
        }
        let row = TaskRow {
            id: Uuid::new_v4().to_string(),
            title,
            content: content.to_string(),
            client: client.map(str::to_string),
            notes: notes.to_string(),
            project_id,
            due_date: due.0,
            due_time: due.1,
            repeat_rule: repeat_rule.map(|r| r.as_str().to_string()),
            repeat_next_task_id: None,
            snooze_until: None,
            status: "todo".into(),
            status_before_suspend: None,
            status_before_done: None,
            started_at: None,
            suspended_at: None,
            completed_at: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        };
        Ok(PreparedTask {
            row,
            saved_images,
        })
    }

    fn insert_prepared(&self, prepared: &PreparedTask, now: &str) -> AppResult<()> {
        self.db.task_insert(&prepared.row)?;
        for image in &prepared.saved_images {
            let row = image.to_row(&prepared.row.id, now);
            self.db.task_insert_screenshot(&row)?;
        }
        self.record_activity(
            &prepared.row.id,
            TaskActivityType::Created,
            None,
            Some("todo".into()),
            now,
        )?;
        Ok(())
    }

    pub fn create_task(&mut self, input: CreateTaskInput) -> AppResult<Task> {
        let now = now_iso();
        let prepared = self.prepare_create(&input, &now)?;
        let result = self.transaction(|core| core.insert_prepared(&prepared, &now));
        if let Err(error) = result {
            self.cleanup_images(&prepared.saved_images);
            return Err(error);
        }
        self.db
            .task_get(&prepared.row.id)?
            .ok_or_else(|| AppError::new("创建任务失败"))
    }

    pub fn create_tasks(&mut self, inputs: Vec<CreateTaskInput>) -> AppResult<Vec<Task>> {
        if inputs.is_empty() {
            return Err(AppError::new("没有可创建的任务"));
        }
        if inputs.len() > 20 {
            return Err(AppError::new("一次最多添加 20 个任务"));
        }
        let now = now_iso();
        let mut prepared_list: Vec<PreparedTask> = Vec::new();
        for input in &inputs {
            match self.prepare_create(input, &now) {
                Ok(prepared) => prepared_list.push(prepared),
                Err(error) => {
                    for prepared in &prepared_list {
                        self.cleanup_images(&prepared.saved_images);
                    }
                    return Err(error);
                }
            }
        }
        let result = self.transaction(|core| {
            for prepared in &prepared_list {
                core.insert_prepared(prepared, &now)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            for prepared in &prepared_list {
                self.cleanup_images(&prepared.saved_images);
            }
            return Err(error);
        }
        let ids: Vec<String> = prepared_list.iter().map(|p| p.row.id.clone()).collect();
        let created = self.db.tasks_get_many(&ids)?;
        if created.len() != prepared_list.len() {
            return Err(AppError::new("创建任务失败"));
        }
        let mut by_id: HashMap<String, Task> = created.into_iter().map(|t| (t.id.clone(), t)).collect();
        Ok(ids.into_iter().filter_map(|id| by_id.remove(&id)).collect())
    }

    pub fn update_task(&mut self, id: &str, patch: UpdateTaskInput) -> AppResult<Task> {
        let existing = self
            .db
            .task_get_row(id)?
            .ok_or_else(|| AppError::new("任务不存在"))?;
        let now = now_iso();
        let mut updated = existing.clone();
        updated.updated_at = now.clone();

        if let Some(title) = &patch.title {
            updated.title = clean_title(title)?;
        }
        if let Some(content) = &patch.content {
            let value = content.trim();
            check_text_limit(value, MAX_TASK_CONTENT_CHARS, "任务内容")?;
            updated.content = value.to_string();
        }
        if let Some(client) = &patch.client {
            let value = client
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty());
            if let Some(client) = value {
                check_text_limit(client, MAX_TASK_CLIENT_CHARS, "客户 / 来源")?;
            }
            updated.client = value.map(str::to_string);
        }
        if let Some(notes) = &patch.notes {
            let value = notes.trim();
            check_text_limit(value, MAX_TASK_NOTES_CHARS, "备注")?;
            updated.notes = value.to_string();
        }
        if let Some(rule) = &patch.repeat_rule {
            updated.repeat_rule = rule.map(|r| r.as_str().to_string());
        }
        let mut project_changed = false;
        if let Some(project_id) = &patch.project_id {
            let normalized = self.normalize_project_id(project_id.as_deref())?;
            updated.project_id = normalized;
            project_changed = true;
        }
        let mut due_changed = false;
        if patch.due_date.is_some() || patch.due_time.is_some() {
            let date = match &patch.due_date {
                Some(v) => v.as_deref(),
                None => existing.due_date.as_deref(),
            };
            let time = match &patch.due_time {
                Some(v) => v.as_deref(),
                None => existing.due_time.as_deref(),
            };
            let due = normalize_due(date, time)?;
            updated.due_date = due.0;
            updated.due_time = due.1;
            due_changed = true;
        }

        let from_project_name = self.project_name(existing.project_id.as_deref())?;
        let to_project_name = self.project_name(updated.project_id.as_deref())?;
        let from_due = due_label(existing.due_date.as_deref(), existing.due_time.as_deref());
        let to_due = due_label(updated.due_date.as_deref(), updated.due_time.as_deref());

        self.transaction(|core| {
            core.db.task_update_row(&updated)?;
            if project_changed && updated.project_id != existing.project_id {
                core.record_activity(
                    id,
                    TaskActivityType::ProjectChanged,
                    from_project_name.clone(),
                    to_project_name.clone(),
                    &now,
                )?;
            }
            if due_changed && from_due != to_due {
                core.record_activity(
                    id,
                    TaskActivityType::DueChanged,
                    from_due.clone(),
                    to_due.clone(),
                    &now,
                )?;
            }
            Ok(())
        })?;
        self.db
            .task_get(id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    fn action_activity_type(action: TaskAction) -> TaskActivityType {
        match action {
            TaskAction::Start => TaskActivityType::Started,
            TaskAction::Suspend => TaskActivityType::Suspended,
            TaskAction::Resume => TaskActivityType::Resumed,
            TaskAction::Complete => TaskActivityType::Completed,
            TaskAction::Restore => TaskActivityType::Restored,
        }
    }

    fn apply_transition(
        &mut self,
        existing: &TaskRow,
        action: TaskAction,
        now: &str,
    ) -> AppResult<bool> {
        let current_status = TaskStatus::from_str(&existing.status).unwrap_or(TaskStatus::Todo);
        let before_suspend = existing
            .status_before_suspend
            .as_deref()
            .and_then(TaskStatus::from_str);
        let before_done = existing
            .status_before_done
            .as_deref()
            .and_then(TaskStatus::from_str);
        let Some(next) = next_status_for_action(current_status, action, before_suspend, before_done)
        else {
            return Ok(false);
        };

        let mut updated = existing.clone();
        updated.status = next.as_str().to_string();
        updated.updated_at = now.to_string();
        match action {
            TaskAction::Start => {
                if updated.started_at.is_none() {
                    updated.started_at = Some(now.to_string());
                }
            }
            TaskAction::Suspend => {
                updated.status_before_suspend = Some(existing.status.clone());
                updated.suspended_at = Some(now.to_string());
                updated.snooze_until = None;
            }
            TaskAction::Resume => {
                updated.status_before_suspend = None;
                updated.suspended_at = None;
            }
            TaskAction::Complete => {
                updated.status_before_done = Some(existing.status.clone());
                updated.completed_at = Some(now.to_string());
                updated.snooze_until = None;
            }
            TaskAction::Restore => {
                updated.status_before_done = None;
                updated.completed_at = None;
                if next != TaskStatus::Suspended {
                    updated.status_before_suspend = None;
                    updated.suspended_at = None;
                }
            }
        }

        if action == TaskAction::Complete
            && existing.repeat_rule.is_some()
            && existing.repeat_next_task_id.is_none()
        {
            let rule = existing
                .repeat_rule
                .as_deref()
                .and_then(parse_repeat_rule)
                .ok_or_else(|| AppError::new("任务没有重复规则"))?;
            let completed_at = parse_iso_to_local(Some(now)).unwrap_or_else(now_local);
            let next_due = next_occurrence_date(existing.due_date.as_deref(), rule, completed_at);
            let next_row = TaskRow {
                id: Uuid::new_v4().to_string(),
                title: existing.title.clone(),
                content: existing.content.clone(),
                client: existing.client.clone(),
                notes: existing.notes.clone(),
                project_id: existing.project_id.clone(),
                due_date: Some(next_due),
                due_time: existing.due_time.clone(),
                repeat_rule: existing.repeat_rule.clone(),
                repeat_next_task_id: None,
                snooze_until: None,
                status: "todo".into(),
                status_before_suspend: None,
                status_before_done: None,
                started_at: None,
                suspended_at: None,
                completed_at: None,
                created_at: now.to_string(),
                updated_at: now.to_string(),
            };
            self.db.task_insert(&next_row)?;
            self.record_activity(
                &next_row.id,
                TaskActivityType::Created,
                None,
                Some("todo".into()),
                now,
            )?;
            updated.repeat_next_task_id = Some(next_row.id);
        }

        self.db.task_update_row(&updated)?;
        self.record_activity(
            &existing.id,
            Self::action_activity_type(action),
            Some(existing.status.clone()),
            Some(updated.status.clone()),
            now,
        )?;
        Ok(true)
    }

    pub fn transition(&mut self, id: &str, action: TaskAction) -> AppResult<Task> {
        let existing = self
            .db
            .task_get_row(id)?
            .ok_or_else(|| AppError::new("任务不存在"))?;
        let now = now_iso();
        let mut applied = false;
        self.transaction(|core| {
            applied = core.apply_transition(&existing, action, &now)?;
            Ok(())
        })?;
        if !applied {
            return Err(AppError::new("当前状态不能执行这个操作"));
        }
        self.db
            .task_get(id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    pub fn batch_transition(
        &mut self,
        ids: &[String],
        action: TaskAction,
    ) -> AppResult<BatchTaskResult> {
        let now = now_iso();
        let mut updated = 0i64;
        let mut skipped = 0i64;
        self.transaction(|core| {
            for id in ids {
                let Some(existing) = core.db.task_get_row(id)? else {
                    skipped += 1;
                    continue;
                };
                if core.apply_transition(&existing, action, &now)? {
                    updated += 1;
                } else {
                    skipped += 1;
                }
            }
            Ok(())
        })?;
        Ok(BatchTaskResult { updated, skipped })
    }

    pub fn batch_set_project(
        &mut self,
        ids: &[String],
        project_id: Option<&str>,
    ) -> AppResult<BatchTaskResult> {
        let normalized = self.normalize_project_id(project_id)?;
        let to_name = self.project_name(normalized.as_deref())?;
        let now = now_iso();
        let mut updated = 0i64;
        let mut skipped = 0i64;
        self.transaction(|core| {
            for id in ids {
                let Some(mut row) = core.db.task_get_row(id)? else {
                    skipped += 1;
                    continue;
                };
                let from_name = core.project_name(row.project_id.as_deref())?;
                let changed = row.project_id != normalized;
                row.project_id = normalized.clone();
                row.updated_at = now.clone();
                core.db.task_update_row(&row)?;
                if changed {
                    core.record_activity(
                        id,
                        TaskActivityType::ProjectChanged,
                        from_name,
                        to_name.clone(),
                        &now,
                    )?;
                }
                updated += 1;
            }
            Ok(())
        })?;
        Ok(BatchTaskResult { updated, skipped })
    }

    pub fn set_snooze(&mut self, id: &str, option: Option<SnoozeOption>) -> AppResult<Task> {
        let existing = self
            .db
            .task_get_row(id)?
            .ok_or_else(|| AppError::new("任务不存在"))?;
        let now = now_iso();
        if option.is_none() {
            let mut row = existing;
            row.snooze_until = None;
            row.updated_at = now;
            self.db.task_update_row(&row)?;
        } else {
            let status = TaskStatus::from_str(&existing.status).unwrap_or(TaskStatus::Todo);
            if status != TaskStatus::Todo && status != TaskStatus::InProgress {
                return Err(AppError::new("只有未完成的任务可以设置稍后提醒"));
            }
            let until = to_utc_iso(snooze_until(option.unwrap(), Local::now()));
            let mut row = existing.clone();
            let from = existing.snooze_until.clone();
            row.snooze_until = Some(until.clone());
            row.updated_at = now.clone();
            self.transaction(|core| {
                core.db.task_update_row(&row)?;
                core.record_activity(
                    id,
                    TaskActivityType::Snoozed,
                    from,
                    Some(until),
                    &now,
                )?;
                Ok(())
            })?;
        }
        self.db
            .task_get(id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    pub fn clear_snooze(&mut self, id: &str) -> AppResult<()> {
        self.db.task_clear_snooze(id)
    }

    // ---------------- Checklist ----------------

    fn touch_task(&self, task_id: &str, now: &str) -> AppResult<()> {
        if let Some(mut row) = self.db.task_get_row(task_id)? {
            row.updated_at = now.to_string();
            self.db.task_update_row(&row)?;
        }
        Ok(())
    }

    pub fn add_checklist_item(&mut self, task_id: &str, title: &str) -> AppResult<Task> {
        if self.db.task_get_row(task_id)?.is_none() {
            return Err(AppError::new("任务不存在"));
        }
        let value = clean_checklist_title(title)?;
        let now = now_iso();
        let sort_order = self.db.checklist_max_sort_order(task_id)? + 1;
        let row = ChecklistRow {
            id: Uuid::new_v4().to_string(),
            task_id: task_id.to_string(),
            title: value,
            done: 0,
            sort_order,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        self.transaction(|core| {
            core.db.checklist_insert(&row)?;
            core.touch_task(task_id, &now)?;
            Ok(())
        })?;
        self.db
            .task_get(task_id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    pub fn update_checklist_item(
        &mut self,
        item_id: &str,
        title: Option<String>,
        done: Option<bool>,
    ) -> AppResult<Task> {
        let mut item = self
            .db
            .checklist_get_row(item_id)?
            .ok_or_else(|| AppError::new("子项不存在"))?;
        let now = now_iso();
        if let Some(title) = title {
            item.title = clean_checklist_title(&title)?;
        }
        if let Some(done) = done {
            item.done = if done { 1 } else { 0 };
        }
        item.updated_at = now.clone();
        let task_id = item.task_id.clone();
        self.transaction(|core| {
            core.db.checklist_update_row(&item)?;
            core.touch_task(&task_id, &now)?;
            Ok(())
        })?;
        self.db
            .task_get(&task_id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    pub fn delete_checklist_item(&mut self, item_id: &str) -> AppResult<Task> {
        let item = self
            .db
            .checklist_get_row(item_id)?
            .ok_or_else(|| AppError::new("子项不存在"))?;
        let now = now_iso();
        let task_id = item.task_id.clone();
        self.transaction(|core| {
            core.db.checklist_delete(item_id)?;
            let remaining = core.db.checklist_list_rows_by_task(&task_id)?;
            for (index, mut row) in remaining.into_iter().enumerate() {
                if row.sort_order != index as i64 {
                    row.sort_order = index as i64;
                    core.db.checklist_update_row(&row)?;
                }
            }
            core.touch_task(&task_id, &now)?;
            Ok(())
        })?;
        self.db
            .task_get(&task_id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    pub fn move_checklist_item(&mut self, item_id: &str, direction: &str) -> AppResult<Task> {
        let item = self
            .db
            .checklist_get_row(item_id)?
            .ok_or_else(|| AppError::new("子项不存在"))?;
        let task_id = item.task_id.clone();
        let rows = self.db.checklist_list_rows_by_task(&task_id)?;
        let Some(index) = rows.iter().position(|r| r.id == item_id) else {
            return self
                .db
                .task_get(&task_id)?
                .ok_or_else(|| AppError::new("任务不存在"));
        };
        let target = match direction {
            "up" => index as isize - 1,
            "down" => index as isize + 1,
            _ => index as isize,
        };
        if target < 0 || target >= rows.len() as isize {
            return self
                .db
                .task_get(&task_id)?
                .ok_or_else(|| AppError::new("任务不存在"));
        }
        let mut reordered = rows.clone();
        reordered.swap(index, target as usize);
        let now = now_iso();
        self.transaction(|core| {
            for (position, mut row) in reordered.into_iter().enumerate() {
                if row.sort_order != position as i64 {
                    row.sort_order = position as i64;
                    core.db.checklist_update_row(&row)?;
                }
            }
            core.touch_task(&task_id, &now)?;
            Ok(())
        })?;
        self.db
            .task_get(&task_id)?
            .ok_or_else(|| AppError::new("任务不存在"))
    }

    // ---------------- Delete / undo ----------------

    fn delete_task_snapshot(&self, id: &str) -> AppResult<Option<DeletedTaskSnapshot>> {
        let Some(row) = self.db.task_get_row(id)? else {
            return Ok(None);
        };
        let screenshots = self.db.task_list_screenshot_rows(id)?;
        let activities = self.db.activity_list_by_task(id)?;
        let checklist = self.db.checklist_list_rows_by_task(id)?;
        self.db.task_delete(id)?;
        Ok(Some(DeletedTaskSnapshot {
            task: row,
            screenshots,
            activities,
            checklist,
        }))
    }

    fn restore_deleted_task(&mut self, snapshot: &DeletedTaskSnapshot) -> AppResult<Task> {
        if self.db.task_get_row(&snapshot.task.id)?.is_some() {
            return Err(AppError::new("任务已经存在，无法撤销"));
        }
        let project_id = snapshot.task.project_id.clone();
        let project_exists = match project_id.as_deref() {
            Some(pid) => self.db.project_exists(pid)?,
            None => false,
        };
        let mut row = snapshot.task.clone();
        if !project_exists {
            row.project_id = None;
        }
        self.transaction(|core| {
            core.db.task_insert(&row)?;
            for screenshot in &snapshot.screenshots {
                core.db.task_insert_screenshot(screenshot)?;
            }
            for activity in &snapshot.activities {
                core.db.activity_insert(activity)?;
            }
            for item in &snapshot.checklist {
                core.db.checklist_insert(item)?;
            }
            Ok(())
        })?;
        self.db
            .task_get(&row.id)?
            .ok_or_else(|| AppError::new("恢复任务失败"))
    }

    fn finalize_deleted_task(&self, snapshot: &DeletedTaskSnapshot) {
        for row in &snapshot.screenshots {
            self.media.delete_files(&row.file_name, row.thumb_name.as_deref());
        }
    }

    pub fn delete_task_direct(&mut self, id: &str) -> AppResult<()> {
        let Some(row) = self.db.task_get_row(id)? else {
            return Ok(());
        };
        let screenshots = self.db.task_list_screenshot_rows(&row.id)?;
        self.db.task_delete(id)?;
        for shot in screenshots {
            self.media.delete_files(&shot.file_name, shot.thumb_name.as_deref());
        }
        Ok(())
    }

    fn delete_project_snapshot(&mut self, id: &str) -> AppResult<Option<DeletedProjectSnapshot>> {
        let Some(row) = self.db.project_get_row(id)? else {
            return Ok(None);
        };
        let task_ids = self.db.task_ids_for_project(id)?;
        self.db.project_delete(id)?;
        Ok(Some(DeletedProjectSnapshot {
            project: row,
            task_ids,
        }))
    }

    fn restore_deleted_project(&mut self, snapshot: &DeletedProjectSnapshot) -> AppResult<Project> {
        if self.db.project_exists(&snapshot.project.id)? {
            return Err(AppError::new("项目已经存在，无法撤销"));
        }
        let restore_result = self.transaction(|core| {
            core.db.project_insert(&snapshot.project)?;
            for task_id in &snapshot.task_ids {
                core.db.conn.execute(
                    "UPDATE tasks SET project_id = ? WHERE id = ?",
                    rusqlite::params![snapshot.project.id, task_id],
                )?;
            }
            Ok(())
        });
        if let Err(error) = restore_result {
            if error.0.contains("UNIQUE") || error.0.contains("项目名称已存在") {
                return Err(AppError::new("项目名称已被占用，无法撤销"));
            }
            return Err(error);
        }
        self.db
            .project_get(&snapshot.project.id)?
            .ok_or_else(|| AppError::new("恢复项目失败"))
    }

    pub fn delete_task_undo(&mut self, id: &str) -> AppResult<DeleteUndoResult> {
        let snapshot = self.delete_task_snapshot(id)?;
        let Some(snapshot) = snapshot else {
            return Ok(DeleteUndoResult {
                ok: true,
                undo_token: None,
                message: Some("任务不存在或已删除".into()),
            });
        };
        let token = Uuid::new_v4().to_string();
        let deadline = Instant::now() + self.undo_timeout;
        self.undo_entries.insert(
            token.clone(),
            UndoEntry {
                kind: UndoKind::Task(snapshot),
                deadline,
            },
        );
        Ok(DeleteUndoResult {
            ok: true,
            undo_token: Some(token),
            message: None,
        })
    }

    pub fn delete_tasks_undo(&mut self, ids: &[String]) -> AppResult<BatchDeleteResult> {
        let mut snapshots = Vec::new();
        self.transaction(|core| {
            for id in ids {
                if let Some(snapshot) = core.delete_task_snapshot(id)? {
                    snapshots.push(snapshot);
                }
            }
            Ok(())
        })?;
        let mut tokens = Vec::new();
        for snapshot in snapshots.into_iter() {
            let token = Uuid::new_v4().to_string();
            let deadline = Instant::now() + self.undo_timeout;
            self.undo_entries.insert(
                token.clone(),
                UndoEntry {
                    kind: UndoKind::Task(snapshot),
                    deadline,
                },
            );
            tokens.push(token);
        }
        Ok(BatchDeleteResult {
            deleted: tokens.len() as i64,
            undo_tokens: tokens,
        })
    }

    pub fn delete_project_undo(&mut self, id: &str) -> AppResult<DeleteUndoResult> {
        let snapshot = self.delete_project_snapshot(id)?;
        let Some(snapshot) = snapshot else {
            return Ok(DeleteUndoResult {
                ok: true,
                undo_token: None,
                message: Some("项目不存在或已删除".into()),
            });
        };
        let token = Uuid::new_v4().to_string();
        let deadline = Instant::now() + self.undo_timeout;
        self.undo_entries.insert(
            token.clone(),
            UndoEntry {
                kind: UndoKind::Project(snapshot),
                deadline,
            },
        );
        Ok(DeleteUndoResult {
            ok: true,
            undo_token: Some(token),
            message: None,
        })
    }

    pub fn undo_restore(&mut self, token: &str) -> UndoResult {
        let Some(entry) = self.undo_entries.remove(token) else {
            return UndoResult {
                ok: false,
                message: "撤销已过期".into(),
            };
        };
        if entry.deadline <= Instant::now() {
            if let UndoKind::Task(snapshot) = &entry.kind {
                self.finalize_deleted_task(snapshot);
            }
            return UndoResult {
                ok: false,
                message: "撤销已过期".into(),
            };
        }
        match entry.kind {
            UndoKind::Task(snapshot) => match self.restore_deleted_task(&snapshot) {
                Ok(_) => UndoResult {
                    ok: true,
                    message: "任务已恢复".into(),
                },
                Err(error) => UndoResult {
                    ok: false,
                    message: error.0,
                },
            },
            UndoKind::Project(snapshot) => match self.restore_deleted_project(&snapshot) {
                Ok(_) => UndoResult {
                    ok: true,
                    message: "项目已恢复".into(),
                },
                Err(error) => UndoResult {
                    ok: false,
                    message: error.0,
                },
            },
        }
    }

    pub fn undo_purge_expired(&mut self, now: Instant) {
        let expired: Vec<String> = self
            .undo_entries
            .iter()
            .filter(|(_, entry)| entry.deadline <= now)
            .map(|(token, _)| token.clone())
            .collect();
        for token in expired {
            if let Some(entry) = self.undo_entries.remove(&token) {
                if let UndoKind::Task(snapshot) = entry.kind {
                    self.finalize_deleted_task(&snapshot);
                }
            }
        }
    }

    pub fn undo_dispose(&mut self) {
        let entries: Vec<UndoEntry> = self.undo_entries.drain().map(|(_, e)| e).collect();
        for entry in entries {
            if let UndoKind::Task(snapshot) = entry.kind {
                self.finalize_deleted_task(&snapshot);
            }
        }
    }

    // ---------------- Screenshots ----------------

    pub fn add_screenshot(&mut self, task_id: &str, data_url: &str) -> AppResult<ScreenshotMeta> {
        let task = self
            .db
            .task_get(task_id)?
            .ok_or_else(|| AppError::new("任务不存在"))?;
        if task.screenshots.len() >= MAX_SCREENSHOTS_PER_TASK {
            return Err(AppError::new(format!(
                "每个任务最多 {MAX_SCREENSHOTS_PER_TASK} 张截图"
            )));
        }
        let saved = self.media.save_image(data_url)?;
        let now = now_iso();
        let row = saved.to_row(task_id, &now);
        match self.db.task_insert_screenshot(&row) {
            Ok(meta) => {
                self.touch_task(task_id, &now)?;
                Ok(meta)
            }
            Err(error) => {
                self.media.delete_files(&saved.file_name, saved.thumb_name.as_deref());
                Err(error)
            }
        }
    }

    pub fn delete_screenshot(&mut self, id: &str) -> AppResult<()> {
        let Some(row) = self.db.task_get_screenshot_row(id)? else {
            return Ok(());
        };
        self.db.task_delete_screenshot_row(id)?;
        let now = now_iso();
        self.touch_task(&row.task_id, &now)?;
        self.media.delete_files(&row.file_name, row.thumb_name.as_deref());
        Ok(())
    }

    pub fn get_screenshot_row(&self, id: &str) -> AppResult<Option<ScreenshotRow>> {
        self.db.task_get_screenshot_row(id)
    }

    pub fn get_ball_top(&self) -> AppResult<Vec<BallTopTask>> {
        let rows = self.db.task_list_ball_top(3)?;
        Ok(rows
            .into_iter()
            .map(|row| BallTopTask {
                id: row.id,
                title: row.title,
                status: TaskStatus::from_str(&row.status).unwrap_or(TaskStatus::Todo),
                due_date: row.due_date,
                due_time: row.due_time,
            })
            .collect())
    }

    // ---------------- Projects ----------------

    pub fn list_projects(&self, include_archived: bool) -> AppResult<Vec<Project>> {
        self.db.project_list(include_archived)
    }

    pub fn get_project(&self, id: &str) -> AppResult<Option<Project>> {
        self.db.project_get(id)
    }

    pub fn create_project(&mut self, input: CreateProjectInput) -> AppResult<Project> {
        let name = clean_project_name(&input.name)?;
        let color = clean_color(input.color.as_deref())?;
        let now = now_iso();
        let max_sort: i64 = self.db.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) FROM projects WHERE archived_at IS NULL",
            [],
            |row| row.get(0),
        )?;
        let id = Uuid::new_v4().to_string();
        let row = ProjectRow {
            id: id.clone(),
            name,
            color,
            pinned: 0,
            sort_order: max_sort + 1,
            archived_at: None,
            created_at: now.clone(),
            updated_at: now,
        };
        self.db
            .project_insert(&row)
            .map_err(|e| {
                if e.0.contains("UNIQUE") || e.0.contains("项目名称已存在") {
                    AppError::new("项目名称已存在")
                } else {
                    e
                }
            })?;
        self.db
            .project_get(&id)?
            .ok_or_else(|| AppError::new("创建项目失败"))
    }

    pub fn update_project(&mut self, id: &str, patch: UpdateProjectInput) -> AppResult<Project> {
        let mut row = self
            .db
            .project_get_row(id)?
            .ok_or_else(|| AppError::new("项目不存在"))?;
        row.updated_at = now_iso();
        if let Some(name) = &patch.name {
            row.name = clean_project_name(name)?;
        }
        if let Some(color) = &patch.color {
            row.color = clean_color(Some(color))?;
        }
        if let Some(pinned) = patch.pinned {
            row.pinned = if pinned { 1 } else { 0 };
        }
        self.db.project_update_row(&row).map_err(|e| {
            if e.0.contains("UNIQUE") || e.0.contains("项目名称已存在") {
                AppError::new("项目名称已存在")
            } else {
                e
            }
        })?;
        self.db
            .project_get(id)?
            .ok_or_else(|| AppError::new("项目不存在"))
    }

    pub fn delete_project_direct(&mut self, id: &str) -> AppResult<()> {
        if !self.db.project_exists(id)? {
            return Ok(());
        }
        self.db.project_delete(id)
    }

    pub fn set_project_archived(&mut self, id: &str, archived: bool) -> AppResult<Project> {
        let mut row = self
            .db
            .project_get_row(id)?
            .ok_or_else(|| AppError::new("项目不存在"))?;
        let now = now_iso();
        row.archived_at = if archived { Some(now.clone()) } else { None };
        row.updated_at = now;
        self.db.project_update_row(&row)?;
        self.db
            .project_get(id)?
            .ok_or_else(|| AppError::new("项目不存在"))
    }

    pub fn move_project(&mut self, id: &str, direction: &str) -> AppResult<()> {
        let ordered = self.db.project_list(false)?;
        let Some(current) = ordered.iter().find(|p| p.id == id) else {
            return Err(AppError::new("项目不存在"));
        };
        if current.archived_at.is_some() {
            return Err(AppError::new("归档项目不能排序"));
        }
        let group: Vec<&Project> = ordered
            .iter()
            .filter(|p| p.pinned == current.pinned)
            .collect();
        let Some(index) = group.iter().position(|p| p.id == id) else {
            return Ok(());
        };
        let target = match direction {
            "up" if index > 0 => index - 1,
            "down" if index + 1 < group.len() => index + 1,
            _ => return Ok(()),
        };
        let first_id = group[index].id.clone();
        let second_id = group[target].id.clone();
        let mut reordered: Vec<Project> = ordered.clone();
        let first_index = reordered.iter().position(|p| p.id == first_id).unwrap();
        let second_index = reordered.iter().position(|p| p.id == second_id).unwrap();
        reordered.swap(first_index, second_index);
        let now = now_iso();
        self.transaction(|core| {
            for (position, project) in reordered.iter().enumerate() {
                if let Some(mut row) = core.db.project_get_row(&project.id)? {
                    row.sort_order = position as i64;
                    row.updated_at = now.clone();
                    core.db.project_update_row(&row)?;
                }
            }
            Ok(())
        })
    }

    // ---------------- Backup ----------------

    fn write_auto_backup_file(&self, destination: &Path) -> AppResult<()> {
        let temp_db = self
            .settings
            .data_dir()
            .join(format!("auto-backup-{}.db", Uuid::new_v4()));
        let result = (|| -> AppResult<()> {
            sqlite_snapshot(&self.db.conn, &temp_db)?;
            write_backup_zip(
                destination,
                &temp_db,
                &self.settings.images_dir(),
                &self.settings.stored_for_backup(),
            )
        })();
        let _ = std::fs::remove_file(&temp_db);
        let _ = std::fs::remove_file(format!("{}-wal", temp_db.to_string_lossy()));
        let _ = std::fs::remove_file(format!("{}-shm", temp_db.to_string_lossy()));
        result
    }

    pub fn prune_auto_backups(&self) -> Vec<String> {
        let backup = &self.settings.public().backup;
        prune_backup_files(
            &self.settings.data_dir().join("backups"),
            "TaskMind-auto-",
            backup.keep_count,
        )
    }

    pub fn run_auto_backup(&mut self, reason: &str) -> BackupResult {
        if self.auto_backup_running {
            return BackupResult {
                ok: false,
                path: None,
                message: "备份正在进行，请稍后再试".into(),
            };
        }
        if reason != "manual" && !self.settings.public().backup.auto_enabled {
            return BackupResult {
                ok: false,
                path: None,
                message: "自动备份未开启".into(),
            };
        }
        self.auto_backup_running = true;
        let result = (|| -> AppResult<(String, String)> {
            let backup_dir = self.settings.data_dir().join("backups");
            std::fs::create_dir_all(&backup_dir)?;
            let rand4 = &Uuid::new_v4().to_string()[..4];
            let destination = backup_dir.join(format!(
                "TaskMind-auto-{}-{rand4}.zip",
                timestamp_for_file()
            ));
            self.write_auto_backup_file(&destination)?;
            let _ = self.prune_auto_backups();
            let path_string = destination.to_string_lossy().to_string();
            let now = now_iso();
            self.settings.update_backup_status(
                Some(Some(now)),
                Some(Some(path_string.clone())),
                Some(None),
            )?;
            Ok((path_string, "自动备份已生成".to_string()))
        })();
        self.auto_backup_running = false;
        match result {
            Ok((path, message)) => BackupResult {
                ok: true,
                path: Some(path),
                message,
            },
            Err(error) => {
                let _ = self
                    .settings
                    .update_backup_status(None, None, Some(Some(error.0.clone())));
                BackupResult {
                    ok: false,
                    path: None,
                    message: format!("自动备份失败：{}", error.0),
                }
            }
        }
    }

    pub fn maybe_run_daily_backup(&mut self) {
        let backup = self.settings.public().backup;
        if !backup.auto_enabled {
            return;
        }
        if !is_auto_backup_due(backup.last_backup_at.as_deref(), Local::now()) {
            return;
        }
        let _ = self.run_auto_backup("daily");
    }

    pub fn export_backup_to(&mut self, destination: &Path) -> BackupResult {
        let temp_db = self
            .settings
            .data_dir()
            .join(format!("backup-{}.db", Uuid::new_v4()));
        let result = (|| -> AppResult<()> {
            sqlite_snapshot(&self.db.conn, &temp_db)?;
            write_backup_zip(
                destination,
                &temp_db,
                &self.settings.images_dir(),
                &self.settings.stored_for_backup(),
            )
        })();
        let _ = std::fs::remove_file(&temp_db);
        let _ = std::fs::remove_file(format!("{}-wal", temp_db.to_string_lossy()));
        let _ = std::fs::remove_file(format!("{}-shm", temp_db.to_string_lossy()));
        match result {
            Ok(()) => BackupResult {
                ok: true,
                path: Some(destination.to_string_lossy().to_string()),
                message: "备份已导出".into(),
            },
            Err(error) => BackupResult {
                ok: false,
                path: None,
                message: format!("导出失败：{}", error.0),
            },
        }
    }
}

#[allow(dead_code)]
pub fn task_matches_project(task: &Task, project_filter: Option<&str>) -> bool {
    match project_filter {
        None => true,
        Some(UNASSIGNED_PROJECT_FILTER) => task.project_id.is_none(),
        Some(id) => task.project_id.as_deref() == Some(id),
    }
}

#[allow(dead_code)]
pub fn format_task_due_label(task: &Task, now: DateTime<Local>) -> crate::date::DueLabel {
    crate::date::format_due_label(task.due_date.as_deref(), task.due_time.as_deref(), now)
}

#[allow(dead_code)]
pub fn task_belongs(task: &Task, view: TaskView) -> bool {
    let today = to_date_string(Local::now().date_naive());
    task_belongs_to_view(task, view, &today)
}

#[allow(dead_code)]
pub fn list_task_formatted(tasks: &[Task]) -> Vec<String> {
    tasks.iter().map(|t| t.title.clone()).collect()
}

#[allow(dead_code)]
pub fn empty_labels() -> String {
    format!("{}", format_timestamp(None))
}
