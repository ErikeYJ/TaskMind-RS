use crate::error::{AppError, AppResult};
use crate::models::{
    ChecklistItem, ChecklistRow, Project, ProjectRow, ScreenshotMeta, ScreenshotRow, Task,
    TaskActivity, TaskActivityEntry, TaskActivityType, TaskCounts, TaskRow, TaskStatus, TaskView,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashMap;

pub const SCHEMA_VERSION: i64 = 5;

const ACTIVE_ORDER: &str = "ORDER BY CASE WHEN due_date IS NULL THEN 1 ELSE 0 END, due_date ASC, \
CASE WHEN due_time IS NULL THEN 1 ELSE 0 END, due_time ASC, created_at ASC";

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS tasks (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  content TEXT NOT NULL DEFAULT '',
  client TEXT,
  notes TEXT NOT NULL DEFAULT '',
  due_date TEXT,
  due_time TEXT,
  status TEXT NOT NULL CHECK (status IN ('todo','in_progress','suspended','done')),
  status_before_suspend TEXT,
  status_before_done TEXT,
  started_at TEXT,
  suspended_at TEXT,
  completed_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tasks_status_due ON tasks(status, due_date, due_time);
CREATE INDEX IF NOT EXISTS idx_tasks_due ON tasks(due_date, due_time);

CREATE TABLE IF NOT EXISTS screenshots (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  file_name TEXT NOT NULL,
  thumb_name TEXT,
  mime_type TEXT NOT NULL,
  width INTEGER,
  height INTEGER,
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_screenshots_task ON screenshots(task_id);

CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notification_log (
  key TEXT PRIMARY KEY,
  fired_at TEXT NOT NULL
);
"#;

pub fn open_database(path: &str) -> AppResult<Connection> {
    if path != ":memory:" {
        if let Some(parent) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path).map_err(|e| AppError::new(format!("数据库打开失败：{e}")))?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| AppError::new(format!("数据库设置失败：{e}")))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    migrate(&conn)?;
    Ok(conn)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> AppResult<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for name in rows {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn migrate(conn: &Connection) -> AppResult<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
        conn.pragma_update(None, "user_version", 1)?;
    }

    if version < 2 {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS projects (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL COLLATE NOCASE,
              color TEXT NOT NULL DEFAULT '#0d9488',
              created_at TEXT NOT NULL,
              updated_at TEXT NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_name ON projects(name COLLATE NOCASE);
            "#,
        )?;
        if !column_exists(conn, "tasks", "project_id")? {
            conn.execute_batch(
                "ALTER TABLE tasks ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL;",
            )?;
        }
        conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project_id);")?;
        conn.pragma_update(None, "user_version", 2)?;
    }

    if version < 3 {
        if !column_exists(conn, "projects", "pinned")? {
            conn.execute_batch("ALTER TABLE projects ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")?;
        }
        if !column_exists(conn, "projects", "sort_order")? {
            conn.execute_batch(
                "ALTER TABLE projects ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        if !column_exists(conn, "projects", "archived_at")? {
            conn.execute_batch("ALTER TABLE projects ADD COLUMN archived_at TEXT;")?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_projects_order ON projects(archived_at, pinned, sort_order);",
        )?;
        conn.pragma_update(None, "user_version", 3)?;
    }

    if version < 4 {
        if !column_exists(conn, "tasks", "repeat_rule")? {
            conn.execute_batch("ALTER TABLE tasks ADD COLUMN repeat_rule TEXT;")?;
        }
        if !column_exists(conn, "tasks", "repeat_next_task_id")? {
            conn.execute_batch("ALTER TABLE tasks ADD COLUMN repeat_next_task_id TEXT;")?;
        }
        if !column_exists(conn, "tasks", "snooze_until")? {
            conn.execute_batch("ALTER TABLE tasks ADD COLUMN snooze_until TEXT;")?;
        }
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS task_activities (
              id TEXT PRIMARY KEY,
              task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
              type TEXT NOT NULL,
              from_value TEXT,
              to_value TEXT,
              created_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_task_activities_task
              ON task_activities(task_id, created_at);
            CREATE INDEX IF NOT EXISTS idx_task_activities_created
              ON task_activities(created_at);

            INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at)
              SELECT lower(hex(randomblob(16))), t.id, 'created', NULL, 'todo', t.created_at
              FROM tasks t
              WHERE NOT EXISTS (SELECT 1 FROM task_activities a WHERE a.task_id = t.id);

            INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at)
              SELECT lower(hex(randomblob(16))), t.id, 'started', 'todo', 'in_progress', t.started_at
              FROM tasks t
              WHERE t.started_at IS NOT NULL
                AND NOT EXISTS (
                  SELECT 1 FROM task_activities a WHERE a.task_id = t.id AND a.type = 'started'
                );

            INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at)
              SELECT lower(hex(randomblob(16))), t.id, 'suspended', NULL, 'suspended', t.suspended_at
              FROM tasks t
              WHERE t.suspended_at IS NOT NULL
                AND NOT EXISTS (
                  SELECT 1 FROM task_activities a WHERE a.task_id = t.id AND a.type = 'suspended'
                );

            INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at)
              SELECT lower(hex(randomblob(16))), t.id, 'completed', NULL, 'done', t.completed_at
              FROM tasks t
              WHERE t.completed_at IS NOT NULL
                AND NOT EXISTS (
                  SELECT 1 FROM task_activities a WHERE a.task_id = t.id AND a.type = 'completed'
                );
            "#,
        )?;
        conn.pragma_update(None, "user_version", 4)?;
    }

    if version < 5 {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS task_checklist_items (
              id TEXT PRIMARY KEY,
              task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
              title TEXT NOT NULL,
              done INTEGER NOT NULL DEFAULT 0,
              sort_order INTEGER NOT NULL DEFAULT 0,
              created_at TEXT NOT NULL,
              updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_task_checklist_task
              ON task_checklist_items(task_id, sort_order);
            "#,
        )?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }

    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct TaskUpdateFields {
    pub title: Option<String>,
    pub content: Option<String>,
    pub client: Option<Option<String>>,
    pub notes: Option<String>,
    pub project_id: Option<Option<String>>,
    pub due_date: Option<Option<String>>,
    pub due_time: Option<Option<String>>,
    pub repeat_rule: Option<Option<String>>,
    pub repeat_next_task_id: Option<Option<String>>,
    pub snooze_until: Option<Option<String>>,
    pub status: Option<String>,
    pub status_before_suspend: Option<Option<String>>,
    pub status_before_done: Option<Option<String>>,
    pub started_at: Option<Option<String>>,
    pub suspended_at: Option<Option<String>>,
    pub completed_at: Option<Option<String>>,
    pub updated_at: String,
}

