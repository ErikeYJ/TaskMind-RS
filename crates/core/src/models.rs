use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Todo,
    InProgress,
    Suspended,
    Done,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::InProgress => "in_progress",
            Self::Suspended => "suspended",
            Self::Done => "done",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "todo" => Some(Self::Todo),
            "in_progress" => Some(Self::InProgress),
            "suspended" => Some(Self::Suspended),
            "done" => Some(Self::Done),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "待办",
            Self::InProgress => "进行中",
            Self::Suspended => "挂起",
            Self::Done => "已完成",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskView {
    Today,
    AllOpen,
    InProgress,
    Completed,
    Suspended,
}

impl TaskView {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::AllOpen => "all_open",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Suspended => "suspended",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "今日待办",
            Self::AllOpen => "未完成",
            Self::InProgress => "进行中",
            Self::Completed => "已完成",
            Self::Suspended => "挂起",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Today => "今天到期和已经逾期、还没开始的任务",
            Self::AllOpen => "所有还没做完的任务，进行中和挂起也会出现在这里",
            Self::InProgress => "正在推进的任务，可以同时有多个",
            Self::Completed => "已经完成的任务，可以随时还原",
            Self::Suspended => "暂时不做的任务，不参与浮球和提醒",
        }
    }

    pub const ORDER: [TaskView; 5] = [
        TaskView::Today,
        TaskView::AllOpen,
        TaskView::InProgress,
        TaskView::Completed,
        TaskView::Suspended,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskAction {
    Start,
    Suspend,
    Resume,
    Complete,
    Restore,
}

impl TaskAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "开始",
            Self::Suspend => "挂起",
            Self::Resume => "恢复",
            Self::Complete => "完成",
            Self::Restore => "还原",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatRule {
    Daily,
    Weekly,
    Monthly,
}

impl RepeatRule {
    pub fn label(self) -> &'static str {
        match self {
            Self::Daily => "每天",
            Self::Weekly => "每周",
            Self::Monthly => "每月",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnoozeOption {
    #[serde(rename = "10m")]
    TenMinutes,
    #[serde(rename = "1h")]
    OneHour,
    #[serde(rename = "tomorrow")]
    Tomorrow,
}

impl SnoozeOption {
    pub fn label(self) -> &'static str {
        match self {
            Self::TenMinutes => "10 分钟",
            Self::OneHour => "1 小时",
            Self::Tomorrow => "明天 09:00",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskActivityType {
    Created,
    Started,
    Suspended,
    Resumed,
    Completed,
    Restored,
    ProjectChanged,
    DueChanged,
    Snoozed,
    Unknown,
}

impl TaskActivityType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Started => "started",
            Self::Suspended => "suspended",
            Self::Resumed => "resumed",
            Self::Completed => "completed",
            Self::Restored => "restored",
            Self::ProjectChanged => "project_changed",
            Self::DueChanged => "due_changed",
            Self::Snoozed => "snoozed",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        Some(match value {
            "created" => Self::Created,
            "started" => Self::Started,
            "suspended" => Self::Suspended,
            "resumed" => Self::Resumed,
            "completed" => Self::Completed,
            "restored" => Self::Restored,
            "project_changed" => Self::ProjectChanged,
            "due_changed" => Self::DueChanged,
            "snoozed" => Self::Snoozed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskActivity {
    pub id: String,
    pub task_id: String,
    #[serde(rename = "type")]
    pub kind: TaskActivityType,
    pub from_value: Option<String>,
    pub to_value: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct TaskActivityEntry {
    pub activity: TaskActivity,
    pub task: Task,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotMeta {
    pub id: String,
    pub task_id: String,
    pub file_name: String,
    pub thumb_name: Option<String>,
    pub mime_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub created_at: String,
    pub url: String,
    pub thumb_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotRow {
    pub id: String,
    pub task_id: String,
    pub file_name: String,
    pub thumb_name: Option<String>,
    pub mime_type: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub created_at: String,
}

impl ScreenshotRow {
    pub fn to_meta(&self) -> ScreenshotMeta {
        ScreenshotMeta {
            id: self.id.clone(),
            task_id: self.task_id.clone(),
            file_name: self.file_name.clone(),
            thumb_name: self.thumb_name.clone(),
            mime_type: self.mime_type.clone(),
            width: self.width.map(|v| v as u32),
            height: self.height.map(|v| v as u32),
            created_at: self.created_at.clone(),
            url: format!("taskmind-media://screenshot/{}", self.id),
            thumb_url: format!("taskmind-media://thumb/{}", self.id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistItem {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub done: bool,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistRow {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub done: i64,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl ChecklistRow {
    pub fn to_item(&self) -> ChecklistItem {
        ChecklistItem {
            id: self.id.clone(),
            task_id: self.task_id.clone(),
            title: self.title.clone(),
            done: self.done != 0,
            sort_order: self.sort_order,
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub id: String,
    pub title: String,
    pub content: String,
    pub client: Option<String>,
    pub notes: String,
    pub project_id: Option<String>,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub repeat_rule: Option<String>,
    pub repeat_next_task_id: Option<String>,
    pub snooze_until: Option<String>,
    pub status: String,
    pub status_before_suspend: Option<String>,
    pub status_before_done: Option<String>,
    pub started_at: Option<String>,
    pub suspended_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub content: String,
    pub client: Option<String>,
    pub notes: String,
    pub project_id: Option<String>,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub repeat_rule: Option<RepeatRule>,
    pub repeat_next_task_id: Option<String>,
    pub snooze_until: Option<String>,
    pub status: TaskStatus,
    pub status_before_suspend: Option<TaskStatus>,
    pub status_before_done: Option<TaskStatus>,
    pub started_at: Option<String>,
    pub suspended_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub screenshots: Vec<ScreenshotMeta>,
    pub checklist: Vec<ChecklistItem>,
}

impl TaskRow {
    pub fn to_task(
        &self,
        screenshots: Vec<ScreenshotMeta>,
        checklist: Vec<ChecklistItem>,
    ) -> Task {
        Task {
            id: self.id.clone(),
            title: self.title.clone(),
            content: self.content.clone(),
            client: self.client.clone(),
            notes: self.notes.clone(),
            project_id: self.project_id.clone(),
            due_date: self.due_date.clone(),
            due_time: self.due_time.clone(),
            repeat_rule: self
                .repeat_rule
                .as_deref()
                .and_then(parse_repeat_rule),
            repeat_next_task_id: self.repeat_next_task_id.clone(),
            snooze_until: self.snooze_until.clone(),
            status: TaskStatus::from_str(&self.status).unwrap_or(TaskStatus::Todo),
            status_before_suspend: self
                .status_before_suspend
                .as_deref()
                .and_then(TaskStatus::from_str),
            status_before_done: self
                .status_before_done
                .as_deref()
                .and_then(TaskStatus::from_str),
            started_at: self.started_at.clone(),
            suspended_at: self.suspended_at.clone(),
            completed_at: self.completed_at.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            screenshots,
            checklist,
        }
    }
}

pub fn parse_repeat_rule(value: &str) -> Option<RepeatRule> {
    match value {
        "daily" => Some(RepeatRule::Daily),
        "weekly" => Some(RepeatRule::Weekly),
        "monthly" => Some(RepeatRule::Monthly),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub color: String,
    pub pinned: bool,
    pub sort_order: i64,
    pub archived_at: Option<String>,
    pub open_task_count: i64,
    pub total_task_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub color: String,
    pub pinned: i64,
    pub sort_order: i64,
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSuggestion {
    pub project_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestProjectInput {
    pub client: Option<String>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectInput {
    pub name: Option<String>,
    pub color: Option<String>,
    pub pinned: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotInput {
    pub data_url: String,
    #[serde(default)]
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTaskInput {
    pub title: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub due_time: Option<String>,
    #[serde(default)]
    pub repeat_rule: Option<RepeatRule>,
    #[serde(default)]
    pub screenshots: Vec<ScreenshotInput>,
}

/// Patch semantics: outer `None` = 字段未提供；`Some(None)` = 显式清空/置 null。
#[derive(Debug, Clone, Default)]
pub struct UpdateTaskInput {
    pub title: Option<String>,
    pub content: Option<String>,
    pub client: Option<Option<String>>,
    pub notes: Option<String>,
    pub project_id: Option<Option<String>>,
    pub due_date: Option<Option<String>>,
    pub due_time: Option<Option<String>>,
    pub repeat_rule: Option<Option<RepeatRule>>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskCounts {
    pub today: i64,
    pub all_open: i64,
    pub in_progress: i64,
    pub completed: i64,
    pub suspended: i64,
}

impl TaskCounts {
    pub fn get(&self, view: TaskView) -> i64 {
        match view {
            TaskView::Today => self.today,
            TaskView::AllOpen => self.all_open,
            TaskView::InProgress => self.in_progress,
            TaskView::Completed => self.completed,
            TaskView::Suspended => self.suspended,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTaskExtraction {
    pub title: String,
    pub content: String,
    pub client: Option<String>,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub notes: String,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiErrorCode {
    #[serde(rename = "NO_KEY")]
    NoKey,
    #[serde(rename = "NO_TASK")]
    NoTask,
    #[serde(rename = "BAD_RESPONSE")]
    BadResponse,
    #[serde(rename = "NETWORK")]
    Network,
    #[serde(rename = "HTTP")]
    Http,
    #[serde(rename = "UNKNOWN")]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "ok")]
pub enum AiExtractionResult {
    #[serde(rename = "true")]
    Ok { tasks: Vec<AiTaskExtraction> },
    #[serde(rename = "false")]
    Err { error: AiExtractionError },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiExtractionError {
    pub code: AiErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionResult {
    pub ok: bool,
    pub message: String,
    pub latency_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BallTopTask {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    pub ok: bool,
    pub path: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteUndoResult {
    pub ok: bool,
    pub undo_token: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTaskResult {
    pub updated: i64,
    pub skipped: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchDeleteResult {
    pub deleted: i64,
    pub undo_tokens: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub ok: bool,
    pub message: String,
    pub restart_required: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub ok: bool,
    pub message: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: Option<bool>,
    pub release_name: Option<String>,
    pub release_url: Option<String>,
    pub notes: Option<String>,
    pub published_at: Option<String>,
    pub installer: Option<UpdateAsset>,
    pub portable: Option<UpdateAsset>,
}
