use crate::date::get_today_string;
use crate::models::{BallTopTask, Task, TaskAction, TaskStatus, TaskView};
use chrono::{DateTime, Local};
use std::cmp::Ordering;

pub fn is_open_status(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Todo | TaskStatus::InProgress | TaskStatus::Suspended
    )
}

pub fn is_active_status(status: TaskStatus) -> bool {
    matches!(status, TaskStatus::Todo | TaskStatus::InProgress)
}

pub fn can_perform_action(status: TaskStatus, action: TaskAction) -> bool {
    match action {
        TaskAction::Start => status == TaskStatus::Todo,
        TaskAction::Suspend => matches!(status, TaskStatus::Todo | TaskStatus::InProgress),
        TaskAction::Resume => status == TaskStatus::Suspended,
        TaskAction::Complete => is_open_status(status),
        TaskAction::Restore => status == TaskStatus::Done,
    }
}

pub fn next_status_for_action(
    current: TaskStatus,
    action: TaskAction,
    status_before_suspend: Option<TaskStatus>,
    status_before_done: Option<TaskStatus>,
) -> Option<TaskStatus> {
    if !can_perform_action(current, action) {
        return None;
    }
    Some(match action {
        TaskAction::Start => TaskStatus::InProgress,
        TaskAction::Suspend => TaskStatus::Suspended,
        TaskAction::Resume => match status_before_suspend {
            Some(value) if value != TaskStatus::Done => value,
            _ => TaskStatus::Todo,
        },
        TaskAction::Complete => TaskStatus::Done,
        TaskAction::Restore => match status_before_done {
            Some(value) if value != TaskStatus::Done => value,
            _ => TaskStatus::Todo,
        },
    })
}

pub fn task_belongs_to_view(task: &Task, view: TaskView, today: &str) -> bool {
    match view {
        TaskView::Today => {
            task.status == TaskStatus::Todo
                && task
                    .due_date
                    .as_deref()
                    .is_some_and(|due| due <= today)
        }
        TaskView::AllOpen => is_open_status(task.status),
        TaskView::InProgress => task.status == TaskStatus::InProgress,
        TaskView::Completed => task.status == TaskStatus::Done,
        TaskView::Suspended => task.status == TaskStatus::Suspended,
    }
}

pub fn default_view_for_task(task: &Task, today: &str) -> TaskView {
    match task.status {
        TaskStatus::Done => TaskView::Completed,
        TaskStatus::Suspended => TaskView::Suspended,
        TaskStatus::InProgress => TaskView::InProgress,
        TaskStatus::Todo => {
            if task
                .due_date
                .as_deref()
                .is_some_and(|due| due <= today)
            {
                TaskView::Today
            } else {
                TaskView::AllOpen
            }
        }
    }
}

pub fn default_view_for_task_now(task: &Task, now: DateTime<Local>) -> TaskView {
    let today = get_today_string(now);
    default_view_for_task(task, &today)
}

fn compare_active_tasks(a: &Task, b: &Task) -> Ordering {
    let a_date = a.due_date.as_deref().unwrap_or("9999-12-31");
    let b_date = b.due_date.as_deref().unwrap_or("9999-12-31");
    if a_date != b_date {
        return a_date.cmp(b_date);
    }
    let a_time = a.due_time.as_deref().unwrap_or("23:59");
    let b_time = b.due_time.as_deref().unwrap_or("23:59");
    if a_time != b_time {
        return a_time.cmp(b_time);
    }
    a.created_at.cmp(&b.created_at)
}

pub fn sort_tasks_for_display(tasks: &[Task], view: TaskView) -> Vec<Task> {
    let mut copy = tasks.to_vec();
    if view == TaskView::Completed {
        copy.sort_by(|a, b| {
            let a_at = a.completed_at.as_deref().unwrap_or(&a.updated_at);
            let b_at = b.completed_at.as_deref().unwrap_or(&b.updated_at);
            b_at.cmp(a_at)
        });
        return copy;
    }
    copy.sort_by(compare_active_tasks);
    copy
}

pub fn select_top_tasks(tasks: &[Task], limit: usize) -> Vec<BallTopTask> {
    let mut filtered: Vec<&Task> = tasks
        .iter()
        .filter(|task| {
            is_active_status(task.status) && task.due_date.is_some() && task.status != TaskStatus::Suspended
        })
        .collect();
    filtered.sort_by(|a, b| compare_active_tasks(a, b));
    filtered
        .into_iter()
        .take(limit)
        .map(|task| BallTopTask {
            id: task.id.clone(),
            title: task.title.clone(),
            status: task.status,
            due_date: task.due_date.clone(),
            due_time: task.due_time.clone(),
        })
        .collect()
}
