mod common;

use chrono::{Local, TimeZone};
use common::*;
use std::collections::HashMap;
use taskmind_core::ai_draft::{
    apply_ai_override, merge_ai_into_form, AiDraftForm, AiEditedFields, AiFormField,
};
use taskmind_core::ai_extraction::{
    dedupe_ai_tasks, normalize_ai_task_list, parse_ai_task_response, AiTaskParseResult,
};
use taskmind_core::csv_export::{
    build_project_csv, build_task_csv, filter_tasks_for_export, TaskCsvField, TaskExportScope,
};
use taskmind_core::date::{
    format_due_label, get_today_string, is_valid_date_string, is_valid_time_string,
    parse_natural_date, DueTone,
};
use taskmind_core::models::{AiTaskExtraction, TaskActivityType, TaskStatus, TaskView};
use taskmind_core::csv_export::ProjectCsvField;
use taskmind_core::status::{
    can_perform_action, default_view_for_task, next_status_for_action, select_top_tasks,
    sort_tasks_for_display, task_belongs_to_view,
};
use taskmind_core::version::{compare_versions, normalize_version};
use taskmind_core::weekly_report::{build_weekly_report, BuildWeeklyReportOptions};
use taskmind_core::repeat::next_occurrence_date;
use taskmind_core::snooze::snooze_until;
use taskmind_core::models::SnoozeOption;
use taskmind_core::date::{to_date_string, to_time_string};

fn now_2026_11_04() -> chrono::DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 4, 10, 0, 0).unwrap()
}

const TODAY: &str = "2026-11-04";

#[test]
fn puts_due_today_todo_tasks_in_today_and_all_open() {
    let task = make_task();
    let task = taskmind_core::models::Task {
        status: TaskStatus::Todo,
        due_date: Some(TODAY.into()),
        ..task
    };
    assert!(task_belongs_to_view(&task, TaskView::Today, TODAY));
    assert!(task_belongs_to_view(&task, TaskView::AllOpen, TODAY));
    assert!(!task_belongs_to_view(&task, TaskView::InProgress, TODAY));
}

#[test]
fn puts_in_progress_tasks_in_all_open_and_in_progress_not_today() {
    let task = make_task();
    let task = taskmind_core::models::Task {
        status: TaskStatus::InProgress,
        due_date: Some(TODAY.into()),
        ..task
    };
    assert!(!task_belongs_to_view(&task, TaskView::Today, TODAY));
    assert!(task_belongs_to_view(&task, TaskView::AllOpen, TODAY));
    assert!(task_belongs_to_view(&task, TaskView::InProgress, TODAY));
}

#[test]
fn puts_suspended_tasks_only_in_all_open_and_suspended() {
    let task = make_task();
    let task = taskmind_core::models::Task {
        status: TaskStatus::Suspended,
        due_date: Some(TODAY.into()),
        ..task
    };
    assert!(!task_belongs_to_view(&task, TaskView::Today, TODAY));
    assert!(task_belongs_to_view(&task, TaskView::AllOpen, TODAY));
    assert!(task_belongs_to_view(&task, TaskView::Suspended, TODAY));
}

#[test]
fn puts_done_tasks_only_in_completed() {
    let task = make_task();
    let task = taskmind_core::models::Task {
        status: TaskStatus::Done,
        due_date: Some(TODAY.into()),
        ..task
    };
    assert!(task_belongs_to_view(&task, TaskView::Completed, TODAY));
    assert!(!task_belongs_to_view(&task, TaskView::AllOpen, TODAY));
    assert!(!task_belongs_to_view(&task, TaskView::Today, TODAY));
}

#[test]
fn allows_start_only_from_todo() {
    assert!(can_perform_action(TaskStatus::Todo, taskmind_core::models::TaskAction::Start));
    assert!(!can_perform_action(
        TaskStatus::InProgress,
        taskmind_core::models::TaskAction::Start
    ));
    assert_eq!(
        next_status_for_action(TaskStatus::Todo, taskmind_core::models::TaskAction::Start, None, None),
        Some(TaskStatus::InProgress)
    );
}

#[test]
fn suspends_and_resumes_to_previous_status() {
    use taskmind_core::models::TaskAction::*;
    assert_eq!(
        next_status_for_action(TaskStatus::InProgress, Suspend, None, None),
        Some(TaskStatus::Suspended)
    );
    assert_eq!(
        next_status_for_action(
            TaskStatus::Suspended,
            Resume,
            Some(TaskStatus::InProgress),
            None
        ),
        Some(TaskStatus::InProgress)
    );
    assert_eq!(
        next_status_for_action(TaskStatus::Suspended, Resume, Some(TaskStatus::Todo), None),
        Some(TaskStatus::Todo)
    );
    assert_eq!(
        next_status_for_action(TaskStatus::Suspended, Resume, None, None),
        Some(TaskStatus::Todo)
    );
}

