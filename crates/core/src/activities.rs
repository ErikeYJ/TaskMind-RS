use crate::date::format_short_date_time;
use crate::models::{TaskActivity, TaskActivityType, TaskStatus};

pub fn is_progress_activity(kind: TaskActivityType) -> bool {
    matches!(
        kind,
        TaskActivityType::Started | TaskActivityType::Suspended | TaskActivityType::Resumed
    )
}

fn status_text(value: Option<&str>) -> Option<String> {
    let value = value?;
    Some(match TaskStatus::from_str(value) {
        Some(status) => status.label().to_string(),
        None => value.to_string(),
    })
}

pub fn describe_activity(activity: &TaskActivity) -> String {
    let from = activity.from_value.as_deref();
    let to = activity.to_value.as_deref();
    match activity.kind {
        TaskActivityType::Created => "创建了任务".into(),
        TaskActivityType::Started => match (from, to) {
            (Some(f), Some(t)) => format!(
                "开始任务（{} → {}）",
                status_text(Some(f)).unwrap_or_default(),
                status_text(Some(t)).unwrap_or_default()
            ),
            _ => "开始了任务".into(),
        },
        TaskActivityType::Suspended => match (from, to) {
            (Some(f), Some(t)) => format!(
                "挂起任务（{} → {}）",
                status_text(Some(f)).unwrap_or_default(),
                status_text(Some(t)).unwrap_or_default()
            ),
            _ => "挂起了任务".into(),
        },
        TaskActivityType::Resumed => match (from, to) {
            (Some(f), Some(t)) => format!(
                "恢复任务（{} → {}）",
                status_text(Some(f)).unwrap_or_default(),
                status_text(Some(t)).unwrap_or_default()
            ),
            _ => "恢复了任务".into(),
        },
        TaskActivityType::Completed => match from {
            Some(f) => format!(
                "完成了任务（{} → 已完成）",
                status_text(Some(f)).unwrap_or_default()
            ),
            None => "完成了任务".into(),
        },
        TaskActivityType::Restored => match to {
            Some(t) => format!(
                "还原任务（已完成 → {}）",
                status_text(Some(t)).unwrap_or_default()
            ),
            None => "还原了任务".into(),
        },
        TaskActivityType::ProjectChanged => match (from, to) {
            (Some(f), Some(t)) => format!("项目从「{f}」改为「{t}」"),
            (None, Some(t)) => format!("关联到项目「{t}」"),
            (Some(f), None) => format!("从项目「{f}」移出"),
            (None, None) => "调整了项目".into(),
        },
        TaskActivityType::DueChanged => match (from, to) {
            (Some(f), Some(t)) => format!("截止时间从 {f} 改为 {t}"),
            (None, Some(t)) => format!("设置截止时间为 {t}"),
            (Some(f), None) => format!("清除了截止时间 {f}"),
            (None, None) => "调整了截止时间".into(),
        },
        TaskActivityType::Snoozed => match to {
            Some(t) => format!("稍后提醒：{}", format_short_date_time(Some(t))),
            None => "设置了稍后提醒".into(),
        },
        TaskActivityType::Unknown => "更新了任务".into(),
    }
}
