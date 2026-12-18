use crate::date::{get_today_string, now_iso, parse_iso_to_local, to_time_string};
use crate::db::Db;
use crate::error::AppResult;
use crate::models::TaskRow;
use crate::settings::AppSettings;
use chrono::{DateTime, Local, Timelike};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderNotification {
    pub title: String,
    pub body: String,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ReminderTickResult {
    pub day_changed: Option<String>,
    pub notifications: Vec<ReminderNotification>,
}

pub struct ReminderEngine {
    last_day: String,
}

impl ReminderEngine {
    pub fn new(now: DateTime<Local>) -> Self {
        Self {
            last_day: get_today_string(now),
        }
    }

    fn minutes_of(time: &str) -> i64 {
        let mut parts = time.split(':');
        let hours: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let minutes: i64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        hours * 60 + minutes
    }

    fn collapse(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn truncate(text: &str, max: usize) -> String {
        let collapsed = Self::collapse(text);
        if collapsed.chars().count() > max {
            let mut out: String = collapsed.chars().take(max).collect();
            out.push('…');
            out
        } else {
            collapsed
        }
    }

    pub fn tick(
        &mut self,
        db: &Db,
        settings: &AppSettings,
        now: DateTime<Local>,
    ) -> AppResult<ReminderTickResult> {
        let mut result = ReminderTickResult::default();
        let today = get_today_string(now);
        let now_time = to_time_string(now);
        let now_iso_str = now_iso();

        if today != self.last_day {
            self.last_day = today.clone();
            result.day_changed = Some(today.clone());
        }

        if !settings.notifications.enabled {
            return Ok(result);
        }

        if settings.notifications.daily_summary
            && now_time.as_str() >= settings.notifications.morning_time.as_str()
        {
            let summary_key = format!("summary:{today}");
            if !db.notification_has(&summary_key)? {
                let rows = db.task_list_due_summary(&today)?;
                if !rows.is_empty() {
                    let overdue_count = rows
                        .iter()
                        .filter(|row| {
                            row.due_date
                                .as_deref()
                                .is_some_and(|date| date < today.as_str())
                        })
                        .count();
                    let title = if rows.len() == 1 {
                        "今天有 1 个任务要处理".to_string()
                    } else {
                        format!("今天有 {} 个任务要处理", rows.len())
                    };
                    let mut lines: Vec<String> = rows
                        .iter()
                        .take(3)
                        .map(|row| {
                            let overdue = row
                                .due_date
                                .as_deref()
                                .is_some_and(|date| date < today.as_str());
                            format!("• {}{}", row.title, if overdue { "（逾期）" } else { "" })
                        })
                        .collect();
                    if rows.len() > 3 {
                        lines.push(format!("…还有 {} 个", rows.len() - 3));
                    }
                    if overdue_count > 0 {
                        lines.push(format!("其中 {overdue_count} 个已逾期"));
                    }
                    result.notifications.push(ReminderNotification {
                        title,
                        body: lines.join("\n"),
                        task_id: None,
                    });
                }
                db.notification_mark(&summary_key, &now_iso_str)?;
            }
        }

        if settings.notifications.due_time_reminders {
            let candidates = db.task_list_due_time_candidates(&today, &now_time)?;
            let now_minutes = Self::minutes_of(&now_time);
            for row in candidates {
                let Some(due_time) = row.due_time.as_deref() else {
                    continue;
                };
                let key = format!("due:{}:{}:{}", row.id, today, due_time);
                if db.notification_has(&key)? {
                    continue;
                }
                let late_minutes = now_minutes - Self::minutes_of(due_time);
                let mut body_parts = vec![format!("截止时间 {due_time}")];
                if let Some(client) = row.client.as_deref() {
                    if !client.trim().is_empty() {
                        body_parts.push(format!("客户：{client}"));
                    }
                }
                if !row.notes.trim().is_empty() {
                    body_parts.push(Self::truncate(&row.notes, 100));
                } else if !row.content.trim().is_empty() {
                    body_parts.push(Self::truncate(&row.content, 100));
                }
                let title = if late_minutes > 30 {
                    format!("到点提醒（已过 {} 分钟）：{}", late_minutes, row.title)
                } else {
                    format!("到点提醒：{}", row.title)
                };
                result.notifications.push(ReminderNotification {
                    title,
                    body: body_parts.join("\n"),
                    task_id: Some(row.id.clone()),
                });
                db.notification_mark(&key, &now_iso_str)?;
            }
        }

        let due_snoozes = db.task_list_due_snoozes(&now_iso_str)?;
        for row in due_snoozes {
            let Some(snooze_until) = row.snooze_until.as_deref() else {
                continue;
            };
            let key = format!("snooze:{}:{}", row.id, snooze_until);
            if !db.notification_has(&key)? {
                let mut body_parts = vec!["你之前设置了稍后提醒".to_string()];
                if let Some(due_date) = row.due_date.as_deref() {
                    let time_part = row
                        .due_time
                        .as_deref()
                        .map(|t| format!(" {t}"))
                        .unwrap_or_default();
                    body_parts.push(format!("截止：{due_date}{time_part}"));
                }
                if let Some(client) = row.client.as_deref() {
                    if !client.trim().is_empty() {
                        body_parts.push(format!("客户：{client}"));
                    }
                }
                let extra = if !row.notes.trim().is_empty() {
                    Some(row.notes.as_str())
                } else if !row.content.trim().is_empty() {
                    Some(row.content.as_str())
                } else {
                    None
                };
                if let Some(extra) = extra {
                    body_parts.push(Self::truncate(extra, 100));
                }
                result.notifications.push(ReminderNotification {
                    title: format!("稍后提醒：{}", row.title),
                    body: body_parts.join("\n"),
                    task_id: Some(row.id.clone()),
                });
            }
            db.notification_mark(&key, &now_iso_str)?;
            db.task_clear_snooze(&row.id)?;
        }

        Ok(result)
    }
}

pub fn test_notification() -> ReminderNotification {
    ReminderNotification {
        title: "TaskMind 测试通知".into(),
        body: "如果你看到这条消息，到期提醒已经可以正常工作。".into(),
        task_id: None,
    }
}

#[allow(dead_code)]
pub fn due_time_info(row: &TaskRow, now: DateTime<Local>) -> Option<i64> {
    let due_time = row.due_time.as_deref()?;
    let now_minutes = (now.hour() as i64) * 60 + (now.minute() as i64);
    Some(now_minutes - ReminderEngine::minutes_of(due_time))
}

#[allow(dead_code)]
pub fn is_same_day(iso: Option<&str>, now: DateTime<Local>) -> bool {
    parse_iso_to_local(iso)
        .map(|dt| dt.date_naive() == now.date_naive())
        .unwrap_or(false)
}