pub struct Db {
    pub conn: Connection,
    pub path: String,
}

impl Db {
    pub fn open(path: &str) -> AppResult<Self> {
        let conn = open_database(path)?;
        Ok(Self {
            conn,
            path: path.to_string(),
        })
    }

    pub fn open_memory() -> AppResult<Self> {
        Self::open(":memory:")
    }

    // ---------------- Tasks ----------------

    fn row_to_task_row(row: &Row<'_>) -> rusqlite::Result<TaskRow> {
        Ok(TaskRow {
            id: row.get("id")?,
            title: row.get("title")?,
            content: row.get("content")?,
            client: row.get("client")?,
            notes: row.get("notes")?,
            project_id: row.get("project_id")?,
            due_date: row.get("due_date")?,
            due_time: row.get("due_time")?,
            repeat_rule: row.get("repeat_rule")?,
            repeat_next_task_id: row.get("repeat_next_task_id")?,
            snooze_until: row.get("snooze_until")?,
            status: row.get("status")?,
            status_before_suspend: row.get("status_before_suspend")?,
            status_before_done: row.get("status_before_done")?,
            started_at: row.get("started_at")?,
            suspended_at: row.get("suspended_at")?,
            completed_at: row.get("completed_at")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn task_list(
        &self,
        view: TaskView,
        today: &str,
        project_filter: Option<&str>,
    ) -> AppResult<Vec<Task>> {
        let mut sql = String::from("SELECT * FROM tasks WHERE ");
        let mut params_vec: Vec<rusqlite::types::Value> = Vec::new();
        match view {
            TaskView::Today => {
                sql.push_str("status = 'todo' AND due_date IS NOT NULL AND due_date <= ?");
                params_vec.push(rusqlite::types::Value::Text(today.to_string()));
            }
            TaskView::AllOpen => {
                sql.push_str("status IN ('todo','in_progress','suspended')");
            }
            TaskView::InProgress => sql.push_str("status = 'in_progress'"),
            TaskView::Suspended => sql.push_str("status = 'suspended'"),
            TaskView::Completed => sql.push_str("status = 'done'"),
        }
        if let Some(filter) = project_filter {
            if filter == crate::constants::UNASSIGNED_PROJECT_FILTER {
                sql.push_str(" AND project_id IS NULL");
            } else {
                sql.push_str(" AND project_id = ?");
                params_vec.push(rusqlite::types::Value::Text(filter.to_string()));
            }
        }
        if view == TaskView::Completed {
            sql.push_str(" ORDER BY completed_at DESC, updated_at DESC");
        } else {
            sql.push(' ');
            sql.push_str(ACTIVE_ORDER);
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params_vec.iter()), Self::row_to_task_row)?;
        let mut task_rows = Vec::new();
        for row in rows {
            task_rows.push(row?);
        }
        self.with_details(task_rows)
    }

    pub fn task_list_all(&self) -> AppResult<Vec<Task>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM tasks ORDER BY created_at ASC, rowid ASC")?;
        let rows = stmt.query_map([], Self::row_to_task_row)?;
        let mut task_rows = Vec::new();
        for row in rows {
            task_rows.push(row?);
        }
        self.with_details(task_rows)
    }

    pub fn task_list_completed_between(
        &self,
        start_iso: &str,
        end_iso: &str,
    ) -> AppResult<Vec<Task>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM tasks WHERE status = 'done' AND completed_at IS NOT NULL \
             AND completed_at >= ? AND completed_at < ? ORDER BY completed_at ASC",
        )?;
        let rows = stmt.query_map(params![start_iso, end_iso], Self::row_to_task_row)?;
        let mut task_rows = Vec::new();
        for row in rows {
            task_rows.push(row?);
        }
        self.with_details(task_rows)
    }

    pub fn task_search(&self, query: &str, limit: i64) -> AppResult<Vec<Task>> {
        let escaped = query
            .replace('!', "!!")
            .replace('%', "!%")
            .replace('_', "!_");
        let pattern = format!("%{escaped}%");
        let prefix = format!("{escaped}%");
        let safe_limit = limit.clamp(1, 100);
        let mut stmt = self.conn.prepare(
            "SELECT t.* FROM tasks t
             LEFT JOIN projects p ON p.id = t.project_id
             WHERE t.title LIKE @pattern ESCAPE '!'
                OR t.client LIKE @pattern ESCAPE '!'
                OR t.content LIKE @pattern ESCAPE '!'
                OR t.notes LIKE @pattern ESCAPE '!'
                OR p.name LIKE @pattern ESCAPE '!'
             ORDER BY
               CASE
                 WHEN t.title = @query COLLATE NOCASE THEN 0
                 WHEN t.title LIKE @prefix ESCAPE '!' THEN 1
                 WHEN t.title LIKE @pattern ESCAPE '!' THEN 2
                 WHEN p.name LIKE @pattern ESCAPE '!' THEN 3
                 WHEN t.client LIKE @pattern ESCAPE '!' THEN 4
                 ELSE 5
               END,
               CASE WHEN t.status = 'done' THEN 1 ELSE 0 END,
               t.updated_at DESC
             LIMIT @limit",
        )?;
        let rows = stmt.query_map(
            rusqlite::named_params! {
                "@pattern": pattern,
                "@prefix": prefix,
                "@query": query,
                "@limit": safe_limit,
            },
            Self::row_to_task_row,
        )?;
        let mut task_rows = Vec::new();
        for row in rows {
            task_rows.push(row?);
        }
        self.with_details(task_rows)
    }

    pub fn task_counts(&self, today: &str, project_filter: Option<&str>) -> AppResult<TaskCounts> {
        let mut sql = String::from(
            "SELECT
              COALESCE(SUM(CASE WHEN status = 'todo' AND due_date IS NOT NULL AND due_date <= ? THEN 1 ELSE 0 END), 0) AS today,
              COALESCE(SUM(CASE WHEN status IN ('todo','in_progress','suspended') THEN 1 ELSE 0 END), 0) AS all_open,
              COALESCE(SUM(CASE WHEN status = 'in_progress' THEN 1 ELSE 0 END), 0) AS in_progress,
              COALESCE(SUM(CASE WHEN status = 'done' THEN 1 ELSE 0 END), 0) AS completed,
              COALESCE(SUM(CASE WHEN status = 'suspended' THEN 1 ELSE 0 END), 0) AS suspended
            FROM tasks",
        );
        let mut params_vec: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Text(today.to_string())];
        if let Some(filter) = project_filter {
            if filter == crate::constants::UNASSIGNED_PROJECT_FILTER {
                sql.push_str(" WHERE project_id IS NULL");
            } else {
                sql.push_str(" WHERE project_id = ?");
                params_vec.push(rusqlite::types::Value::Text(filter.to_string()));
            }
        }
        let counts = self.conn.query_row(
            &sql,
            rusqlite::params_from_iter(params_vec.iter()),
            |row| {
                Ok(TaskCounts {
                    today: row.get("today")?,
                    all_open: row.get("all_open")?,
                    in_progress: row.get("in_progress")?,
                    completed: row.get("completed")?,
                    suspended: row.get("suspended")?,
                })
            },
        )?;
        Ok(counts)
    }

    pub fn task_get_row(&self, id: &str) -> AppResult<Option<TaskRow>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM tasks WHERE id = ?", params![id], Self::row_to_task_row)
            .optional()?)
    }

    pub fn task_get(&self, id: &str) -> AppResult<Option<Task>> {
        let Some(row) = self.task_get_row(id)? else {
            return Ok(None);
        };
        Ok(self.with_details(vec![row])?.into_iter().next())
    }

    pub fn tasks_get_many(&self, ids: &[String]) -> AppResult<Vec<Task>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut unique: Vec<String> = Vec::new();
        for id in ids {
            if !unique.contains(id) {
                unique.push(id.clone());
            }
        }
        let placeholders = vec!["?"; unique.len()].join(",");
        let sql = format!("SELECT * FROM tasks WHERE id IN ({placeholders})");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(unique.iter()), Self::row_to_task_row)?;
        let mut task_rows = Vec::new();
        for row in rows {
            task_rows.push(row?);
        }
        self.with_details(task_rows)
    }

    pub fn task_insert(&self, row: &TaskRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO tasks (
              id, title, content, client, notes, project_id, due_date, due_time,
              repeat_rule, repeat_next_task_id, snooze_until, status,
              status_before_suspend, status_before_done, started_at, suspended_at,
              completed_at, created_at, updated_at
            ) VALUES (
              ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19
            )",
            params![
                row.id,
                row.title,
                row.content,
                row.client,
                row.notes,
                row.project_id,
                row.due_date,
                row.due_time,
                row.repeat_rule,
                row.repeat_next_task_id,
                row.snooze_until,
                row.status,
                row.status_before_suspend,
                row.status_before_done,
                row.started_at,
                row.suspended_at,
                row.completed_at,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn task_update_row(&self, row: &TaskRow) -> AppResult<()> {
        self.conn.execute(
            "UPDATE tasks SET
              title = ?1, content = ?2, client = ?3, notes = ?4, project_id = ?5,
              due_date = ?6, due_time = ?7, repeat_rule = ?8, repeat_next_task_id = ?9,
              snooze_until = ?10, status = ?11, status_before_suspend = ?12,
              status_before_done = ?13, started_at = ?14, suspended_at = ?15,
              completed_at = ?16, updated_at = ?17
             WHERE id = ?18",
            params![
                row.title,
                row.content,
                row.client,
                row.notes,
                row.project_id,
                row.due_date,
                row.due_time,
                row.repeat_rule,
                row.repeat_next_task_id,
                row.snooze_until,
                row.status,
                row.status_before_suspend,
                row.status_before_done,
                row.started_at,
                row.suspended_at,
                row.completed_at,
                row.updated_at,
                row.id,
            ],
        )?;
        Ok(())
    }

    pub fn task_delete(&self, id: &str) -> AppResult<()> {
        self.conn.execute("DELETE FROM tasks WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn task_update_fields(&self, id: &str, fields: &TaskUpdateFields) -> AppResult<()> {
        let Some(mut row) = self.task_get_row(id)? else {
            return Ok(());
        };
        if let Some(v) = &fields.title {
            row.title = v.clone();
        }
        if let Some(v) = &fields.content {
            row.content = v.clone();
        }
        if let Some(v) = &fields.client {
            row.client = v.clone();
        }
        if let Some(v) = &fields.notes {
            row.notes = v.clone();
        }
        if let Some(v) = &fields.project_id {
            row.project_id = v.clone();
        }
        if let Some(v) = &fields.due_date {
            row.due_date = v.clone();
        }
        if let Some(v) = &fields.due_time {
            row.due_time = v.clone();
        }
        if let Some(v) = &fields.repeat_rule {
            row.repeat_rule = v.clone();
        }
        if let Some(v) = &fields.repeat_next_task_id {
            row.repeat_next_task_id = v.clone();
        }
        if let Some(v) = &fields.snooze_until {
            row.snooze_until = v.clone();
        }
        if let Some(v) = &fields.status {
            row.status = v.clone();
        }
        if let Some(v) = &fields.status_before_suspend {
            row.status_before_suspend = v.clone();
        }
        if let Some(v) = &fields.status_before_done {
            row.status_before_done = v.clone();
        }
        if let Some(v) = &fields.started_at {
            row.started_at = v.clone();
        }
        if let Some(v) = &fields.suspended_at {
            row.suspended_at = v.clone();
        }
        if let Some(v) = &fields.completed_at {
            row.completed_at = v.clone();
        }
        row.updated_at = fields.updated_at.clone();
        self.task_update_row(&row)
    }

    pub fn task_list_screenshots(&self, task_id: &str) -> AppResult<Vec<ScreenshotMeta>> {
        Ok(self
            .task_list_screenshot_rows(task_id)?
            .iter()
            .map(ScreenshotRow::to_meta)
            .collect())
    }

    pub fn task_list_screenshot_rows(&self, task_id: &str) -> AppResult<Vec<ScreenshotRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM screenshots WHERE task_id = ? ORDER BY created_at ASC")?;
        let rows = stmt.query_map(params![task_id], Self::row_to_screenshot_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    fn row_to_screenshot_row(row: &Row<'_>) -> rusqlite::Result<ScreenshotRow> {
        Ok(ScreenshotRow {
            id: row.get("id")?,
            task_id: row.get("task_id")?,
            file_name: row.get("file_name")?,
            thumb_name: row.get("thumb_name")?,
            mime_type: row.get("mime_type")?,
            width: row.get("width")?,
            height: row.get("height")?,
            created_at: row.get("created_at")?,
        })
    }

    pub fn task_insert_screenshot(&self, row: &ScreenshotRow) -> AppResult<ScreenshotMeta> {
        self.conn.execute(
            "INSERT INTO screenshots (id, task_id, file_name, thumb_name, mime_type, width, height, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                row.id,
                row.task_id,
                row.file_name,
                row.thumb_name,
                row.mime_type,
                row.width,
                row.height,
                row.created_at,
            ],
        )?;
        Ok(row.to_meta())
    }

    pub fn task_get_screenshot_row(&self, id: &str) -> AppResult<Option<ScreenshotRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM screenshots WHERE id = ?",
                params![id],
                Self::row_to_screenshot_row,
            )
            .optional()?)
    }

    pub fn task_delete_screenshot_row(&self, id: &str) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM screenshots WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn task_list_due_summary(&self, today: &str) -> AppResult<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT * FROM tasks WHERE status IN ('todo','in_progress') AND due_date IS NOT NULL AND due_date <= ? {ACTIVE_ORDER}"
        ))?;
        let rows = stmt.query_map(params![today], Self::row_to_task_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn task_list_due_time_candidates(
        &self,
        today: &str,
        time: &str,
    ) -> AppResult<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM tasks WHERE status IN ('todo','in_progress') AND due_date = ? \
             AND due_time IS NOT NULL AND due_time <= ? ORDER BY due_time ASC",
        )?;
        let rows = stmt.query_map(params![today, time], Self::row_to_task_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn task_list_ball_top(&self, limit: i64) -> AppResult<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT * FROM tasks WHERE status IN ('todo','in_progress') AND due_date IS NOT NULL {ACTIVE_ORDER} LIMIT ?"
        ))?;
        let rows = stmt.query_map(params![limit], Self::row_to_task_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn task_list_due_snoozes(&self, now_iso: &str) -> AppResult<Vec<TaskRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM tasks WHERE status IN ('todo','in_progress') AND snooze_until IS NOT NULL \
             AND snooze_until <= ? ORDER BY snooze_until ASC",
        )?;
        let rows = stmt.query_map(params![now_iso], Self::row_to_task_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn task_clear_snooze(&self, id: &str) -> AppResult<()> {
        self.conn
            .execute("UPDATE tasks SET snooze_until = NULL WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn notification_has(&self, key: &str) -> AppResult<bool> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM notification_log WHERE key = ?",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn notification_mark(&self, key: &str, fired_at: &str) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO notification_log (key, fired_at) VALUES (?, ?) ON CONFLICT(key) DO NOTHING",
            params![key, fired_at],
        )?;
        Ok(())
    }

    fn with_details(&self, rows: Vec<TaskRow>) -> AppResult<Vec<Task>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let task_ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let mut screenshots_by_task: HashMap<String, Vec<ScreenshotMeta>> = HashMap::new();
        let mut checklist_by_task: HashMap<String, Vec<ChecklistItem>> = HashMap::new();

        for chunk in task_ids.chunks(400) {
            let placeholders = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT * FROM screenshots WHERE task_id IN ({placeholders}) ORDER BY created_at ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let iter = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), Self::row_to_screenshot_row)?;
            for row in iter {
                let meta = row?.to_meta();
                screenshots_by_task
                    .entry(meta.task_id.clone())
                    .or_default()
                    .push(meta);
            }
            let sql = format!(
                "SELECT * FROM task_checklist_items WHERE task_id IN ({placeholders}) \
                 ORDER BY sort_order ASC, created_at ASC, rowid ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let iter = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), Self::row_to_checklist_row)?;
            for row in iter {
                let item = row?.to_item();
                checklist_by_task
                    .entry(item.task_id.clone())
                    .or_default()
                    .push(item);
            }
        }

        Ok(rows
            .into_iter()
            .map(|row| {
                let screenshots = screenshots_by_task.remove(&row.id).unwrap_or_default();
                let checklist = checklist_by_task.remove(&row.id).unwrap_or_default();
                row.to_task(screenshots, checklist)
            })
            .collect())
    }

    // ---------------- Projects ----------------

    fn row_to_project_row(row: &Row<'_>) -> rusqlite::Result<ProjectRow> {
        Ok(ProjectRow {
            id: row.get("id")?,
            name: row.get("name")?,
            color: row.get("color")?,
            pinned: row.get("pinned")?,
            sort_order: row.get("sort_order")?,
            archived_at: row.get("archived_at")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    fn row_to_project_with_counts(row: &Row<'_>) -> rusqlite::Result<Project> {
        Ok(Project {
            id: row.get("id")?,
            name: row.get("name")?,
            color: row.get("color")?,
            pinned: row.get::<_, i64>("pinned")? != 0,
            sort_order: row.get("sort_order")?,
            archived_at: row.get("archived_at")?,
            open_task_count: row.get("open_count")?,
            total_task_count: row.get("total_count")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn project_list(&self, include_archived: bool) -> AppResult<Vec<Project>> {
        let where_clause = if include_archived {
            ""
        } else {
            "WHERE p.archived_at IS NULL"
        };
        let sql = format!(
            "SELECT
              p.id, p.name, p.color, p.pinned, p.sort_order, p.archived_at,
              p.created_at, p.updated_at,
              COALESCE(SUM(CASE WHEN t.status != 'done' THEN 1 ELSE 0 END), 0) AS open_count,
              COUNT(t.id) AS total_count
            FROM projects p
            LEFT JOIN tasks t ON t.project_id = p.id
            {where_clause}
            GROUP BY p.id
            ORDER BY
              CASE WHEN p.archived_at IS NULL THEN 0 ELSE 1 END,
              p.pinned DESC,
              p.sort_order ASC,
              p.name COLLATE NOCASE ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::row_to_project_with_counts)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn project_get(&self, id: &str) -> AppResult<Option<Project>> {
        let sql = "SELECT
              p.id, p.name, p.color, p.pinned, p.sort_order, p.archived_at,
              p.created_at, p.updated_at,
              COALESCE(SUM(CASE WHEN t.status != 'done' THEN 1 ELSE 0 END), 0) AS open_count,
              COUNT(t.id) AS total_count
            FROM projects p
            LEFT JOIN tasks t ON t.project_id = p.id
            WHERE p.id = ?
            GROUP BY p.id";
        Ok(self
            .conn
            .query_row(sql, params![id], Self::row_to_project_with_counts)
            .optional()?)
    }

    pub fn project_get_row(&self, id: &str) -> AppResult<Option<ProjectRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM projects WHERE id = ?",
                params![id],
                Self::row_to_project_row,
            )
            .optional()?)
    }

    pub fn project_exists(&self, id: &str) -> AppResult<bool> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM projects WHERE id = ?", params![id], |row| row.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    pub fn project_insert(&self, row: &ProjectRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO projects (id, name, color, pinned, sort_order, archived_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                row.id,
                row.name,
                row.color,
                row.pinned,
                row.sort_order,
                row.archived_at,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn project_update_row(&self, row: &ProjectRow) -> AppResult<()> {
        self.conn.execute(
            "UPDATE projects SET name = ?1, color = ?2, pinned = ?3, sort_order = ?4, archived_at = ?5, updated_at = ?6
             WHERE id = ?7",
            params![
                row.name,
                row.color,
                row.pinned,
                row.sort_order,
                row.archived_at,
                row.updated_at,
                row.id,
            ],
        )?;
        Ok(())
    }

    pub fn project_delete(&self, id: &str) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?", params![id])?;
        Ok(())
    }

    pub fn task_ids_for_project(&self, project_id: &str) -> AppResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM tasks WHERE project_id = ?")?;
        let rows = stmt.query_map(params![project_id], |row| row.get::<_, String>(0))?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    // ---------------- Checklist ----------------

    fn row_to_checklist_row(row: &Row<'_>) -> rusqlite::Result<ChecklistRow> {
        Ok(ChecklistRow {
            id: row.get("id")?,
            task_id: row.get("task_id")?,
            title: row.get("title")?,
            done: row.get("done")?,
            sort_order: row.get("sort_order")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn checklist_list_rows_by_task(&self, task_id: &str) -> AppResult<Vec<ChecklistRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM task_checklist_items WHERE task_id = ? \
             ORDER BY sort_order ASC, created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![task_id], Self::row_to_checklist_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn checklist_get_row(&self, id: &str) -> AppResult<Option<ChecklistRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM task_checklist_items WHERE id = ?",
                params![id],
                Self::row_to_checklist_row,
            )
            .optional()?)
    }

    pub fn checklist_max_sort_order(&self, task_id: &str) -> AppResult<i64> {
        let value: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) FROM task_checklist_items WHERE task_id = ?",
            params![task_id],
            |row| row.get(0),
        )?;
        Ok(value)
    }

    pub fn checklist_insert(&self, row: &ChecklistRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO task_checklist_items (id, task_id, title, done, sort_order, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                row.id,
                row.task_id,
                row.title,
                row.done,
                row.sort_order,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn checklist_update_row(&self, row: &ChecklistRow) -> AppResult<()> {
        self.conn.execute(
            "UPDATE task_checklist_items SET title = ?1, done = ?2, sort_order = ?3, updated_at = ?4 WHERE id = ?5",
            params![row.title, row.done, row.sort_order, row.updated_at, row.id],
        )?;
        Ok(())
    }

    pub fn checklist_delete(&self, id: &str) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM task_checklist_items WHERE id = ?", params![id])?;
        Ok(())
    }

    // ---------------- Activities ----------------

    fn row_to_activity(row: &Row<'_>) -> rusqlite::Result<TaskActivity> {
        let kind_str: String = row.get("type")?;
        let from_value: Option<String> = row.get("from_value")?;
        let to_value: Option<String> = row.get("to_value")?;
        let kind = if kind_str == "status" {
            // 旧版/兼容数据里可能存在 type=status 的活动，按目标状态还原语义，
            // 未知状态映射为 Unknown（展示为“更新了任务”），避免误当成创建任务。
            match to_value.as_deref() {
                Some("in_progress") => TaskActivityType::Started,
                Some("suspended") => TaskActivityType::Suspended,
                Some("done") => TaskActivityType::Completed,
                Some("todo") => TaskActivityType::Restored,
                _ => TaskActivityType::Unknown,
            }
        } else {
            TaskActivityType::from_str(&kind_str).unwrap_or(TaskActivityType::Unknown)
        };
        Ok(TaskActivity {
            id: row.get("id")?,
            task_id: row.get("task_id")?,
            kind,
            from_value,
            to_value,
            created_at: row.get("created_at")?,
        })
    }

    pub fn activity_insert(&self, activity: &TaskActivity) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
            params![
                activity.id,
                activity.task_id,
                activity.kind.as_str(),
                activity.from_value,
                activity.to_value,
                activity.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn activity_list_by_task(&self, task_id: &str) -> AppResult<Vec<TaskActivity>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM task_activities WHERE task_id = ? ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![task_id], Self::row_to_activity)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn activity_list_between(
        &self,
        start_iso: &str,
        end_iso: &str,
    ) -> AppResult<Vec<TaskActivity>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM task_activities WHERE created_at >= ? AND created_at < ? \
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![start_iso, end_iso], Self::row_to_activity)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn activity_entries_between(
        &self,
        start_iso: &str,
        end_iso: &str,
    ) -> AppResult<Vec<TaskActivityEntry>> {
        let rows = self.activity_list_between(start_iso, end_iso)?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = rows.iter().map(|r| r.task_id.clone()).collect();
        let tasks = self.tasks_get_many(&ids)?;
        let task_by_id: HashMap<String, Task> =
            tasks.into_iter().map(|t| (t.id.clone(), t)).collect();
        Ok(rows
            .into_iter()
            .filter_map(|activity| {
                task_by_id.get(&activity.task_id).cloned().map(|task| TaskActivityEntry {
                    activity,
                    task,
                })
            })
            .collect())
    }

    pub fn project_name(&self, project_id: Option<&str>) -> AppResult<Option<String>> {
        let Some(id) = project_id else {
            return Ok(None);
        };
        Ok(self
            .conn
            .query_row(
                "SELECT name FROM projects WHERE id = ?",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    }
}

#[allow(dead_code)]
pub fn status_to_string(status: TaskStatus) -> String {
    status.as_str().to_string()
}
