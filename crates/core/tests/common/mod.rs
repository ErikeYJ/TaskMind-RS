use taskmind_core::core::Core;
use taskmind_core::models::{
    ChecklistItem, CreateTaskInput, Project, Task, TaskActivity, TaskActivityEntry,
    TaskActivityType, TaskRow, TaskStatus,
};
use tempfile::TempDir;

pub const SAMPLE_PNG_DATA_URL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

pub fn png_data_url() -> String {
    SAMPLE_PNG_DATA_URL.to_string()
}

pub struct TestCtx {
    pub dir: TempDir,
    pub core: Core,
}

pub fn new_ctx() -> TestCtx {
    let dir = tempfile::tempdir().expect("tempdir");
    let core = Core::open_in_memory(dir.path()).expect("open core memory");
    TestCtx { dir, core }
}

pub fn create_input(title: &str) -> CreateTaskInput {
    CreateTaskInput {
        title: title.to_string(),
        ..Default::default()
    }
}

pub fn make_task() -> Task {
    Task {
        id: "task-0".into(),
        title: "任务".into(),
        content: String::new(),
        client: None,
        notes: String::new(),
        project_id: None,
        due_date: None,
        due_time: None,
        repeat_rule: None,
        repeat_next_task_id: None,
        snooze_until: None,
        status: TaskStatus::Todo,
        status_before_suspend: None,
        status_before_done: None,
        started_at: None,
        suspended_at: None,
        completed_at: None,
        created_at: "2026-11-04T02:00:00.000Z".into(),
        updated_at: "2026-11-04T02:00:00.000Z".into(),
        screenshots: Vec::new(),
        checklist: Vec::new(),
    }
}

pub fn make_project(id: &str, name: &str, color: &str) -> Project {
    Project {
        id: id.into(),
        name: name.into(),
        color: color.into(),
        pinned: false,
        sort_order: 0,
        archived_at: None,
        open_task_count: 0,
        total_task_count: 0,
        created_at: "2026-11-17T00:00:00.000Z".into(),
        updated_at: "2026-11-17T00:00:00.000Z".into(),
    }
}

pub fn make_checklist_item(task_id: &str, title: &str, done: bool) -> ChecklistItem {
    ChecklistItem {
        id: "c1".into(),
        task_id: task_id.into(),
        title: title.into(),
        done,
        sort_order: 0,
        created_at: "2026-12-01T00:00:00.000Z".into(),
        updated_at: "2026-12-01T00:00:00.000Z".into(),
    }
}

pub fn activity_entry(
    id: &str,
    task: &Task,
    kind: TaskActivityType,
    created_at: &str,
) -> TaskActivityEntry {
    TaskActivityEntry {
        activity: TaskActivity {
            id: id.into(),
            task_id: task.id.clone(),
            kind,
            from_value: None,
            to_value: None,
            created_at: created_at.into(),
        },
        task: task.clone(),
    }
}

#[allow(dead_code)]
pub fn task_row(task: &Task) -> TaskRow {
    TaskRow {
        id: task.id.clone(),
        title: task.title.clone(),
        content: task.content.clone(),
        client: task.client.clone(),
        notes: task.notes.clone(),
        project_id: task.project_id.clone(),
        due_date: task.due_date.clone(),
        due_time: task.due_time.clone(),
        repeat_rule: task.repeat_rule.map(|r| r.as_str().to_string()),
        repeat_next_task_id: task.repeat_next_task_id.clone(),
        snooze_until: task.snooze_until.clone(),
        status: task.status.as_str().into(),
        status_before_suspend: task.status_before_suspend.map(|s| s.as_str().into()),
        status_before_done: task.status_before_done.map(|s| s.as_str().into()),
        started_at: task.started_at.clone(),
        suspended_at: task.suspended_at.clone(),
        completed_at: task.completed_at.clone(),
        created_at: task.created_at.clone(),
        updated_at: task.updated_at.clone(),
    }
}
