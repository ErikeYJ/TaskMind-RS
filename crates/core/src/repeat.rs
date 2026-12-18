use crate::date::{add_months_clamped, parse_local_date, to_date_string};
use crate::models::RepeatRule;
use chrono::{DateTime, Duration, Local};

/// 计算重复任务的下一次截止日期：以原截止日期与完成当天较晚者为基准，避免逾期后生成到过去。
pub fn next_occurrence_date(
    due_date: Option<&str>,
    rule: RepeatRule,
    completed_at: DateTime<Local>,
) -> String {
    let completed_base = completed_at.date_naive();
    let base = match parse_local_date(due_date) {
        Some(due) if due > completed_base => due,
        _ => completed_base,
    };
    let next = match rule {
        RepeatRule::Daily => base + Duration::days(1),
        RepeatRule::Weekly => base + Duration::days(7),
        RepeatRule::Monthly => add_months_clamped(base, 1),
    };
    to_date_string(next)
}