#[test]
fn completes_from_any_open_status_and_restores_previous_status() {
    use taskmind_core::models::TaskAction::*;
    assert_eq!(
        next_status_for_action(TaskStatus::Todo, Complete, None, None),
        Some(TaskStatus::Done)
    );
    assert_eq!(
        next_status_for_action(TaskStatus::Suspended, Complete, None, None),
        Some(TaskStatus::Done)
    );
    assert_eq!(
        next_status_for_action(
            TaskStatus::Done,
            Restore,
            None,
            Some(TaskStatus::Suspended)
        ),
        Some(TaskStatus::Suspended)
    );
    assert_eq!(
        next_status_for_action(
            TaskStatus::Done,
            Restore,
            None,
            Some(TaskStatus::InProgress)
        ),
        Some(TaskStatus::InProgress)
    );
    assert_eq!(
        next_status_for_action(TaskStatus::Done, Restore, None, None),
        Some(TaskStatus::Todo)
    );
    assert_eq!(
        next_status_for_action(TaskStatus::Done, Complete, None, None),
        None
    );
}

#[test]
fn routes_each_state_to_a_sensible_tab() {
    let mut task = make_task();
    task.status = TaskStatus::Todo;
    task.due_date = Some(TODAY.into());
    assert_eq!(default_view_for_task(&task, TODAY), TaskView::Today);
    task.due_date = Some("2026-11-09".into());
    assert_eq!(default_view_for_task(&task, TODAY), TaskView::AllOpen);
    task.status = TaskStatus::InProgress;
    assert_eq!(default_view_for_task(&task, TODAY), TaskView::InProgress);
    task.status = TaskStatus::Suspended;
    assert_eq!(default_view_for_task(&task, TODAY), TaskView::Suspended);
    task.status = TaskStatus::Done;
    assert_eq!(default_view_for_task(&task, TODAY), TaskView::Completed);
}

#[test]
fn sorts_active_tasks_by_due_date_and_time_with_undated_last() {
    let mut tasks = Vec::new();
    let mut t = make_task();
    t.title = "no date".into();
    t.due_date = None;
    t.created_at = "2026-11-01T00:00:00.000Z".into();
    tasks.push(t);
    let mut t = make_task();
    t.title = "later".into();
    t.due_date = Some("2026-11-09".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "tomorrow".into();
    t.due_date = Some("2026-11-05".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "today late".into();
    t.due_date = Some(TODAY.into());
    t.due_time = Some("18:00".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "today early".into();
    t.due_date = Some(TODAY.into());
    t.due_time = Some("09:00".into());
    tasks.push(t);

    let titles: Vec<String> = sort_tasks_for_display(&tasks, TaskView::AllOpen)
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(
        titles,
        vec!["today early", "today late", "tomorrow", "later", "no date"]
    );
}

#[test]
fn sorts_completed_by_completion_time_descending() {
    let mut first = make_task();
    first.status = TaskStatus::Done;
    first.completed_at = Some("2026-11-01T00:00:00.000Z".into());
    let mut second = make_task();
    second.status = TaskStatus::Done;
    second.completed_at = Some("2026-11-03T00:00:00.000Z".into());
    let sorted = sort_tasks_for_display(&[first, second], TaskView::Completed);
    assert_eq!(
        sorted[0].completed_at.as_deref(),
        Some("2026-11-03T00:00:00.000Z")
    );
}

#[test]
fn selects_top_3_active_due_tasks_and_excludes_suspended_done_and_undated() {
    let mut tasks = Vec::new();
    let mut t = make_task();
    t.title = "overdue".into();
    t.status = TaskStatus::Todo;
    t.due_date = Some("2026-11-03".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "today".into();
    t.status = TaskStatus::InProgress;
    t.due_date = Some(TODAY.into());
    t.due_time = Some("09:00".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "tomorrow".into();
    t.status = TaskStatus::Todo;
    t.due_date = Some("2026-11-05".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "suspended".into();
    t.status = TaskStatus::Suspended;
    t.due_date = Some("2026-11-01".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "done".into();
    t.status = TaskStatus::Done;
    t.due_date = Some("2026-11-01".into());
    tasks.push(t);
    let mut t = make_task();
    t.title = "undated".into();
    t.status = TaskStatus::Todo;
    t.due_date = None;
    tasks.push(t);

    let top: Vec<String> = select_top_tasks(&tasks, 3)
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(top, vec!["overdue", "today", "tomorrow"]);
}

// ---------------- date ----------------

#[test]
fn parses_ming_tian_xia_wu_3_dian() {
    let result = parse_natural_date("明天下午3点", now_2026_11_04());
    assert_eq!(result.due_date.as_deref(), Some("2026-11-05"));
    assert_eq!(result.due_time.as_deref(), Some("15:00"));
    assert!(result.matched);
}

#[test]
fn parses_hou_tian() {
    assert_eq!(
        parse_natural_date("后天", now_2026_11_04())
            .due_date
            .as_deref(),
        Some("2026-11-06")
    );
}

#[test]
fn parses_xia_zhou_san_relative_to_next_monday() {
    assert_eq!(
        parse_natural_date("下周三", now_2026_11_04())
            .due_date
            .as_deref(),
        Some("2026-11-11")
    );
}

#[test]
fn parses_weekday_as_next_occurrence_including_today() {
    assert_eq!(
        parse_natural_date("周五", now_2026_11_04())
            .due_date
            .as_deref(),
        Some("2026-11-06")
    );
    assert_eq!(
        parse_natural_date("周三", now_2026_11_04())
            .due_date
            .as_deref(),
        Some("2026-11-04")
    );
}

#[test]
fn parses_explicit_dates_and_times() {
    let first = parse_natural_date("11月8日 09:30", now_2026_11_04());
    assert_eq!(first.due_date.as_deref(), Some("2026-11-08"));
    assert_eq!(first.due_time.as_deref(), Some("09:30"));
    assert!(first.matched);
    let second = parse_natural_date("2026-12-01 晚上8点", now_2026_11_04());
    assert_eq!(second.due_date.as_deref(), Some("2026-12-01"));
    assert_eq!(second.due_time.as_deref(), Some("20:00"));
    assert!(second.matched);
}

#[test]
fn uses_today_when_only_a_time_is_present() {
    let result = parse_natural_date("下午3点", now_2026_11_04());
    assert_eq!(result.due_date.as_deref(), Some("2026-11-04"));
    assert_eq!(result.due_time.as_deref(), Some("15:00"));
    assert!(result.matched);
}

#[test]
fn does_not_mistake_addresses_for_dates_or_times() {
    let result = parse_natural_date("去金色家园3栋502安装", now_2026_11_04());
    assert_eq!(result.due_date, None);
    assert_eq!(result.due_time, None);
    assert!(!result.matched);
}

#[test]
fn labels_tomorrow() {
    let label = format_due_label(Some("2026-11-05"), Some("15:00"), now_2026_11_04());
    assert_eq!(label.text, "明天 15:00");
    assert_eq!(label.tone, DueTone::Soon);
}

#[test]
fn labels_overdue_days() {
    let label = format_due_label(Some("2026-11-03"), None, now_2026_11_04());
    assert_eq!(label.text, "逾期 1 天");
    assert_eq!(label.tone, DueTone::Overdue);
}

#[test]
fn labels_today_with_overdue_time() {
    let label = format_due_label(Some("2026-11-04"), Some("09:00"), now_2026_11_04());
    assert_eq!(label.text, "已超时 1 小时");
    assert_eq!(label.tone, DueTone::Overdue);
}

#[test]
fn labels_today_without_time() {
    let label = format_due_label(Some("2026-11-04"), None, now_2026_11_04());
    assert_eq!(label.text, "今天");
    assert_eq!(label.tone, DueTone::Today);
}

#[test]
fn labels_far_dates() {
    let label = format_due_label(Some("2026-12-20"), None, now_2026_11_04());
    assert_eq!(label.text, "12月20日");
    assert_eq!(label.tone, DueTone::Normal);
}

#[test]
fn validates_date_and_time_strings() {
    assert!(is_valid_date_string(Some("2026-11-04")));
    assert!(!is_valid_date_string(Some("2026-02-30")));
    assert!(is_valid_time_string(Some("09:30")));
    assert!(!is_valid_time_string(Some("24:00")));
}

#[test]
fn returns_local_today() {
    assert_eq!(get_today_string(now_2026_11_04()), "2026-11-04");
}

// ---------------- AI extraction ----------------

fn extraction_json() -> String {
    serde_json::json!({
        "tasks": [
            {
                "title": "安装门窗",
                "content": "明天下午3点去金色花园5栋101",
                "client": "李姐",
                "dueDate": "2026-11-05",
                "dueTime": "15:00",
                "notes": "带玻璃胶",
                "confidence": 0.9
            },
            {
                "title": "维修门锁",
                "content": "后天下午2点去阳光小区3栋202",
                "client": "王老板",
                "dueDate": "2026-11-06",
                "dueTime": "14:00",
                "notes": "",
                "confidence": 0.8
            }
        ]
    })
    .to_string()
}

#[test]
fn parses_multiple_tasks_from_the_tasks_wrapper() {
    let result = parse_ai_task_response(&extraction_json());
    let AiTaskParseResult::Ok(tasks) = result else {
        panic!("expected ok");
    };
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].title, "安装门窗");
    assert_eq!(tasks[1].title, "维修门锁");
    assert_eq!(tasks[1].client.as_deref(), Some("王老板"));
    assert_eq!(tasks[1].due_date.as_deref(), Some("2026-11-06"));
    assert_eq!(tasks[0].confidence, Some(0.9));
}

#[test]
fn supports_legacy_single_task_responses_arrays_and_fenced_json() {
    let legacy = parse_ai_task_response(
        &serde_json::json!({"title": "单人任务", "dueDate": "2026-11-05", "dueTime": "09:00"})
            .to_string(),
    );
    let AiTaskParseResult::Ok(tasks) = legacy else {
        panic!("legacy");
    };
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "单人任务");

    let fenced = parse_ai_task_response(
        &format!(
            "```json\n{}\n```",
            serde_json::json!({"tasks": [{"title": "围栏任务"}]})
        ),
    );
    let AiTaskParseResult::Ok(tasks) = fenced else {
        panic!("fenced");
    };
    assert_eq!(tasks[0].title, "围栏任务");

    let array = parse_ai_task_response(
        &serde_json::json!([{"title": "数组任务"}]).to_string(),
    );
    let AiTaskParseResult::Ok(tasks) = array else {
        panic!("array");
    };
    assert_eq!(tasks[0].title, "数组任务");
}

#[test]
fn deduplicates_repeated_tasks_but_keeps_distinct_tasks_with_similar_titles() {
    let base = AiTaskExtraction {
        title: "安装门窗".into(),
        content: "金色花园 5 栋 101".into(),
        client: Some("李姐".into()),
        due_date: Some("2026-11-05".into()),
        due_time: Some("15:00".into()),
        notes: String::new(),
        confidence: None,
    };
    let deduped = dedupe_ai_tasks(vec![
        base.clone(),
        AiTaskExtraction {
            title: " 安装门窗 ".into(),
            content: "金色花园  5 栋 101".into(),
            ..base.clone()
        },
        AiTaskExtraction {
            content: "阳光小区 3 栋 202".into(),
            ..base.clone()
        },
    ]);
    assert_eq!(deduped.len(), 2);
    assert_eq!(deduped[0].content, "金色花园 5 栋 101");
    assert_eq!(deduped[1].content, "阳光小区 3 栋 202");
}

#[test]
fn filters_invalid_entries_empty_task_lists_and_caps_the_result() {
    assert_eq!(parse_ai_task_response("not json"), AiTaskParseResult::InvalidJson);
    assert_eq!(
        parse_ai_task_response(&serde_json::json!({"tasks": []}).to_string()),
        AiTaskParseResult::Ok(Vec::new())
    );
    let normalized = normalize_ai_task_list(&serde_json::json!({
        "tasks": [
            {"title": "   "},
            {"title": "有效任务", "dueDate": "not-a-date", "dueTime": "15:00"}
        ]
    }));
    assert_eq!(normalized.len(), 1);
    assert_ne!(normalized[0].due_date.as_deref(), Some("not-a-date"));
    let many: Vec<serde_json::Value> = (1..=12)
        .map(|i| serde_json::json!({"title": format!("任务 {i}")}))
        .collect();
    let normalized = normalize_ai_task_list(&serde_json::json!({"tasks": many}));
    assert_eq!(normalized.len(), 8);
}

// ---------------- AI draft ----------------

fn draft_form() -> AiDraftForm {
    AiDraftForm {
        title: "原有标题".into(),
        project_id: "project-1".into(),
        client: String::new(),
        content: String::new(),
        notes: String::new(),
        due_date: String::new(),
        due_time: String::new(),
    }
}

fn sample_extraction() -> AiTaskExtraction {
    AiTaskExtraction {
        title: "AI 标题".into(),
        client: Some("李姐".into()),
        content: "AI 内容".into(),
        notes: "AI 备注".into(),
        due_date: Some("2026-11-05".into()),
        due_time: Some("15:00".into()),
        confidence: Some(0.9),
    }
}

#[test]
fn fills_empty_fields_and_preserves_other_fields_when_no_user_edits_exist() {
    let result = merge_ai_into_form(&draft_form(), &sample_extraction(), &AiEditedFields::default());
    assert!(result.1.is_empty());
    assert_eq!(result.0.title, "AI 标题");
    assert_eq!(result.0.client, "李姐");
    assert_eq!(result.0.content, "AI 内容");
    assert_eq!(result.0.notes, "AI 备注");
    assert_eq!(result.0.due_date, "2026-11-05");
    assert_eq!(result.0.due_time, "15:00");
    assert_eq!(result.0.project_id, "project-1");
}

#[test]
fn keeps_manually_edited_fields_and_reports_them_as_skipped() {
    let current = AiDraftForm {
        title: "手改标题".into(),
        notes: "手改备注".into(),
        ..draft_form()
    };
    let edited = AiEditedFields {
        title: true,
        notes: true,
        ..Default::default()
    };
    let result = merge_ai_into_form(&current, &sample_extraction(), &edited);
    assert_eq!(result.1, vec![AiFormField::Title, AiFormField::Notes]);
    assert_eq!(result.0.title, "手改标题");
    assert_eq!(result.0.notes, "手改备注");
    assert_eq!(result.0.client, "李姐");
    assert_eq!(result.0.content, "AI 内容");
    assert_eq!(result.0.due_date, "2026-11-05");
    assert_eq!(result.0.due_time, "15:00");
    assert_eq!(result.0.project_id, "project-1");
}

#[test]
fn does_not_clear_existing_values_when_the_ai_returns_empty_values() {
    let current = AiDraftForm {
        title: "标题".into(),
        due_date: "2026-11-06".into(),
        ..draft_form()
    };
    let empty = AiTaskExtraction {
        title: String::new(),
        client: None,
        content: String::new(),
        notes: String::new(),
        due_date: None,
        due_time: None,
        confidence: None,
    };
    let result = merge_ai_into_form(&current, &empty, &AiEditedFields::default());
    assert_eq!(result.0.title, "标题");
    assert_eq!(result.0.client, "");
    assert_eq!(result.0.content, "");
    assert_eq!(result.0.notes, "");
    assert_eq!(result.0.due_date, "2026-11-06");
}

#[test]
fn applies_the_full_ai_result_only_through_the_explicit_override() {
    let current = AiDraftForm {
        title: "手改标题".into(),
        notes: "手改备注".into(),
        ..draft_form()
    };
    let overridden = apply_ai_override(&current, &sample_extraction());
    assert_eq!(overridden.title, "AI 标题");
    assert_eq!(overridden.notes, "AI 备注");
    assert_eq!(overridden.project_id, "project-1");
}

// ---------------- CSV ----------------

#[test]
fn builds_excel_compatible_task_csv_with_bom_and_default_safe_fields() {
    let mut task = make_task();
    task.title = "安装门窗".into();
    task.client = Some("李姐".into());
    task.project_id = Some("p1".into());
    task.status = TaskStatus::Done;
    task.due_date = Some("2026-12-18".into());
    task.due_time = Some("15:00".into());
    task.repeat_rule = Some(taskmind_core::models::RepeatRule::Weekly);
    task.completed_at = Some("2026-12-18T07:00:00.000Z".into());
    task.created_at = "2026-11-04T02:00:00.000Z".into();
    task.content = "内部内容不要默认导出".into();
    task.notes = "内部备注不要默认导出".into();
    task.checklist = vec![make_checklist_item(&task.id, "备料", true)];
    let gold = make_project("p1", "金色花园安装", "#0d9488");

    let fields = TaskCsvField::default_fields();
    let csv = build_task_csv(&[task], &[gold], &fields);
    assert!(csv.starts_with(taskmind_core::csv_export::UTF8_BOM));
    assert!(csv.contains("\r\n"));
    let trimmed = csv.trim_start_matches(taskmind_core::csv_export::UTF8_BOM).trim_end();
    let lines: Vec<&str> = trimmed.split("\r\n").collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0].split(',').collect::<Vec<_>>(),
        vec![
            "任务名称", "项目", "客户 / 来源", "状态", "截止日期", "截止时间", "重复规则",
            "清单进度", "完成时间", "创建时间"
        ]
    );
    assert_eq!(
        lines[1].split(',').collect::<Vec<_>>(),
        vec![
            "安装门窗",
            "金色花园安装",
            "李姐",
            "已完成",
            "2026-12-18",
            "15:00",
            "每周",
            "1/1",
            "2026-12-18 15:00",
            "2026-11-04 10:00"
        ]
    );
    assert!(!csv.contains("内部内容不要默认导出"));
    assert!(!csv.contains("内部备注不要默认导出"));
}

#[test]
fn escapes_commas_quotes_and_newlines_and_supports_optional_content_fields() {
    let mut task = make_task();
    task.title = "安装,门窗 \"加急\"".into();
    task.content = "第一行\n第二行".into();
    task.notes = "带,逗号".into();
    let csv = build_task_csv(
        &[task],
        &[],
        &[
            TaskCsvField::Title,
            TaskCsvField::Content,
            TaskCsvField::Notes,
            TaskCsvField::Checklist,
        ],
    );
    let body = csv.trim_start_matches(taskmind_core::csv_export::UTF8_BOM);
    let mut lines = body.split("\r\n");
    assert_eq!(
        lines.next().unwrap(),
        "任务名称,任务内容（可选）,备注（可选）,清单明细（可选）"
    );
    assert!(csv.contains("\"安装,门窗 \"\"加急\"\"\""));
    assert!(csv.contains("\"第一行\n第二行\""));
    assert!(csv.contains("\"带,逗号\""));
}

#[test]
fn builds_project_csv_with_project_fields() {
    let gold = make_project("p1", "金色花园安装", "#0d9488");
    let mut store = make_project("p2", "门店维护", "#0d9488");
    store.archived_at = Some("2026-12-02T00:00:00.000Z".into());
    store.open_task_count = 2;
    store.total_task_count = 3;
    let mut gold = gold;
    gold.pinned = true;
    gold.open_task_count = 2;
    gold.total_task_count = 3;
    let csv = build_project_csv(&[gold, store], &ProjectCsvField::default_fields());
    let body = csv.trim_start_matches(taskmind_core::csv_export::UTF8_BOM);
    let lines: Vec<&str> = body.trim_end().split("\r\n").collect();
    assert!(lines[0].contains("项目名称,颜色,归档状态,是否置顶,未完成任务数,总任务数,创建时间"));
    assert!(lines[1].contains("金色花园安装,#0d9488,正常,是,2,3,"));
    assert!(lines[2].contains("门店维护,#0d9488,已归档,否,2,3,"));
}

#[test]
fn filters_tasks_by_all_current_view_and_current_project_scope() {
    let gold = make_project("p1", "金色花园安装", "#0d9488");
    let today = "2026-12-16";
    let mut t1 = make_task();
    t1.id = "t1".into();
    t1.title = "今日任务".into();
    t1.status = TaskStatus::Todo;
    t1.due_date = Some(today.into());
    t1.project_id = Some(gold.id.clone());
    let mut t2 = make_task();
    t2.id = "t2".into();
    t2.title = "已完成任务".into();
    t2.status = TaskStatus::Done;
    t2.project_id = Some(gold.id.clone());
    let mut t3 = make_task();
    t3.id = "t3".into();
    t3.title = "未关联任务".into();
    t3.status = TaskStatus::Todo;
    t3.due_date = Some(today.into());
    let mut t4 = make_task();
    t4.id = "t4".into();
    t4.title = "未来任务".into();
    t4.status = TaskStatus::Todo;
    t4.due_date = Some("2026-12-20".into());
    let tasks = vec![t1, t2, t3, t4];

    let ids = |v: Vec<taskmind_core::models::Task>| -> Vec<String> {
        v.into_iter().map(|t| t.id).collect()
    };
    assert_eq!(
        filter_tasks_for_export(&tasks, TaskExportScope::All, TaskView::Today, None, Some(today))
            .len(),
        4
    );
    assert_eq!(
        ids(filter_tasks_for_export(
            &tasks,
            TaskExportScope::CurrentView,
            TaskView::Today,
            None,
            Some(today)
        )),
        vec!["t1", "t3"]
    );
    assert_eq!(
        ids(filter_tasks_for_export(
            &tasks,
            TaskExportScope::CurrentView,
            TaskView::Today,
            Some("p1"),
            Some(today)
        )),
        vec!["t1"]
    );
    assert_eq!(
        ids(filter_tasks_for_export(
            &tasks,
            TaskExportScope::CurrentProject,
            TaskView::Completed,
            Some("p1"),
            Some(today)
        )),
        vec!["t1", "t2"]
    );
    assert_eq!(
        ids(filter_tasks_for_export(
            &tasks,
            TaskExportScope::CurrentProject,
            TaskView::Today,
            Some("__unassigned__"),
            Some(today)
        )),
        vec!["t3", "t4"]
    );
}

// ---------------- weekly report ----------------

fn report_task(input: &str) -> taskmind_core::models::Task {
    let mut task = make_task();
    if input == "t1" {
        task.id = "t1".into();
        task.title = "安装门窗".into();
        task.client = Some("李姐".into());
        task.project_id = Some("p1".into());
        task.completed_at = Some("2026-11-18T03:00:00.000Z".into());
        task.notes = "不要出现在周报".into();
        task.checklist = vec![make_checklist_item("t1", "子项也不要出现在周报", true)];
    } else if input == "t2" {
        task.id = "t2".into();
        task.title = "回访客户".into();
        task.client = Some("李姐".into());
        task.project_id = Some("p1".into());
        task.completed_at = Some("2026-11-19T03:00:00.000Z".into());
    } else if input == "t3" {
        task.id = "t3".into();
        task.title = "更换门锁".into();
        task.client = Some("王老板".into());
        task.project_id = Some("p2".into());
        task.completed_at = Some("2026-11-20T03:00:00.000Z".into());
    } else {
        task.id = "t4".into();
        task.title = "整理材料".into();
        task.completed_at = Some("2026-11-21T03:00:00.000Z".into());
    }
    task.status = TaskStatus::Done;
    task.status_before_done = Some(TaskStatus::Todo);
    task
}

fn week_bounds(start: (i32, u32, u32), end: (i32, u32, u32)) -> (chrono::NaiveDate, chrono::NaiveDate) {
    (
        chrono::NaiveDate::from_ymd_opt(start.0, start.1, start.2).unwrap(),
        chrono::NaiveDate::from_ymd_opt(end.0, end.1, end.2).unwrap(),
    )
}

#[test]
fn groups_completed_tasks_by_project_and_unassigned_with_safe_fields_only() {
    let gold = make_project("p1", "金色花园安装", "#0d9488");
    let store = make_project("p2", "门店维护", "#2563eb");
    let tasks = vec![
        report_task("t1"),
        report_task("t2"),
        report_task("t3"),
        report_task("t4"),
    ];
    let (start, end) = week_bounds((2026, 11, 16), (2026, 11, 23));
    let empty_activities = Vec::new();
    let overrides = HashMap::new();
    let report = build_weekly_report(
        &tasks,
        &[gold, store],
        &BuildWeeklyReportOptions {
            week_offset: Some(0),
            week_start: start,
            week_end: end,
            activities: &empty_activities,
            summary_overrides: &overrides,
        },
    );
    assert_eq!(report.total_tasks, 4);
    assert_eq!(report.project_count, 2);
    assert_eq!(report.unassigned_count, 1);
    let names: Vec<&str> = report.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, vec!["金色花园安装", "门店维护", "未关联项目"]);
    assert!(report.groups[0].summary.contains("本周在「金色花园安装」完成了 2 项工作"));
    assert!(report.groups[0].summary.contains("李姐"));
    assert!(!report.text.contains("不要出现在周报"));
    assert!(!report.text.contains("子项也不要出现在周报"));
    assert!(!report.markdown.contains("子项也不要出现在周报"));
    assert!(report.text.contains("【未关联项目】完成 1 项"));
    assert!(report.markdown.contains("### 金色花园安装 · 完成 2 项"));
    assert!(report.markdown.contains("> 本周在「金色花园安装」完成了 2 项工作"));
}

#[test]
fn uses_the_selected_week_wording_and_handles_empty_weeks() {
    let (start, end) = week_bounds((2026, 11, 9), (2026, 11, 16));
    let empty_activities = Vec::new();
    let overrides = HashMap::new();
    let report = build_weekly_report(
        &[],
        &[],
        &BuildWeeklyReportOptions {
            week_offset: Some(-1),
            week_start: start,
            week_end: end,
            activities: &empty_activities,
            summary_overrides: &overrides,
        },
    );
    assert_eq!(report.title, "上周工作小结");
    assert!(report.text.contains("上周没有已完成的任务"));
    assert_eq!(report.project_count, 0);
}

#[test]
fn separates_completed_work_from_advanced_but_unfinished_work() {
    let gold = make_project("p1", "金色花园安装", "#0d9488");
    let done = report_task("t1");
    let mut restored = report_task("t2");
    restored.status = TaskStatus::InProgress;
    restored.completed_at = None;
    restored.notes = "内部备注不能出现".into();
    let mut advanced = report_task("t3");
    advanced.title = "推进中事项".into();
    advanced.project_id = Some(gold.id.clone());
    advanced.status = TaskStatus::InProgress;
    advanced.completed_at = None;
    let mut advanced_unassigned = report_task("t4");
    advanced_unassigned.title = "未关联推进".into();
    advanced_unassigned.status = TaskStatus::Todo;
    advanced_unassigned.completed_at = None;
    advanced_unassigned.project_id = None;

    let activities = vec![
        activity_entry("a1", &done, TaskActivityType::Started, "2026-11-17T02:00:00.000Z"),
        activity_entry("a2", &done, TaskActivityType::Completed, "2026-11-18T03:00:00.000Z"),
        activity_entry("a3", &restored, TaskActivityType::Completed, "2026-11-19T03:00:00.000Z"),
        activity_entry("a4", &restored, TaskActivityType::Restored, "2026-11-20T03:00:00.000Z"),
        activity_entry("a5", &advanced, TaskActivityType::Started, "2026-11-19T05:00:00.000Z"),
        activity_entry("a6", &advanced_unassigned, TaskActivityType::Resumed, "2026-11-20T05:00:00.000Z"),
    ];
    let (start, end) = week_bounds((2026, 11, 16), (2026, 11, 23));
    let overrides = HashMap::new();
    let report = build_weekly_report(
        &[done],
        &[gold],
        &BuildWeeklyReportOptions {
            week_offset: Some(0),
            week_start: start,
            week_end: end,
            activities: &activities,
            summary_overrides: &overrides,
        },
    );
    assert_eq!(report.total_tasks, 2);
    let titles: Vec<&str> = report.groups[0]
        .tasks
        .iter()
        .map(|t| t.title.as_str())
        .collect();
    assert_eq!(titles, vec!["安装门窗", "回访客户"]);
    assert_eq!(
        report.groups[0].tasks[1].completed_at.as_deref(),
        Some("2026-11-19T03:00:00.000Z")
    );
    assert_eq!(report.advanced_total, 2);
    assert_eq!(report.advanced_project_count, 1);
    assert_eq!(report.advanced_unassigned_count, 1);
    let adv_names: Vec<&str> = report
        .advanced_groups
        .iter()
        .map(|g| g.name.as_str())
        .collect();
    assert_eq!(adv_names, vec!["金色花园安装", "未关联项目"]);
    assert!(report.advanced_groups[0]
        .summary
        .contains("推进了 1 项工作（尚未完成）"));
    assert!(!report.advanced_groups[0].summary.contains("完成了"));
    assert!(report.text.contains("本周完成 2 项工作"));
    assert!(report.text.contains("有 2 项工作有推进但尚未完成"));
    assert!(report.text.contains("【金色花园安装】推进 1 项（尚未完成）"));
    assert!(report.markdown.contains("## 本周完成"));
    assert!(report.markdown.contains("## 本周推进（尚未完成）"));
    assert!(report.markdown.contains("### 金色花园安装 · 推进 1 项（尚未完成）"));
    assert!(!report.markdown.contains("内部备注不能出现"));
}

#[test]
fn supports_custom_ranges_and_per_project_single_line_summary_overrides() {
    let first = make_project("p1", "项目甲", "#0d9488");
    let second = make_project("p2", "项目乙", "#2563eb");
    let mut first_task = report_task("t1");
    first_task.id = "t1".into();
    first_task.title = "甲任务".into();
    first_task.project_id = Some("p1".into());
    first_task.completed_at = Some("2026-12-05T03:00:00.000Z".into());
    let mut second_task = report_task("t2");
    second_task.id = "t2".into();
    second_task.title = "乙任务".into();
    second_task.project_id = Some("p2".into());
    second_task.completed_at = Some("2026-12-06T03:00:00.000Z".into());
    let mut overrides = HashMap::new();
    overrides.insert(
        "completed:2026-12-01_2026-12-11:p1".to_string(),
        "这是手动修改后的甲项目总结".to_string(),
    );
    let (start, end) = week_bounds((2026, 12, 1), (2026, 12, 11));
    let empty_activities = Vec::new();
    let report = build_weekly_report(
        &[first_task.clone(), second_task.clone()],
        &[first.clone(), second.clone()],
        &BuildWeeklyReportOptions {
            week_offset: None,
            week_start: start,
            week_end: end,
            activities: &empty_activities,
            summary_overrides: &overrides,
        },
    );
    assert_eq!(report.title, "工作小结");
    assert_eq!(report.week_word, "这段时间");
    assert_eq!(report.range_label, "2026.12.01 - 12.10");
    assert_eq!(report.groups[0].override_key, "completed:2026-12-01_2026-12-11:p1");
    assert_eq!(report.groups[0].summary, "这是手动修改后的甲项目总结");
    assert!(report.groups[1].summary.contains("在「项目乙」完成了 1 项工作"));
    assert!(report.text.contains("这段时间"));
    assert!(report.markdown.contains("> 这是手动修改后的甲项目总结"));

    // 更换时间范围后覆盖键变化，不应复用其他范围的手动小结。
    let (other_start, other_end) = week_bounds((2026, 12, 1), (2026, 12, 12));
    let other = build_weekly_report(
        &[first_task, second_task],
        &[first, second],
        &BuildWeeklyReportOptions {
            week_offset: None,
            week_start: other_start,
            week_end: other_end,
            activities: &empty_activities,
            summary_overrides: &overrides,
        },
    );
    assert_ne!(other.groups[0].override_key, report.groups[0].override_key);
    assert_ne!(other.groups[0].summary, "这是手动修改后的甲项目总结");
}

// ---------------- version / repeat / snooze ----------------

#[test]
fn normalizes_tags_and_compares_numeric_segments() {
    assert_eq!(normalize_version("v0.1.6").as_deref(), Some("0.1.6"));
    assert_eq!(compare_versions("v0.1.6", "0.1.6"), 0);
    assert_eq!(compare_versions("v0.1.10", "0.1.6"), 1);
    assert_eq!(compare_versions("0.2.0", "v0.1.99"), 1);
    assert_eq!(compare_versions("v1.0.0", "1.0.1"), -1);
}

#[test]
fn returns_null_for_non_numeric_tags() {
    assert_eq!(normalize_version("latest"), None);
    assert_eq!(normalize_version("v0.1.6-beta"), None);
}

#[test]
fn computes_next_occurrence_from_later_of_due_date_and_completion_date() {
    let completed = Local.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap();
    assert_eq!(
        next_occurrence_date(Some("2026-12-18"), taskmind_core::models::RepeatRule::Daily, completed),
        "2026-12-19"
    );
    assert_eq!(
        next_occurrence_date(Some("2026-12-01"), taskmind_core::models::RepeatRule::Weekly, completed),
        "2026-12-23"
    );
    assert_eq!(
        next_occurrence_date(Some("2026-12-20"), taskmind_core::models::RepeatRule::Weekly, completed),
        "2026-12-27"
    );
    let jan31 = Local.with_ymd_and_hms(2026, 1, 31, 9, 0, 0).unwrap();
    assert_eq!(
        next_occurrence_date(Some("2026-01-31"), taskmind_core::models::RepeatRule::Monthly, jan31),
        "2026-02-28"
    );
    assert_eq!(
        next_occurrence_date(None, taskmind_core::models::RepeatRule::Daily, completed),
        "2026-12-17"
    );
}

#[test]
fn calculates_10_minutes_1_hour_and_tomorrow_0900() {
    let now = Local.with_ymd_and_hms(2026, 12, 16, 15, 30, 0).unwrap();
    assert_eq!(to_time_string(snooze_until(SnoozeOption::TenMinutes, now)), "15:40");
    assert_eq!(to_time_string(snooze_until(SnoozeOption::OneHour, now)), "16:30");
    let tomorrow = snooze_until(SnoozeOption::Tomorrow, now);
    assert_eq!(to_date_string(tomorrow.date_naive()), "2026-12-17");
    assert_eq!(to_time_string(tomorrow), "09:00");
}


#[test]
fn current_project_export_without_project_filter_returns_no_tasks() {
    let tasks = vec![make_task()];
    let exported = filter_tasks_for_export(
        &tasks,
        TaskExportScope::CurrentProject,
        TaskView::AllOpen,
        None,
        Some(TODAY),
    );
    assert!(
        exported.is_empty(),
        "没有项目筛选时不能按当前项目导出全部任务"
    );
}
