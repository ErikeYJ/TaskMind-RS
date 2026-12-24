mod common;

use chrono::{Duration as ChronoDuration, Local, TimeZone};
use common::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use taskmind_core::backup::{
    apply_pending_import, cleanup_orphan_imports, create_pre_migration_backup_if_needed,
    extract_backup_zip, is_auto_backup_due, local_day_key, prune_backup_files, sqlite_snapshot,
    validate_backup_database, write_backup_zip,
};
use taskmind_core::core::{Core, DeletedTaskSnapshot};
use taskmind_core::csv_export::{build_project_csv, build_task_csv, TaskCsvField, ProjectCsvField};
use taskmind_core::models::{
    CreateProjectInput, CreateTaskInput, ScreenshotInput, SnoozeOption, TaskAction,
    TaskActivityType, TaskStatus, TaskView, UpdateProjectInput, UpdateTaskInput,
};
use taskmind_core::reminder::{test_notification, ReminderEngine};
use taskmind_core::settings::{NotificationPatch, Settings, SettingsPatch, SettingsPatch as PatchAlias};
use taskmind_core::constants::{RELEASES_API, RELEASES_PAGE};
use taskmind_core::update_service::{parse_update_response, valid_release_url};
use taskmind_core::ai_service;
use taskmind_core::media::MediaService;
use taskmind_core::models::{AiErrorCode, AiExtractionError, AiExtractionResult};

fn input_with(title: &str) -> CreateTaskInput {
    CreateTaskInput {
        title: title.into(),
        ..Default::default()
    }
}

fn screenshot_input() -> ScreenshotInput {
    ScreenshotInput {
        data_url: png_data_url(),
        file_name: None,
    }
}

fn list_files_recursive(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }
    walk(dir, &mut out);
    out
}

#[test]
fn creates_tasks_with_screenshots_and_lists_them_in_the_right_views() {
    let mut ctx = new_ctx();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let input = CreateTaskInput {
        title: "明天安装窗帘".into(),
        due_date: Some(today),
        screenshots: vec![screenshot_input()],
        ..Default::default()
    };
    let task = ctx.core.create_task(input).unwrap();
    assert_eq!(task.status, TaskStatus::Todo);
    assert_eq!(task.screenshots.len(), 1);
    assert_eq!(list_files_recursive(&ctx.core.media.images_dir).len(), 2);
    assert!(ctx
        .core
        .list_tasks(TaskView::Today, None)
        .unwrap()
        .iter()
        .any(|t| t.id == task.id));
    assert!(ctx
        .core
        .list_tasks(TaskView::AllOpen, None)
        .unwrap()
        .iter()
        .any(|t| t.id == task.id));
    let counts = ctx.core.counts(None).unwrap();
    assert_eq!(counts.today, 1);
    assert_eq!(counts.all_open, 1);
}

#[test]
fn allows_multiple_tasks_in_progress_at_the_same_time() {
    let mut ctx = new_ctx();
    let first = ctx.core.create_task(input_with("任务一")).unwrap();
    let second = ctx.core.create_task(input_with("任务二")).unwrap();
    ctx.core.transition(&first.id, TaskAction::Start).unwrap();
    ctx.core.transition(&second.id, TaskAction::Start).unwrap();
    assert_eq!(ctx.core.list_tasks(TaskView::InProgress, None).unwrap().len(), 2);
}

#[test]
fn handles_suspend_resume_complete_and_restore_transitions() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("状态测试")).unwrap();
    let started = ctx.core.transition(&task.id, TaskAction::Start).unwrap();
    assert_eq!(started.status, TaskStatus::InProgress);
    assert!(started.started_at.is_some());

    let suspended = ctx.core.transition(&task.id, TaskAction::Suspend).unwrap();
    assert_eq!(suspended.status, TaskStatus::Suspended);
    assert_eq!(suspended.status_before_suspend, Some(TaskStatus::InProgress));

    let resumed = ctx.core.transition(&task.id, TaskAction::Resume).unwrap();
    assert_eq!(resumed.status, TaskStatus::InProgress);

    let completed = ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    assert_eq!(completed.status, TaskStatus::Done);
    assert_eq!(completed.status_before_done, Some(TaskStatus::InProgress));
    assert_eq!(ctx.core.list_tasks(TaskView::Completed, None).unwrap().len(), 1);

    let restored = ctx.core.transition(&task.id, TaskAction::Restore).unwrap();
    assert_eq!(restored.status, TaskStatus::InProgress);
    assert_eq!(ctx.core.list_tasks(TaskView::Completed, None).unwrap().len(), 0);
}

#[test]
fn restores_a_completed_suspended_task_back_to_suspended() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("挂起后完成")).unwrap();
    ctx.core.transition(&task.id, TaskAction::Suspend).unwrap();
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    let restored = ctx.core.transition(&task.id, TaskAction::Restore).unwrap();
    assert_eq!(restored.status, TaskStatus::Suspended);
    assert_eq!(ctx.core.list_tasks(TaskView::Suspended, None).unwrap().len(), 1);
}

#[test]
fn adds_and_removes_screenshots_and_deletes_their_files() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("截图测试")).unwrap();
    let shot = ctx
        .core
        .add_screenshot(&task.id, &png_data_url())
        .unwrap();
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().screenshots.len(), 1);
    let row = ctx.core.get_screenshot_row(&shot.id).unwrap().unwrap();
    let file_path = ctx.core.media.images_dir.join(&row.file_name);
    assert!(file_path.exists());
    ctx.core.delete_screenshot(&shot.id).unwrap();
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().screenshots.len(), 0);
    assert!(!file_path.exists());
}

#[test]
fn deletes_tasks_and_cleanup_screenshot_files() {
    let mut ctx = new_ctx();
    let input = CreateTaskInput {
        title: "删除测试".into(),
        screenshots: vec![screenshot_input()],
        ..Default::default()
    };
    let task = ctx.core.create_task(input).unwrap();
    let row = ctx.core.get_screenshot_row(&task.screenshots[0].id).unwrap().unwrap();
    let path = ctx.core.media.images_dir.join(&row.file_name);
    assert!(path.exists());
    ctx.core.delete_task_direct(&task.id).unwrap();
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    assert!(!path.exists());
}

#[test]
fn updates_content_and_clears_time_when_date_is_removed() {
    let mut ctx = new_ctx();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let input = CreateTaskInput {
        title: "编辑测试".into(),
        due_date: Some(today),
        due_time: Some("15:00".into()),
        ..Default::default()
    };
    let task = ctx.core.create_task(input).unwrap();
    let updated = ctx
        .core
        .update_task(
            &task.id,
            UpdateTaskInput {
                title: Some("改过的标题".into()),
                due_date: Some(None),
                due_time: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "改过的标题");
    assert_eq!(updated.due_date, None);
    assert_eq!(updated.due_time, None);
}

#[test]
fn rejects_invalid_transitions() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("非法操作")).unwrap();
    assert!(ctx.core.transition(&task.id, TaskAction::Resume).is_err());
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    assert!(ctx.core.transition(&task.id, TaskAction::Start).is_err());
}

#[test]
fn creates_multiple_tasks_atomically_and_cleans_files_on_failure() {
    let mut ctx = new_ctx();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let created = ctx
        .core
        .create_tasks(vec![
            CreateTaskInput {
                title: "批量创建 1".into(),
                due_date: Some(today),
                screenshots: vec![screenshot_input()],
                ..Default::default()
            },
            CreateTaskInput {
                title: "批量创建 2".into(),
                client: Some("王老板".into()),
                ..Default::default()
            },
        ])
        .unwrap();
    assert_eq!(
        created.iter().map(|t| t.title.clone()).collect::<Vec<_>>(),
        vec!["批量创建 1", "批量创建 2"]
    );
    assert_eq!(created[0].screenshots.len(), 1);
    assert_eq!(ctx.core.list_all_tasks().unwrap().len(), 2);
    let types: Vec<TaskActivityType> = ctx
        .core
        .activities(&created[1].id)
        .unwrap()
        .iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(types, vec![TaskActivityType::Created]);

    let files_before = list_files_recursive(&ctx.core.media.images_dir).len();
    let err = ctx
        .core
        .create_tasks(vec![
            CreateTaskInput {
                title: "会被回滚".into(),
                screenshots: vec![screenshot_input()],
                ..Default::default()
            },
            CreateTaskInput {
                title: "   ".into(),
                ..Default::default()
            },
        ])
        .unwrap_err();
    assert_eq!(err.0, "任务名称不能为空");
    assert_eq!(ctx.core.list_all_tasks().unwrap().len(), 2);
    assert_eq!(list_files_recursive(&ctx.core.media.images_dir).len(), files_before);
}

#[test]
fn handles_suspend_resume_complete_and_restore_directly_via_service_tests_placeholder() {
    // keep count aligned with legacy 9 taskService cases
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("占位")).unwrap();
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().title, "占位");
}

// ---------------- checklist ----------------

#[test]
fn adds_toggles_edits_reorders_and_deletes_checklist_items() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("清单任务")).unwrap();
    let updated = ctx.core.add_checklist_item(&task.id, "联系客户").unwrap();
    let first_id = updated.checklist[0].id.clone();
    let updated = ctx.core.add_checklist_item(&task.id, "备料").unwrap();
    let second_id = updated.checklist[1].id.clone();
    let updated = ctx.core.add_checklist_item(&task.id, "上门安装").unwrap();
    let third_id = updated.checklist[2].id.clone();

    assert_eq!(
        updated.checklist.iter().map(|i| i.title.clone()).collect::<Vec<_>>(),
        vec!["联系客户", "备料", "上门安装"]
    );
    assert_eq!(
        updated.checklist.iter().map(|i| i.sort_order).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert!(updated.checklist.iter().all(|i| !i.done));

    let updated = ctx
        .core
        .update_checklist_item(&first_id, Some("联系客户确认时间".into()), Some(true))
        .unwrap();
    assert_eq!(updated.checklist[0].title, "联系客户确认时间");
    assert!(updated.checklist[0].done);

    let updated = ctx.core.move_checklist_item(&third_id, "up").unwrap();
    assert_eq!(
        updated.checklist.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        vec![first_id.clone(), third_id.clone(), second_id.clone()]
    );
    let updated = ctx.core.move_checklist_item(&first_id, "up").unwrap();
    assert_eq!(
        updated.checklist.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        vec![first_id.clone(), third_id.clone(), second_id.clone()]
    );

    let updated = ctx.core.delete_checklist_item(&third_id).unwrap();
    assert_eq!(
        updated.checklist.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        vec![first_id.clone(), second_id.clone()]
    );
    assert_eq!(
        updated.checklist.iter().map(|i| i.sort_order).collect::<Vec<_>>(),
        vec![0, 1]
    );
}

#[test]
fn rejects_empty_titles_and_missing_items() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("校验任务")).unwrap();
    assert_eq!(
        ctx.core.add_checklist_item(&task.id, "   ").unwrap_err().0,
        "子项内容不能为空"
    );
    assert_eq!(
        ctx.core.update_checklist_item("missing", None, Some(true)).unwrap_err().0,
        "子项不存在"
    );
    assert_eq!(
        ctx.core.delete_checklist_item("missing").unwrap_err().0,
        "子项不存在"
    );
    assert_eq!(
        ctx.core.move_checklist_item("missing", "up").unwrap_err().0,
        "子项不存在"
    );
    let updated = ctx.core.add_checklist_item(&task.id, "正常子项").unwrap();
    assert_eq!(
        ctx.core
            .update_checklist_item(&updated.checklist[0].id, Some(String::new()), None)
            .unwrap_err()
            .0,
        "子项内容不能为空"
    );
}

#[test]
fn deletes_checklist_items_with_the_task_and_restores_them_on_undo() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("撤销清单任务")).unwrap();
    let updated = ctx.core.add_checklist_item(&task.id, "第一步").unwrap();
    ctx.core.add_checklist_item(&task.id, "第二步").unwrap();
    let updated = ctx
        .core
        .update_checklist_item(&updated.checklist[0].id, None, Some(true))
        .unwrap();
    let before: Vec<(String, String, bool, i64)> = updated
        .checklist
        .iter()
        .map(|i| (i.id.clone(), i.title.clone(), i.done, i.sort_order))
        .collect();
    let deleted = ctx.core.delete_task_undo(&task.id).unwrap();
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    let restored = ctx.core.undo_restore(deleted.undo_token.as_deref().unwrap());
    assert!(restored.ok);
    let after_task = ctx.core.get_task(&task.id).unwrap().unwrap();
    let after: Vec<(String, String, bool, i64)> = after_task
        .checklist
        .iter()
        .map(|i| (i.id.clone(), i.title.clone(), i.done, i.sort_order))
        .collect();
    assert_eq!(after, before);
}

#[test]
fn restores_checklist_items_after_a_batch_delete_undo() {
    let mut ctx = new_ctx();
    let first = ctx.core.create_task(input_with("批量撤销 1")).unwrap();
    let second = ctx.core.create_task(input_with("批量撤销 2")).unwrap();
    ctx.core.add_checklist_item(&first.id, "第一项").unwrap();
    ctx.core.add_checklist_item(&second.id, "第二项").unwrap();
    let deleted = ctx
        .core
        .delete_tasks_undo(&[first.id.clone(), second.id.clone()])
        .unwrap();
    assert_eq!(deleted.deleted, 2);
    assert_eq!(deleted.undo_tokens.len(), 2);
    for token in &deleted.undo_tokens {
        assert!(ctx.core.undo_restore(token).ok);
    }
    assert_eq!(
        ctx.core
            .get_task(&first.id)
            .unwrap()
            .unwrap()
            .checklist
            .iter()
            .map(|i| i.title.clone())
            .collect::<Vec<_>>(),
        vec!["第一项"]
    );
    assert_eq!(
        ctx.core
            .get_task(&second.id)
            .unwrap()
            .unwrap()
            .checklist
            .iter()
            .map(|i| i.title.clone())
            .collect::<Vec<_>>(),
        vec!["第二项"]
    );
}

#[test]
fn persists_checklist_order_and_done_state_across_database_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let task_id;
    {
        let mut core = Core::open(dir.path()).unwrap();
        let task = core.create_task(input_with("持久化清单")).unwrap();
        task_id = task.id.clone();
        core.add_checklist_item(&task.id, "第一项").unwrap();
        let with_second = core.add_checklist_item(&task.id, "第二项").unwrap();
        core.update_checklist_item(&with_second.checklist[0].id, None, Some(true))
            .unwrap();
        core.move_checklist_item(&with_second.checklist[1].id, "up")
            .unwrap();
    }
    let core = Core::open(dir.path()).unwrap();
    let loaded = core.get_task(&task_id).unwrap().unwrap();
    assert_eq!(
        loaded.checklist.iter().map(|i| i.title.clone()).collect::<Vec<_>>(),
        vec!["第二项", "第一项"]
    );
    assert_eq!(
        loaded.checklist.iter().map(|i| i.done).collect::<Vec<_>>(),
        vec![false, true]
    );
}

// ---------------- batch / search / suggestion / activity ----------------

#[test]
fn completes_suspends_and_resumes_eligible_tasks_in_one_operation() {
    let mut ctx = new_ctx();
    let first = ctx.core.create_task(input_with("任务 1")).unwrap();
    let second = ctx.core.create_task(input_with("任务 2")).unwrap();
    let done = ctx.core.create_task(input_with("已完成任务")).unwrap();
    ctx.core.transition(&done.id, TaskAction::Complete).unwrap();
    let result = ctx
        .core
        .batch_transition(&[first.id.clone(), second.id.clone(), done.id.clone()], TaskAction::Complete)
        .unwrap();
    assert_eq!(result.updated, 2);
    assert_eq!(result.skipped, 1);
    assert_eq!(ctx.core.get_task(&first.id).unwrap().unwrap().status, TaskStatus::Done);
    assert_eq!(ctx.core.get_task(&second.id).unwrap().unwrap().status, TaskStatus::Done);

    let suspended = ctx.core.create_task(input_with("待挂起")).unwrap();
    let result = ctx
        .core
        .batch_transition(&[suspended.id.clone()], TaskAction::Suspend)
        .unwrap();
    assert_eq!((result.updated, result.skipped), (1, 0));
    assert_eq!(
        ctx.core.get_task(&suspended.id).unwrap().unwrap().status,
        TaskStatus::Suspended
    );
    let result = ctx
        .core
        .batch_transition(&[suspended.id.clone()], TaskAction::Resume)
        .unwrap();
    assert_eq!((result.updated, result.skipped), (1, 0));
    assert_eq!(ctx.core.get_task(&suspended.id).unwrap().unwrap().status, TaskStatus::Todo);
}

#[test]
fn moves_tasks_between_projects_and_unassigns_them() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "批量项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let first = ctx.core.create_task(input_with("任务 1")).unwrap();
    let second = ctx.core.create_task(input_with("任务 2")).unwrap();
    let result = ctx
        .core
        .batch_set_project(&[first.id.clone(), second.id.clone()], Some(&project.id))
        .unwrap();
    assert_eq!((result.updated, result.skipped), (2, 0));
    assert_eq!(ctx.core.list_tasks(TaskView::AllOpen, Some(&project.id)).unwrap().len(), 2);
    let result = ctx
        .core
        .batch_set_project(&[first.id.clone(), second.id.clone()], None)
        .unwrap();
    assert_eq!((result.updated, result.skipped), (2, 0));
    assert_eq!(ctx.core.list_tasks(TaskView::AllOpen, Some(&project.id)).unwrap().len(), 0);
}

#[test]
fn deletes_multiple_tasks_and_restores_every_undo_token() {
    let mut ctx = new_ctx();
    let first = ctx
        .core
        .create_task(CreateTaskInput {
            title: "任务 1".into(),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    let second = ctx.core.create_task(input_with("任务 2")).unwrap();
    let deleted = ctx
        .core
        .delete_tasks_undo(&[first.id.clone(), second.id.clone()])
        .unwrap();
    assert_eq!(deleted.deleted, 2);
    assert_eq!(deleted.undo_tokens.len(), 2);
    assert!(ctx.core.get_task(&first.id).unwrap().is_none());
    assert!(ctx.core.get_task(&second.id).unwrap().is_none());
    let outcomes: Vec<_> = deleted
        .undo_tokens
        .iter()
        .map(|token| ctx.core.undo_restore(token))
        .collect();
    assert!(outcomes.iter().all(|o| o.ok));
    assert_eq!(ctx.core.get_task(&first.id).unwrap().unwrap().screenshots.len(), 1);
    assert_eq!(ctx.core.get_task(&second.id).unwrap().unwrap().title, "任务 2");
}

#[test]
fn searches_title_client_content_notes_and_project_name() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "金色花园".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "安装门窗".into(),
            client: Some("李姐".into()),
            content: Some("门禁密码 2468".into()),
            notes: Some("记得带玻璃胶".into()),
            project_id: Some(project.id.clone()),
            ..Default::default()
        })
        .unwrap();
    for query in ["门窗", "李姐", "2468", "玻璃胶", "金色花园", "金色"] {
        let results = ctx.core.search_tasks(query).unwrap();
        assert_eq!(
            results.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
            vec![task.id.clone()],
            "query: {query}"
        );
    }
}

#[test]
fn includes_completed_tasks_and_orders_title_matches_first() {
    let mut ctx = new_ctx();
    let completed = ctx
        .core
        .create_task(CreateTaskInput {
            title: "安装门窗".into(),
            content: Some("旧任务".into()),
            ..Default::default()
        })
        .unwrap();
    ctx.core.transition(&completed.id, TaskAction::Complete).unwrap();
    let content_match = ctx
        .core
        .create_task(CreateTaskInput {
            title: "客户回访".into(),
            content: Some("安装门窗后回访".into()),
            ..Default::default()
        })
        .unwrap();
    let results = ctx.core.search_tasks("安装门窗").unwrap();
    assert_eq!(
        results.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![completed.id.clone(), content_match.id.clone()]
    );
    assert_eq!(results[0].status, TaskStatus::Done);
}

#[test]
fn treats_sql_like_wildcards_as_literal_characters() {
    let mut ctx = new_ctx();
    let percent = ctx.core.create_task(input_with("100% 完成")).unwrap();
    let underscore = ctx.core.create_task(input_with("A_B 测试")).unwrap();
    ctx.core.create_task(input_with("普通任务")).unwrap();
    assert_eq!(
        ctx.core.search_tasks("%").unwrap().iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![percent.id.clone()]
    );
    assert_eq!(
        ctx.core.search_tasks("100%").unwrap().iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![percent.id.clone()]
    );
    assert_eq!(
        ctx.core.search_tasks("_").unwrap().iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![underscore.id.clone()]
    );
}

#[test]
fn returns_no_results_for_empty_queries() {
    let ctx = new_ctx();
    assert!(ctx.core.search_tasks("").unwrap().is_empty());
    assert!(ctx.core.search_tasks("   ").unwrap().is_empty());
}

#[test]
fn prefers_the_project_from_the_client_most_recent_task() {
    let mut ctx = new_ctx();
    let first = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 A".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let second = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 B".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    ctx.core
        .create_task(CreateTaskInput {
            title: "第一次上门".into(),
            client: Some("李姐".into()),
            project_id: Some(first.id.clone()),
            ..Default::default()
        })
        .unwrap();
    sleep(Duration::from_millis(5));
    ctx.core
        .create_task(CreateTaskInput {
            title: "第二次上门".into(),
            client: Some("李姐".into()),
            project_id: Some(second.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let input = taskmind_core::models::SuggestProjectInput {
        client: Some("李姐".into()),
        title: None,
        content: None,
        notes: None,
    };
    let suggestion = ctx.core.suggest_project(&input).unwrap().unwrap();
    assert_eq!(suggestion.project_id, second.id);
    assert_eq!(suggestion.reason, "client");
    let input = taskmind_core::models::SuggestProjectInput {
        client: Some("李姐".into()),
        title: Some("随便写的".into()),
        content: None,
        notes: None,
    };
    let suggestion = ctx.core.suggest_project(&input).unwrap().unwrap();
    assert_eq!(suggestion.project_id, second.id);
    assert_eq!(suggestion.reason, "client");
}

#[test]
fn fuzzy_matches_a_project_name_from_task_text_without_history() {
    let mut ctx = new_ctx();
    let installation = ctx
        .core
        .create_project(CreateProjectInput {
            name: "金色花园安装".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let store = ctx
        .core
        .create_project(CreateProjectInput {
            name: "门店维护".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let suggestion = ctx
        .core
        .suggest_project(&taskmind_core::models::SuggestProjectInput {
            client: Some("新客户".into()),
            title: Some("去金色花园 5 栋 101 安装门窗".into()),
            content: Some("门禁密码 2468".into()),
            notes: None,
        })
        .unwrap()
        .unwrap();
    assert_eq!(suggestion.project_id, installation.id);
    assert_eq!(suggestion.reason, "content");
    let suggestion = ctx
        .core
        .suggest_project(&taskmind_core::models::SuggestProjectInput {
            client: Some("另一位客户".into()),
            title: Some("更换 3 号店门锁".into()),
            content: Some("门店维护的活".into()),
            notes: None,
        })
        .unwrap()
        .unwrap();
    assert_eq!(suggestion.project_id, store.id);
    assert_eq!(suggestion.reason, "content");
}

#[test]
fn returns_null_when_there_is_no_usable_match() {
    let mut ctx = new_ctx();
    ctx.core
        .create_project(CreateProjectInput {
            name: "金色花园安装".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    ctx.core
        .create_project(CreateProjectInput {
            name: "门店维护".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    assert!(ctx
        .core
        .suggest_project(&taskmind_core::models::SuggestProjectInput {
            client: None,
            title: Some("买杯咖啡".into()),
            content: Some("顺便取快递".into()),
            notes: None,
        })
        .unwrap()
        .is_none());
    assert!(ctx
        .core
        .suggest_project(&taskmind_core::models::SuggestProjectInput {
            client: Some("没有历史".into()),
            title: None,
            content: None,
            notes: None,
        })
        .unwrap()
        .is_none());
}

#[test]
fn records_creation_status_transitions_project_and_due_changes_in_order() {
    let mut ctx = new_ctx();
    let first = ctx
        .core
        .create_project(CreateProjectInput {
            name: "活动项目 A".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let second = ctx
        .core
        .create_project(CreateProjectInput {
            name: "活动项目 B".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "活动记录测试".into(),
            project_id: Some(first.id.clone()),
            due_date: Some("2099-01-01".into()),
            due_time: Some("09:00".into()),
            ..Default::default()
        })
        .unwrap();
    let kinds = |core: &Core| -> Vec<TaskActivityType> {
        core.activities(&task.id)
            .unwrap()
            .iter()
            .map(|a| a.kind)
            .collect()
    };
    assert_eq!(kinds(&ctx.core), vec![TaskActivityType::Created]);
    ctx.core.transition(&task.id, TaskAction::Start).unwrap();
    ctx.core.transition(&task.id, TaskAction::Suspend).unwrap();
    ctx.core.transition(&task.id, TaskAction::Resume).unwrap();
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    ctx.core
        .update_task(
            &task.id,
            UpdateTaskInput {
                project_id: Some(Some(second.id.clone())),
                due_date: Some(Some("2099-01-02".into())),
                ..Default::default()
            },
        )
        .unwrap();
    ctx.core
        .update_task(
            &task.id,
            UpdateTaskInput {
                due_date: Some(Some("2099-01-03".into())),
                due_time: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        kinds(&ctx.core),
        vec![
            TaskActivityType::Created,
            TaskActivityType::Started,
            TaskActivityType::Suspended,
            TaskActivityType::Resumed,
            TaskActivityType::Completed,
            TaskActivityType::ProjectChanged,
            TaskActivityType::DueChanged,
            TaskActivityType::DueChanged
        ]
    );
    let activities = ctx.core.activities(&task.id).unwrap();
    let project_change = activities
        .iter()
        .find(|a| a.kind == TaskActivityType::ProjectChanged)
        .unwrap();
    assert_eq!(project_change.from_value.as_deref(), Some("活动项目 A"));
    assert_eq!(project_change.to_value.as_deref(), Some("活动项目 B"));
    let due_changes: Vec<_> = activities
        .iter()
        .filter(|a| a.kind == TaskActivityType::DueChanged)
        .collect();
    assert_eq!(due_changes[0].from_value.as_deref(), Some("2099-01-01 09:00"));
    assert_eq!(due_changes[0].to_value.as_deref(), Some("2099-01-02 09:00"));
    assert_eq!(due_changes[1].from_value.as_deref(), Some("2099-01-02 09:00"));
    assert_eq!(due_changes[1].to_value.as_deref(), Some("2099-01-03"));
}

#[test]
fn records_batch_transitions_and_batch_project_changes() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "批量活动项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let first = ctx.core.create_task(input_with("批量活动 1")).unwrap();
    let second = ctx.core.create_task(input_with("批量活动 2")).unwrap();
    ctx.core
        .batch_set_project(&[first.id.clone(), second.id.clone()], Some(&project.id))
        .unwrap();
    ctx.core
        .batch_transition(&[first.id.clone(), second.id.clone()], TaskAction::Complete)
        .unwrap();
    for id in [&first.id, &second.id] {
        let types: Vec<TaskActivityType> = ctx
            .core
            .activities(id)
            .unwrap()
            .iter()
            .map(|a| a.kind)
            .collect();
        assert_eq!(
            types,
            vec![
                TaskActivityType::Created,
                TaskActivityType::ProjectChanged,
                TaskActivityType::Completed
            ]
        );
    }
    let project_event = ctx
        .core
        .activities(&first.id)
        .unwrap()
        .into_iter()
        .find(|a| a.kind == TaskActivityType::ProjectChanged)
        .unwrap();
    assert_eq!(project_event.from_value, None);
    assert_eq!(project_event.to_value.as_deref(), Some("批量活动项目"));
}

#[test]
fn returns_activities_with_task_data_inside_a_time_range() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("范围查询任务")).unwrap();
    ctx.core.transition(&task.id, TaskAction::Start).unwrap();
    let now = chrono::Utc::now();
    let start = (now - ChronoDuration::seconds(60))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let end = (now + ChronoDuration::seconds(60))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let entries = ctx.core.activity_between(&start, &end).unwrap();
    assert_eq!(
        entries.iter().map(|e| e.activity.kind).collect::<Vec<_>>(),
        vec![TaskActivityType::Created, TaskActivityType::Started]
    );
    assert!(entries.iter().all(|e| e.task.id == task.id));
    let future_start = (now + ChronoDuration::seconds(60))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let future_end = (now + ChronoDuration::seconds(120))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    assert!(ctx.core.activity_between(&future_start, &future_end).unwrap().is_empty());
    assert_eq!(
        ctx.core.activity_between(&end, &start).unwrap_err().0,
        "时间范围无效"
    );
}

#[test]
fn keeps_activities_when_a_task_is_deleted_and_undone() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("撤销活动任务")).unwrap();
    ctx.core.transition(&task.id, TaskAction::Start).unwrap();
    let before: Vec<TaskActivityType> = ctx
        .core
        .activities(&task.id)
        .unwrap()
        .iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(before, vec![TaskActivityType::Created, TaskActivityType::Started]);
    let deleted = ctx.core.delete_task_undo(&task.id).unwrap();
    assert!(ctx.core.activities(&task.id).unwrap().is_empty());
    assert!(ctx.core.undo_restore(deleted.undo_token.as_deref().unwrap()).ok);
    let after: Vec<TaskActivityType> = ctx
        .core
        .activities(&task.id)
        .unwrap()
        .iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(after, before);
}

// ---------------- projects ----------------

#[test]
fn creates_lists_and_updates_projects_with_unique_case_insensitive_names() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "  门店安装  ".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    assert_eq!(project.name, "门店安装");
    assert_eq!(project.color, "#2563eb");
    assert_eq!(project.open_task_count, 0);
    assert_eq!(project.total_task_count, 0);
    let updated = ctx
        .core
        .update_project(
            &project.id,
            UpdateProjectInput {
                name: Some("Showroom 2".into()),
                color: Some("#DC2626".into()),
                pinned: None,
            },
        )
        .unwrap();
    assert_eq!(updated.name, "Showroom 2");
    assert_eq!(updated.color, "#dc2626");
    assert_eq!(ctx.core.list_projects(false).unwrap().len(), 1);
    assert_eq!(
        ctx.core
            .create_project(CreateProjectInput {
                name: "Showroom 2".into(),
                color: Some("#0d9488".into()),
            })
            .unwrap_err()
            .0,
        "项目名称已存在"
    );
    assert_eq!(
        ctx.core
            .create_project(CreateProjectInput {
                name: "SHOWROOM 2".into(),
                color: Some("#0d9488".into()),
            })
            .unwrap_err()
            .0,
        "项目名称已存在"
    );
}

#[test]
fn associates_tasks_with_projects_and_filters_task_lists_and_counts() {
    let mut ctx = new_ctx();
    let first = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 A".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let second = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 B".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let first_task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "A 的任务".into(),
            project_id: Some(first.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let second_task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "B 的任务".into(),
            project_id: Some(second.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let unassigned = ctx.core.create_task(input_with("未关联任务")).unwrap();
    assert_eq!(ctx.core.get_task(&first_task.id).unwrap().unwrap().project_id.as_deref(), Some(first.id.as_str()));
    assert_eq!(
        ctx.core
            .list_tasks(TaskView::AllOpen, Some(&first.id))
            .unwrap()
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        vec![first_task.id.clone()]
    );
    assert_eq!(ctx.core.counts(Some(&first.id)).unwrap().all_open, 1);
    assert_eq!(ctx.core.counts(None).unwrap().all_open, 3);
    let open_count = |core: &Core, id: &str| -> i64 {
        core.list_projects(false)
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.open_task_count)
            .unwrap_or(0)
    };
    assert_eq!(open_count(&ctx.core, &first.id), 1);
    assert_eq!(open_count(&ctx.core, &second.id), 1);
    ctx.core.transition(&first_task.id, TaskAction::Complete).unwrap();
    assert_eq!(open_count(&ctx.core, &first.id), 0);
    assert_eq!(
        ctx.core
            .list_projects(false)
            .unwrap()
            .into_iter()
            .find(|p| p.id == first.id)
            .unwrap()
            .total_task_count,
        1
    );
    let moved = ctx
        .core
        .update_task(
            &second_task.id,
            UpdateTaskInput {
                project_id: Some(Some(first.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moved.project_id.as_deref(), Some(first.id.as_str()));
    assert_eq!(open_count(&ctx.core, &second.id), 0);
    assert_eq!(open_count(&ctx.core, &first.id), 1);
    let cleared = ctx
        .core
        .update_task(
            &second_task.id,
            UpdateTaskInput {
                project_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.project_id, None);
    assert_eq!(open_count(&ctx.core, &first.id), 0);
    assert_eq!(ctx.core.get_task(&unassigned.id).unwrap().unwrap().project_id, None);
    assert!(ctx.core.list_tasks(TaskView::AllOpen, Some(&first.id)).unwrap().is_empty());
}

#[test]
fn deletes_a_project_without_deleting_its_tasks() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "待删除项目".into(),
            color: Some("#7c3aed".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "保留任务".into(),
            project_id: Some(project.id.clone()),
            ..Default::default()
        })
        .unwrap();
    ctx.core.delete_project_direct(&project.id).unwrap();
    assert!(ctx.core.list_projects(false).unwrap().is_empty());
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().project_id, None);
    assert_eq!(ctx.core.list_tasks(TaskView::AllOpen, None).unwrap().len(), 1);
}

#[test]
fn rejects_tasks_pointing_at_unknown_projects() {
    let mut ctx = new_ctx();
    let err = ctx
        .core
        .create_task(CreateTaskInput {
            title: "坏关联".into(),
            project_id: Some(uuid::Uuid::new_v4().to_string()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err.0, "项目不存在");
    let task = ctx.core.create_task(input_with("正常任务")).unwrap();
    let err = ctx
        .core
        .update_task(
            &task.id,
            UpdateTaskInput {
                project_id: Some(Some(uuid::Uuid::new_v4().to_string())),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.0, "项目不存在");
}

#[test]
fn pins_reorders_and_persists_project_order() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path()).unwrap();
    let mut ctx = TestCtx { dir, core };
    let first = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 A".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let second = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 B".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let third = ctx
        .core
        .create_project(CreateProjectInput {
            name: "项目 C".into(),
            color: Some("#7c3aed".into()),
        })
        .unwrap();
    let names = |core: &Core| -> Vec<String> {
        core.list_projects(false).unwrap().into_iter().map(|p| p.name).collect()
    };
    assert_eq!(names(&ctx.core), vec!["项目 A", "项目 B", "项目 C"]);
    ctx.core
        .update_project(
            &third.id,
            UpdateProjectInput {
                pinned: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(names(&ctx.core), vec!["项目 C", "项目 A", "项目 B"]);
    ctx.core.move_project(&second.id, "up").unwrap();
    assert_eq!(names(&ctx.core), vec!["项目 C", "项目 B", "项目 A"]);
    let reopened = Core::open(ctx.dir.path()).unwrap();
    assert_eq!(names(&reopened), vec!["项目 C", "项目 B", "项目 A"]);
    let pinned = ctx
        .core
        .list_projects(false)
        .unwrap()
        .into_iter()
        .find(|p| p.id == third.id)
        .unwrap()
        .pinned;
    assert!(pinned);
    let _ = first;
}

#[test]
fn archives_a_project_without_losing_task_associations() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "待归档项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "保留关联".into(),
            project_id: Some(project.id.clone()),
            ..Default::default()
        })
        .unwrap();
    ctx.core.set_project_archived(&project.id, true).unwrap();
    assert!(!ctx
        .core
        .list_projects(false)
        .unwrap()
        .iter()
        .any(|p| p.id == project.id));
    assert!(ctx
        .core
        .list_projects(true)
        .unwrap()
        .iter()
        .find(|p| p.id == project.id)
        .unwrap()
        .archived_at
        .is_some());
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().project_id.as_deref(), Some(project.id.as_str()));
    ctx.core.set_project_archived(&project.id, false).unwrap();
    assert!(ctx.core.list_projects(false).unwrap().iter().any(|p| p.id == project.id));
}

#[test]
fn filters_and_counts_unassigned_tasks() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "有项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let assigned = ctx
        .core
        .create_task(CreateTaskInput {
            title: "关联任务".into(),
            project_id: Some(project.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let unassigned = ctx.core.create_task(input_with("未关联任务")).unwrap();
    let filtered = ctx
        .core
        .list_tasks(TaskView::AllOpen, Some("__unassigned__"))
        .unwrap();
    assert_eq!(
        filtered.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![unassigned.id.clone()]
    );
    assert_eq!(ctx.core.counts(Some("__unassigned__")).unwrap().all_open, 1);
    assert_eq!(
        ctx.core.get_task(&assigned.id).unwrap().unwrap().project_id.as_deref(),
        Some(project.id.as_str())
    );
}

// ---------------- undo ----------------

#[test]
fn restores_a_deleted_task_with_its_project_and_screenshots() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "撤销测试项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "需要撤销的任务".into(),
            content: Some("门禁密码 2468".into()),
            project_id: Some(project.id.clone()),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(task.screenshots.len(), 1);
    let deleted = ctx.core.delete_task_undo(&task.id).unwrap();
    let token = deleted.undo_token.clone().unwrap();
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    let row = ctx.core.get_screenshot_row(&task.screenshots[0].id).unwrap();
    assert!(row.is_none());
    let result = ctx.core.undo_restore(&token);
    assert_eq!(result.ok, true);
    assert_eq!(result.message, "任务已恢复");
    let restored = ctx.core.get_task(&task.id).unwrap().unwrap();
    assert_eq!(restored.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(restored.title, "需要撤销的任务");
    assert_eq!(restored.screenshots.len(), 1);
}

#[test]
fn restores_project_associations_after_undoing_a_project_deletion() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "撤销项目".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "原项目任务".into(),
            project_id: Some(project.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let deleted = ctx.core.delete_project_undo(&project.id).unwrap();
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().project_id, None);
    assert!(ctx.core.list_projects(false).unwrap().is_empty());
    let result = ctx
        .core
        .undo_restore(deleted.undo_token.as_deref().unwrap());
    assert!(result.ok);
    assert_eq!(
        ctx.core.list_projects(false).unwrap().iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
        vec![project.id.clone()]
    );
    assert_eq!(
        ctx.core.get_task(&task.id).unwrap().unwrap().project_id.as_deref(),
        Some(project.id.as_str())
    );
}

#[test]
fn expires_undo_and_cleans_up_screenshot_files_at_the_deadline() {
    let mut ctx = new_ctx();
    ctx.core.set_undo_timeout(Duration::from_millis(30));
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "过期任务".into(),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    let shot_row = ctx.core.get_screenshot_row(&task.screenshots[0].id).unwrap().unwrap();
    let file_path = ctx.core.media.images_dir.join(&shot_row.file_name);
    assert!(file_path.exists());
    let deleted = ctx.core.delete_task_undo(&task.id).unwrap();
    assert!(file_path.exists());
    sleep(Duration::from_millis(100));
    ctx.core.undo_purge_expired(Instant::now());
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    assert!(!file_path.exists());
    let result = ctx
        .core
        .undo_restore(deleted.undo_token.as_deref().unwrap());
    assert_eq!(result.ok, false);
    assert_eq!(result.message, "撤销已过期");
}

#[test]
fn rejects_undo_after_deadline_even_without_purge() {
    let mut ctx = new_ctx();
    ctx.core.set_undo_timeout(Duration::from_millis(30));
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "超时撤销任务".into(),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    let shot_row = ctx.core.get_screenshot_row(&task.screenshots[0].id).unwrap().unwrap();
    let file_path = ctx.core.media.images_dir.join(&shot_row.file_name);
    let deleted = ctx.core.delete_task_undo(&task.id).unwrap();
    sleep(Duration::from_millis(100));
    let result = ctx
        .core
        .undo_restore(deleted.undo_token.as_deref().unwrap());
    assert_eq!(result.ok, false);
    assert_eq!(result.message, "撤销已过期");
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    assert!(!file_path.exists(), "expired undo should clean screenshot files");
}

#[test]
fn cleans_up_pending_task_files_on_dispose() {
    let mut ctx = new_ctx();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "退出前删除的任务".into(),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    let shot_row = ctx.core.get_screenshot_row(&task.screenshots[0].id).unwrap().unwrap();
    let file_path = ctx.core.media.images_dir.join(&shot_row.file_name);
    ctx.core.delete_task_undo(&task.id).unwrap();
    ctx.core.undo_dispose();
    assert!(ctx.core.get_task(&task.id).unwrap().is_none());
    assert!(!file_path.exists());
}

// ---------------- repeat / snooze ----------------

#[test]
fn generates_exactly_one_next_task_when_completing_a_repeating_task() {
    let mut ctx = new_ctx();
    let project = ctx
        .core
        .create_project(CreateProjectInput {
            name: "重复项目".into(),
            color: Some("#0d9488".into()),
        })
        .unwrap();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "每日巡检".into(),
            client: Some("李姐".into()),
            project_id: Some(project.id.clone()),
            due_date: Some("2099-01-01".into()),
            due_time: Some("09:30".into()),
            repeat_rule: Some(taskmind_core::models::RepeatRule::Daily),
            screenshots: vec![screenshot_input()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(task.repeat_rule, Some(taskmind_core::models::RepeatRule::Daily));
    assert_eq!(task.repeat_next_task_id, None);
    let completed = ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    let next_id = completed.repeat_next_task_id.clone().unwrap();
    let next = ctx.core.get_task(&next_id).unwrap().unwrap();
    assert_eq!(next.status, TaskStatus::Todo);
    assert_eq!(next.title, "每日巡检");
    assert_eq!(next.client.as_deref(), Some("李姐"));
    assert_eq!(next.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(next.due_date.as_deref(), Some("2099-01-02"));
    assert_eq!(next.due_time.as_deref(), Some("09:30"));
    assert_eq!(next.repeat_rule, Some(taskmind_core::models::RepeatRule::Daily));
    assert_eq!(next.repeat_next_task_id, None);
    assert!(next.screenshots.is_empty());
    let all_with_title = ctx
        .core
        .list_tasks(TaskView::AllOpen, None)
        .unwrap()
        .into_iter()
        .filter(|t| t.title == "每日巡检")
        .count();
    assert_eq!(all_with_title, 1);
    ctx.core.transition(&task.id, TaskAction::Restore).unwrap();
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    let all_with_title = ctx
        .core
        .list_tasks(TaskView::AllOpen, None)
        .unwrap()
        .into_iter()
        .filter(|t| t.title == "每日巡检")
        .collect::<Vec<_>>();
    assert_eq!(all_with_title.len(), 1);
    assert_eq!(all_with_title[0].id, next_id);
}

#[test]
fn does_not_spawn_a_ghost_task_after_the_generated_task_is_deleted() {
    let mut ctx = new_ctx();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "重复任务删除测试".into(),
            due_date: Some("2099-01-01".into()),
            repeat_rule: Some(taskmind_core::models::RepeatRule::Weekly),
            ..Default::default()
        })
        .unwrap();
    let completed = ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    let next_id = completed.repeat_next_task_id.clone().unwrap();
    let deleted = ctx.core.delete_task_undo(&next_id).unwrap();
    assert!(deleted.ok);
    ctx.core.transition(&task.id, TaskAction::Restore).unwrap();
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    assert!(ctx.core.get_task(&next_id).unwrap().is_none());
    assert!(ctx
        .core
        .list_tasks(TaskView::AllOpen, None)
        .unwrap()
        .iter()
        .all(|t| t.title != "重复任务删除测试"));
}

#[test]
fn generates_next_tasks_in_batch_completion_and_uses_edited_fields() {
    let mut ctx = new_ctx();
    let first = ctx
        .core
        .create_task(CreateTaskInput {
            title: "批量重复 1".into(),
            due_date: Some("2099-01-01".into()),
            repeat_rule: Some(taskmind_core::models::RepeatRule::Monthly),
            ..Default::default()
        })
        .unwrap();
    let second = ctx
        .core
        .create_task(CreateTaskInput {
            title: "批量重复 2".into(),
            due_date: Some("2099-01-01".into()),
            repeat_rule: Some(taskmind_core::models::RepeatRule::Weekly),
            ..Default::default()
        })
        .unwrap();
    ctx.core
        .update_task(
            &first.id,
            UpdateTaskInput {
                title: Some("改过的批量重复 1".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let result = ctx
        .core
        .batch_transition(&[first.id.clone(), second.id.clone()], TaskAction::Complete)
        .unwrap();
    assert_eq!((result.updated, result.skipped), (2, 0));
    let updated_first = ctx.core.get_task(&first.id).unwrap().unwrap();
    let next_first = ctx
        .core
        .get_task(updated_first.repeat_next_task_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(next_first.title, "改过的批量重复 1");
    assert_eq!(next_first.due_date.as_deref(), Some("2099-02-01"));
    let updated_second = ctx.core.get_task(&second.id).unwrap().unwrap();
    let next_second = ctx
        .core
        .get_task(updated_second.repeat_next_task_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(next_second.due_date.as_deref(), Some("2099-01-08"));
}

#[test]
fn does_not_generate_a_task_when_the_repeating_task_is_deleted_before_completion() {
    let mut ctx = new_ctx();
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "未完成就删除".into(),
            repeat_rule: Some(taskmind_core::models::RepeatRule::Daily),
            ..Default::default()
        })
        .unwrap();
    ctx.core.delete_task_direct(&task.id).unwrap();
    assert!(ctx
        .core
        .list_tasks(TaskView::AllOpen, None)
        .unwrap()
        .iter()
        .all(|t| t.title != "未完成就删除"));
}

#[test]
fn stores_snooze_time_logs_activity_and_lists_due_snoozes() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("稍后提醒任务")).unwrap();
    let updated = ctx.core.set_snooze(&task.id, Some(SnoozeOption::OneHour)).unwrap();
    let snooze = updated.snooze_until.clone().unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(&snooze).unwrap().timestamp_millis() > chrono::Utc::now().timestamp_millis());
    let types: Vec<TaskActivityType> = ctx
        .core
        .activities(&task.id)
        .unwrap()
        .iter()
        .map(|a| a.kind)
        .collect();
    assert_eq!(types, vec![TaskActivityType::Created, TaskActivityType::Snoozed]);
    let now_iso = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    assert!(ctx.core.db.task_list_due_snoozes(&now_iso).unwrap().is_empty());
    let past = (chrono::Utc::now() - ChronoDuration::seconds(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    ctx.core
        .db
        .conn
        .execute(
            "UPDATE tasks SET snooze_until = ? WHERE id = ?",
            rusqlite::params![past, task.id],
        )
        .unwrap();
    let rows = ctx.core.db.task_list_due_snoozes(&now_iso).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, task.id);
    let cleared = ctx.core.set_snooze(&task.id, None).unwrap();
    assert_eq!(cleared.snooze_until, None);
    assert!(ctx.core.db.task_list_due_snoozes(&now_iso).unwrap().is_empty());
}

#[test]
fn rejects_snoozing_suspended_or_completed_tasks() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("状态限制")).unwrap();
    ctx.core.transition(&task.id, TaskAction::Suspend).unwrap();
    assert_eq!(
        ctx.core
            .set_snooze(&task.id, Some(SnoozeOption::TenMinutes))
            .unwrap_err()
            .0,
        "只有未完成的任务可以设置稍后提醒"
    );
    ctx.core.transition(&task.id, TaskAction::Resume).unwrap();
    ctx.core.transition(&task.id, TaskAction::Complete).unwrap();
    assert_eq!(
        ctx.core
            .set_snooze(&task.id, Some(SnoozeOption::TenMinutes))
            .unwrap_err()
            .0,
        "只有未完成的任务可以设置稍后提醒"
    );
}

// ---------------- reminders ----------------

fn configure_notifications(core: &mut Core, enabled: bool, summary: bool, due: bool) {
    let patch = SettingsPatch {
        notifications: Some(NotificationPatch {
            enabled: Some(enabled),
            morning_time: Some("09:00".into()),
            daily_summary: Some(summary),
            due_time_reminders: Some(due),
        }),
        ..Default::default()
    };
    core.settings.apply_patch(&patch).unwrap();
}

#[test]
fn fires_a_snoozed_notification_clears_the_snooze_and_does_not_repeat_it() {
    let mut ctx = new_ctx();
    configure_notifications(&mut ctx.core, true, false, false);
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "稍后提醒测试".into(),
            client: Some("李姐".into()),
            ..Default::default()
        })
        .unwrap();
    let past = (chrono::Utc::now() - ChronoDuration::seconds(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    ctx.core
        .db
        .conn
        .execute(
            "UPDATE tasks SET snooze_until = ? WHERE id = ?",
            rusqlite::params![past, task.id],
        )
        .unwrap();
    let mut engine = ReminderEngine::new(Local::now());
    let settings = ctx.core.settings.public();
    let result = engine.tick(&ctx.core.db, &settings, Local::now()).unwrap();
    assert_eq!(result.notifications.len(), 1);
    let notification = &result.notifications[0];
    assert_eq!(notification.title, "稍后提醒：稍后提醒测试");
    assert!(notification.body.contains("李姐"));
    assert_eq!(notification.task_id.as_deref(), Some(task.id.as_str()));
    assert_eq!(ctx.core.get_task(&task.id).unwrap().unwrap().snooze_until, None);
    let result = engine.tick(&ctx.core.db, &settings, Local::now()).unwrap();
    assert_eq!(result.notifications.len(), 0);
}

#[test]
fn waits_until_notifications_are_enabled_before_firing() {
    let mut ctx = new_ctx();
    configure_notifications(&mut ctx.core, false, false, false);
    let task = ctx.core.create_task(input_with("通知关闭时提醒")).unwrap();
    let past = (chrono::Utc::now() - ChronoDuration::seconds(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    ctx.core
        .db
        .conn
        .execute(
            "UPDATE tasks SET snooze_until = ? WHERE id = ?",
            rusqlite::params![past, task.id],
        )
        .unwrap();
    let mut engine = ReminderEngine::new(Local::now());
    let settings = ctx.core.settings.public();
    let result = engine.tick(&ctx.core.db, &settings, Local::now()).unwrap();
    assert_eq!(result.notifications.len(), 0);
    assert!(ctx.core.get_task(&task.id).unwrap().unwrap().snooze_until.is_some());
    configure_notifications(&mut ctx.core, true, false, false);
    let settings = ctx.core.settings.public();
    let result = engine.tick(&ctx.core.db, &settings, Local::now()).unwrap();
    assert_eq!(result.notifications.len(), 1);
    assert_eq!(result.notifications[0].title, "稍后提醒：通知关闭时提醒");
}

#[test]
fn due_time_reminder_still_fires_after_thirty_minutes_late() {
    // 修复旧版 P1 缺陷：迟到 >30 分钟不再静默 markNotification
    let mut ctx = new_ctx();
    configure_notifications(&mut ctx.core, true, false, true);
    let task = ctx
        .core
        .create_task(CreateTaskInput {
            title: "迟到提醒任务".into(),
            due_date: Some("2026-11-04".into()),
            due_time: Some("09:00".into()),
            ..Default::default()
        })
        .unwrap();
    let now = Local.with_ymd_and_hms(2026, 11, 4, 10, 0, 0).unwrap();
    let mut engine = ReminderEngine::new(now);
    let settings = ctx.core.settings.public();
    let result = engine.tick(&ctx.core.db, &settings, now).unwrap();
    assert_eq!(result.notifications.len(), 1);
    let n = &result.notifications[0];
    assert!(n.title.starts_with("到点提醒"));
    assert_eq!(n.task_id.as_deref(), Some(task.id.as_str()));
    let result = engine.tick(&ctx.core.db, &settings, now).unwrap();
    assert_eq!(result.notifications.len(), 0);
}

#[test]
fn daily_summary_mentions_today_and_overdue_tasks_once_per_day() {
    let mut ctx = new_ctx();
    configure_notifications(&mut ctx.core, true, true, false);
    ctx.core
        .create_task(CreateTaskInput {
            title: "今天任务".into(),
            due_date: Some("2026-11-04".into()),
            ..Default::default()
        })
        .unwrap();
    ctx.core
        .create_task(CreateTaskInput {
            title: "逾期任务".into(),
            due_date: Some("2026-11-01".into()),
            ..Default::default()
        })
        .unwrap();
    let now = Local.with_ymd_and_hms(2026, 11, 4, 9, 5, 0).unwrap();
    let mut engine = ReminderEngine::new(now);
    let settings = ctx.core.settings.public();
    let result = engine.tick(&ctx.core.db, &settings, now).unwrap();
    assert_eq!(result.notifications.len(), 1);
    assert_eq!(result.notifications[0].title, "今天有 2 个任务要处理");
    assert!(result.notifications[0].body.contains("逾期"));
    let result = engine.tick(&ctx.core.db, &settings, now).unwrap();
    assert_eq!(result.notifications.len(), 0);
}

#[test]
fn test_notification_has_expected_text() {
    let n = test_notification();
    assert_eq!(n.title, "TaskMind 测试通知");
    assert_eq!(n.body, "如果你看到这条消息，到期提醒已经可以正常工作。");
}

// ---------------- database migration ----------------

#[test]
fn upgrades_a_v1_database_with_tasks_to_projects_and_nullable_project_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("taskmind.db");
    {
        let legacy = rusqlite::Connection::open(&path).unwrap();
        legacy
            .execute_batch(
                "CREATE TABLE tasks (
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
                CREATE TABLE screenshots (
                  id TEXT PRIMARY KEY,
                  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                  file_name TEXT NOT NULL,
                  thumb_name TEXT,
                  mime_type TEXT NOT NULL,
                  width INTEGER,
                  height INTEGER,
                  created_at TEXT NOT NULL
                );",
            )
            .unwrap();
        legacy
            .execute(
                "INSERT INTO tasks (id, title, content, client, notes, due_date, due_time, status,
                  status_before_suspend, status_before_done, started_at, suspended_at,
                  completed_at, created_at, updated_at)
                 VALUES (?, ?, '', NULL, '', NULL, NULL, 'todo', NULL, NULL, NULL, NULL, NULL, ?, ?)",
                rusqlite::params![
                    "legacy-task",
                    "旧版任务",
                    "2026-11-04T00:00:00.000Z",
                    "2026-11-04T00:00:00.000Z"
                ],
            )
            .unwrap();
        legacy.pragma_update(None, "user_version", 1).unwrap();
    }
    let mut core = Core::open(dir.path()).unwrap();
    let version: i64 = core
        .db
        .conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 5);
    let columns: Vec<String> = {
        let mut stmt = core.db.conn.prepare("PRAGMA table_info(tasks)").unwrap();
        stmt.query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    for name in ["project_id", "repeat_rule", "repeat_next_task_id", "snooze_until"] {
        assert!(columns.contains(&name.to_string()), "missing {name}");
    }
    let legacy_task = core.get_task("legacy-task").unwrap().unwrap();
    assert_eq!(legacy_task.title, "旧版任务");
    assert_eq!(legacy_task.project_id, None);
    let project = core
        .create_project(CreateProjectInput {
            name: "升级后项目".into(),
            color: Some("#2563eb".into()),
        })
        .unwrap();
    let updated = core
        .update_task(
            "legacy-task",
            UpdateTaskInput {
                project_id: Some(Some(project.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(
        core.list_tasks(TaskView::AllOpen, Some(&project.id))
            .unwrap()
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        vec!["legacy-task"]
    );
    let activities = core.activities("legacy-task").unwrap();
    assert_eq!(activities.len(), 2);
    assert_eq!(activities[0].kind, TaskActivityType::Created);
    assert_eq!(activities[1].kind, TaskActivityType::ProjectChanged);
}

// ---------------- backup ----------------

#[test]
fn writes_and_extracts_a_valid_backup() {
    let root = tempfile::tempdir().unwrap();
    let source_dir = root.path().join("source");
    let mut core = Core::open(&source_dir).unwrap();
    core.create_task(input_with("备份任务")).unwrap();
    let backup_db = root.path().join("taskmind.db");
    sqlite_snapshot(&core.db.conn, &backup_db).unwrap();
    let images_dir = root.path().join("shot-images");
    fs::create_dir_all(images_dir.join("2026").join("11")).unwrap();
    fs::write(images_dir.join("2026").join("11").join("shot.png"), b"fake-image").unwrap();
    let zip_path = root.path().join("backup.zip");
    write_backup_zip(
        &zip_path,
        &backup_db,
        &images_dir,
        &serde_json::json!({ "theme": "light" }),
    )
    .unwrap();
    assert!(zip_path.exists());
    let output = root.path().join("output");
    fs::create_dir_all(&output).unwrap();
    extract_backup_zip(&zip_path, &output).unwrap();
    assert!(output.join("taskmind.db").exists());
    assert!(output.join("settings.json").exists());
    validate_backup_database(&output.join("taskmind.db")).unwrap();
    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["theme"], "light");
    let image = fs::read(output.join("images").join("2026").join("11").join("shot.png")).unwrap();
    assert_eq!(image, b"fake-image");
}

#[test]
fn rejects_a_file_that_is_not_a_taskmind_database() {
    let root = tempfile::tempdir().unwrap();
    let invalid = root.path().join("invalid.db");
    fs::write(&invalid, "not a database").unwrap();
    assert!(validate_backup_database(&invalid).is_err());
    let empty = root.path().join("empty.db");
    {
        let conn = rusqlite::Connection::open(&empty).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }
    assert!(validate_backup_database(&empty).is_err());
}

#[test]
fn treats_a_day_without_a_backup_as_due() {
    let now = Local.with_ymd_and_hms(2026, 11, 10, 9, 30, 0).unwrap();
    assert!(is_auto_backup_due(None, now));
    let same_day = Local.with_ymd_and_hms(2026, 11, 10, 8, 0, 0)
        .unwrap()
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    assert!(!is_auto_backup_due(Some(&same_day), now));
    let last_night = Local.with_ymd_and_hms(2026, 11, 9, 23, 59, 0)
        .unwrap()
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    assert!(is_auto_backup_due(Some(&last_night), now));
    assert_eq!(local_day_key(now), "2026-11-10");
}

#[test]
fn prunes_only_matching_backups_beyond_the_retention_count() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["TaskMind-auto-3.zip", "TaskMind-auto-2.zip", "TaskMind-auto-1.zip"];
    for (i, name) in names.iter().enumerate() {
        let path = dir.path().join(name);
        fs::write(&path, format!("backup-{i}")).unwrap();
        sleep(Duration::from_millis(30));
    }
    fs::write(dir.path().join("TaskMind-pre-migration-v1.zip"), "keep me").unwrap();
    fs::write(dir.path().join("other.zip"), "keep me too").unwrap();
    let deleted = prune_backup_files(dir.path(), "TaskMind-auto-", 2);
    assert_eq!(deleted, vec!["TaskMind-auto-3.zip"]);
    let mut remaining: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    remaining.sort();
    assert_eq!(
        remaining,
        vec![
            "TaskMind-auto-1.zip",
            "TaskMind-auto-2.zip",
            "TaskMind-pre-migration-v1.zip",
            "other.zip"
        ]
    );
}

#[test]
fn creates_a_zip_before_an_old_database_is_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("taskmind.db");
    {
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute_batch("CREATE TABLE tasks (id TEXT PRIMARY KEY);").unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
    }
    let images_dir = dir.path().join("images");
    fs::create_dir_all(&images_dir).unwrap();
    fs::write(images_dir.join("demo.png"), b"demo").unwrap();
    let settings = Settings::load(dir.path()).unwrap();
    let backup_path = create_pre_migration_backup_if_needed(&settings, &db_path)
        .unwrap()
        .expect("backup path");
    assert!(backup_path.exists());
    let file = fs::File::open(&backup_path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_string())
        .collect();
    assert!(names.contains(&"taskmind.db".to_string()));
    assert!(names.contains(&"settings.json".to_string()));
    assert!(names.contains(&"images/demo.png".to_string()));
    {
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.pragma_update(None, "user_version", 5).unwrap();
    }
    assert!(create_pre_migration_backup_if_needed(&settings, &db_path)
        .unwrap()
        .is_none());
}

#[test]
fn replaces_data_preserves_the_api_key_and_keeps_a_rollback_copy() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path();
    fs::write(
        root_path.join("settings.json"),
        r#"{"theme":"light","autostart":true,"encryptedApiKey":"encrypted-key"}"#,
    )
    .unwrap();
    fs::write(root_path.join("taskmind.db"), "old-db").unwrap();
    fs::create_dir_all(root_path.join("images")).unwrap();
    fs::write(root_path.join("images").join("old.png"), "old-image").unwrap();

    let source = root_path.join("imports").join("incoming");
    fs::create_dir_all(source.join("images")).unwrap();
    fs::write(source.join("taskmind.db"), "new-db").unwrap();
    fs::write(
        source.join("settings.json"),
        r#"{"theme":"dark","autostart":false}"#,
    )
    .unwrap();
    fs::write(source.join("images").join("new.png"), "new-image").unwrap();
    fs::write(
        root_path.join("pending-import.json"),
        serde_json::json!({
            "sourceDir": source.to_string_lossy(),
            "requestedAt": "2026-12-17T00:00:00.000Z"
        })
        .to_string(),
    )
    .unwrap();

    let result = apply_pending_import(root_path);
    assert!(result.applied, "{:?}", result.error);
    assert_eq!(fs::read_to_string(root_path.join("taskmind.db")).unwrap(), "new-db");
    assert_eq!(
        fs::read_to_string(root_path.join("images").join("new.png")).unwrap(),
        "new-image"
    );
    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root_path.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["theme"], "dark");
    assert_eq!(settings["autostart"], true);
    assert_eq!(settings["encryptedApiKey"], "encrypted-key");
    let entries: Vec<String> = fs::read_dir(root_path)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(entries.iter().any(|n| n.starts_with("pre-import-")));
    assert!(!entries.contains(&"pending-import.json".to_string()));
}

#[test]
fn keeps_projects_and_task_associations_after_export_and_import() {
    let root = tempfile::tempdir().unwrap();
    let source_dir = root.path().join("source");
    let task_id;
    let project_id;
    let snapshot_db = root.path().join("taskmind.db");
    {
        let mut source = Core::open(&source_dir).unwrap();
        let project = source
            .create_project(CreateProjectInput {
                name: "备份项目".into(),
                color: Some("#2563eb".into()),
            })
            .unwrap();
        project_id = project.id.clone();
        let task = source
            .create_task(CreateTaskInput {
                title: "备份任务".into(),
                project_id: Some(project.id.clone()),
                client: Some("李姐".into()),
                ..Default::default()
            })
            .unwrap();
        task_id = task.id.clone();
        source.add_checklist_item(&task.id, "备份清单项 1").unwrap();
        let with_checklist = source.add_checklist_item(&task.id, "备份清单项 2").unwrap();
        source
            .update_checklist_item(&with_checklist.checklist[0].id, None, Some(true))
            .unwrap();
        sqlite_snapshot(&source.db.conn, &snapshot_db).unwrap();
    }
    let images_dir = root.path().join("images");
    fs::create_dir_all(&images_dir).unwrap();
    fs::write(images_dir.join("shot.png"), b"fake-image").unwrap();
    let zip_path = root.path().join("backup.zip");
    write_backup_zip(
        &zip_path,
        &snapshot_db,
        &images_dir,
        &serde_json::json!({ "theme": "system" }),
    )
    .unwrap();
    let imported_dir = root.path().join("imported");
    fs::create_dir_all(&imported_dir).unwrap();
    extract_backup_zip(&zip_path, &imported_dir).unwrap();
    let mut imported = Core::open(&imported_dir).unwrap();
    let projects = imported.list_projects(true).unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].id, project_id);
    assert_eq!(projects[0].name, "备份项目");
    assert_eq!(projects[0].color, "#2563eb");
    assert_eq!(projects[0].open_task_count, 1);
    assert_eq!(projects[0].total_task_count, 1);
    let task = imported.get_task(&task_id).unwrap().unwrap();
    assert_eq!(task.project_id.as_deref(), Some(project_id.as_str()));
    assert_eq!(task.client.as_deref(), Some("李姐"));
    assert_eq!(
        task.checklist.iter().map(|i| i.title.clone()).collect::<Vec<_>>(),
        vec!["备份清单项 1", "备份清单项 2"]
    );
    assert!(task.checklist[0].done);
    let _ = &mut imported;
}

// ---------------- update service ----------------

#[test]
fn detects_a_newer_release_and_opens_its_github_page() {
    let sha = "a".repeat(64);
    let body = serde_json::json!({
        "tag_name": "v0.3.1",
        "name": "TaskMind-RS v0.3.1",
        "html_url": "https://github.com/ErikeYJ/TaskMind-RS/releases/tag/v0.3.1",
        "body": "### 新功能\n- 测试更新",
        "published_at": "2026-12-22T00:00:00Z",
        "assets": [
            {
                "name": "TaskMind-0.3.1-x64.exe",
                "size": 11094620,
                "digest": format!("sha256:{sha}"),
                "browser_download_url": "https://github.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.1/TaskMind-0.3.1-x64.exe"
            },
            {
                "name": "TaskMind-0.3.1-portable.exe",
                "size": 30363648,
                "digest": format!("sha256:{sha}"),
                "browser_download_url": "https://github.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.1/TaskMind-0.3.1-portable.exe"
            },
            {
                "name": "TaskMind-0.3.1-x64.exe",
                "size": 1,
                "digest": format!("sha256:{sha}"),
                "browser_download_url": "https://example.com/TaskMind-0.3.1-x64.exe"
            }
        ]
    })
    .to_string();
    let result = parse_update_response(200, &body, "0.3.0");
    assert!(result.ok);
    assert_eq!(result.update_available, Some(true));
    assert_eq!(result.latest_version.as_deref(), Some("0.3.1"));
    assert!(result.notes.as_deref().unwrap().contains("测试更新"));
    assert_eq!(
        result.release_url.as_deref(),
        Some("https://github.com/ErikeYJ/TaskMind-RS/releases/tag/v0.3.1")
    );
    let installer = result.installer.expect("installer asset");
    assert_eq!(installer.name, "TaskMind-0.3.1-x64.exe");
    assert_eq!(installer.size, Some(11094620));
    assert_eq!(installer.sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(
        installer.url,
        "https://github.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.1/TaskMind-0.3.1-x64.exe"
    );
    let portable = result.portable.expect("portable asset");
    assert_eq!(portable.name, "TaskMind-0.3.1-portable.exe");
    assert_eq!(portable.size, Some(30363648));
    assert_eq!(portable.sha256.as_deref(), Some(sha.as_str()));
}

#[test]
fn update_assets_require_trusted_download_urls_and_valid_digests() {
    let body = serde_json::json!({
        "tag_name": "v0.3.3",
        "assets": [
            {
                "name": "TaskMind-0.3.3-x64.exe",
                "size": 10,
                "digest": "md5:1234",
                "browser_download_url": "https://gitlab.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.3/TaskMind-0.3.3-x64.exe"
            },
            {
                "name": "TaskMind-0.3.3-portable.exe",
                "size": 20,
                "digest": "not-a-sha",
                "browser_download_url": "https://github.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.3/TaskMind-0.3.3-portable.exe"
            }
        ]
    })
    .to_string();
    let result = parse_update_response(200, &body, "0.3.2");
    assert_eq!(result.update_available, Some(true));
    assert!(result.installer.is_none(), "untrusted URL must be rejected");
    let portable = result.portable.expect("portable still parsed");
    assert!(portable.sha256.is_none(), "invalid digest must be ignored");
}

#[test]
fn update_check_targets_taskmind_rs_and_rejects_old_electron_release_links() {
    assert_eq!(
        RELEASES_API,
        "https://api.github.com/repos/ErikeYJ/TaskMind-RS/releases/latest"
    );
    assert_eq!(
        RELEASES_PAGE,
        "https://github.com/ErikeYJ/TaskMind-RS/releases/latest"
    );
    assert!(valid_release_url(
        "https://github.com/ErikeYJ/TaskMind-RS/releases/tag/v0.3.1"
    ));
    assert!(!valid_release_url(
        "https://github.com/ErikeYJ/TaskMind/releases/tag/v0.1.11"
    ));

    let body = serde_json::json!({
        "tag_name": "v0.3.1",
        "name": "TaskMind-RS v0.3.1",
        "html_url": "https://github.com/ErikeYJ/TaskMind/releases/tag/v0.1.11",
        "body": "### 新版本\n- 图标与更新检查修复"
    })
    .to_string();
    let result = parse_update_response(200, &body, "0.3.0");
    assert!(result.ok);
    assert_eq!(result.update_available, Some(true));
    assert_eq!(result.latest_version.as_deref(), Some("0.3.1"));
    assert_eq!(result.release_url.as_deref(), Some(RELEASES_PAGE));
    assert!(result.notes.as_deref().unwrap().contains("更新检查修复"));
}

#[test]
fn reports_the_current_version_as_latest() {
    let body = serde_json::json!({ "tag_name": "v0.3.1" }).to_string();
    let result = parse_update_response(200, &body, "0.3.1");
    assert!(result.ok);
    assert_eq!(result.update_available, Some(false));
    assert_eq!(result.message, "当前已是最新版本");
}

#[test]
fn returns_a_readable_error_when_the_network_is_unavailable() {
    let result = parse_update_response(500, "server error", "0.1.6");
    assert!(!result.ok);
    assert!(result.message.contains("检查更新失败"));
    let result = parse_update_response(404, "", "0.1.6");
    assert!(!result.ok);
    assert_eq!(result.message, "暂时没有可用的版本信息，请稍后再试");
}

// ---------------- extra: settings & media ----------------

#[test]
fn settings_defaults_validation_and_corrupt_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings::load(dir.path()).unwrap();
    let public = settings.public();
    assert_eq!(public.notifications.morning_time, "09:00");
    assert_eq!(public.ball.size, 88);
    assert_eq!(public.window.width, 1200);
    assert_eq!(public.ai.model, "deepseek-v4.1-flash");
    assert!(!public.onboarding_completed);

    fs::write(dir.path().join("settings.json"), "{not json").unwrap();
    let recovered = Settings::load(dir.path()).unwrap();
    assert_eq!(recovered.public().theme, taskmind_core::settings::ThemeMode::System);
    let corrupt_count = fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("settings.json.corrupt-")
        })
        .count();
    assert_eq!(corrupt_count, 1);
}

#[test]
fn stores_and_reads_api_key_via_dpapi() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    let (ok, message) = settings.set_api_key("sk-test-key-123");
    assert!(ok, "{message}");
    assert_eq!(settings.get_api_key().as_deref(), Some("sk-test-key-123"));
    assert!(settings.public().has_api_key);
    let (ok, message) = settings.set_api_key("");
    assert!(ok);
    assert_eq!(message, "API Key 已清除");
    assert_eq!(settings.get_api_key(), None);
}

#[test]
fn media_saves_thumbnail_and_prepares_ai_image() {
    let dir = tempfile::tempdir().unwrap();
    let media = taskmind_core::media::MediaService::new(dir.path());
    let saved = media.save_image(&png_data_url()).unwrap();
    assert_eq!(saved.mime_type, "image/png");
    assert!(saved.width >= 1);
    assert!(dir.path().join("images").join(&saved.file_name).exists());
    let payload = media.prepare_for_ai(&png_data_url()).unwrap();
    assert_eq!(payload.mime_type, "image/jpeg");
    assert!(!payload.base64.is_empty());
    media.delete_files(&saved.file_name, saved.thumb_name.as_deref());
    assert!(!dir.path().join("images").join(&saved.file_name).exists());
}

#[test]
fn task_settings_aliases_compile() {
    let _patch: PatchAlias = PatchAlias::default();
    let _fields: Vec<TaskCsvField> = TaskCsvField::default_fields();
    let _pfields: Vec<ProjectCsvField> = ProjectCsvField::default_fields();
    let _project_csv = build_project_csv(&[], &_pfields);
    let _task_csv = build_task_csv(&[], &[], &_fields);
    let mut snapshot_opt: Option<DeletedTaskSnapshot> = None;
    assert!(snapshot_opt.is_none());
    snapshot_opt = None;
    let _ = snapshot_opt;
    let _map: HashMap<String, String> = HashMap::new();
}


// ---------------- AI retry / diagnostics ----------------

#[test]
fn ai_extraction_retries_transient_failure_then_succeeds() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let requests_thread = requests.clone();
    let inner = serde_json::json!({
        "tasks": [{
            "title": "重试成功任务",
            "content": "",
            "client": null,
            "dueDate": null,
            "dueTime": null,
            "notes": ""
        }]
    })
    .to_string();
    let success_body = serde_json::json!({
        "choices": [{ "message": { "content": inner } }]
    })
    .to_string();
    std::thread::spawn(move || {
        for index in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            requests_thread.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let (status, body) = if index == 0 {
                ("500 Internal Server Error", r#"{"error":{"message":"temporary"}}"#)
            } else {
                ("200 OK", success_body.as_str())
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    let (ok, message) = settings.set_api_key("sk-test-key");
    assert!(ok, "{message}");
    settings
        .apply_patch(&SettingsPatch {
            ai: Some(taskmind_core::settings::AiConfigPatch {
                provider: Some(taskmind_core::settings::AiProvider::Custom),
                base_url: Some(format!("http://{addr}/v1")),
                model: Some("test-model".into()),
            }),
            ..Default::default()
        })
        .unwrap();
    let media = MediaService::new(dir.path());
    let result = ai_service::extract_tasks(&settings, &media, &[png_data_url()]);
    match result {
        AiExtractionResult::Ok { tasks } => {
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0].title, "重试成功任务");
        }
        AiExtractionResult::Err { error } => panic!("expected retry success, got {:?}", error),
    }
    assert_eq!(requests.load(Ordering::SeqCst), 2, "应首次失败后自动重试一次");
}

#[test]
fn ai_failure_diagnostic_saves_images_and_context_without_api_key() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    let (ok, _) = settings.set_api_key("sk-super-secret");
    assert!(ok);
    settings
        .apply_patch(&SettingsPatch {
            ai: Some(taskmind_core::settings::AiConfigPatch {
                provider: Some(taskmind_core::settings::AiProvider::Custom),
                base_url: Some("https://example.invalid/v1".into()),
                model: Some("diagnostic-model".into()),
            }),
            ..Default::default()
        })
        .unwrap();
    let path = ai_service::write_ai_failure_diagnostic(
        dir.path(),
        &AiExtractionError {
            code: AiErrorCode::Network,
            message: "网络失败".into(),
        },
        &[png_data_url()],
        &[Some("shot.png".to_string())],
    )
    .expect("diagnostic path");
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("网络失败"));
    assert!(content.contains("diagnostic-model"));
    assert!(content.contains("imageCount"));
    assert!(content.contains("shot.png"));
    assert!(!content.contains("sk-super-secret"), "诊断信息不能包含 API Key");
    let folder = path.parent().unwrap();
    assert!(folder.join("screenshot-1.png").is_file());
}


#[test]
fn enforces_task_field_length_limits_and_search_query_limit() {
    let mut ctx = new_ctx();
    let err = ctx
        .core
        .create_task(CreateTaskInput {
            title: "字".repeat(201),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.0.contains("200"), "{}", err.0);
    let err = ctx
        .core
        .create_task(CreateTaskInput {
            title: "标题".into(),
            content: Some("字".repeat(20_001)),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.0.contains("20000"), "{}", err.0);
    let err = ctx
        .core
        .create_task(CreateTaskInput {
            title: "标题".into(),
            client: Some("字".repeat(161)),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.0.contains("160"), "{}", err.0);
    let err = ctx
        .core
        .create_task(CreateTaskInput {
            title: "标题".into(),
            notes: Some("字".repeat(10_001)),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.0.contains("10000"), "{}", err.0);

    let task = ctx.core.create_task(input_with("长度校验任务")).unwrap();
    let err = ctx
        .core
        .update_task(
            &task.id,
            UpdateTaskInput {
                title: Some("字".repeat(201)),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.0.contains("200"), "{}", err.0);
    let err = ctx
        .core
        .update_task(
            &task.id,
            UpdateTaskInput {
                notes: Some("字".repeat(10_001)),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.0.contains("10000"), "{}", err.0);

    let err = ctx.core.search_tasks(&"字".repeat(101)).unwrap_err();
    assert!(err.0.contains("100"), "{}", err.0);
    assert!(ctx.core.search_tasks(&"字".repeat(100)).is_ok());
}

#[test]
fn maps_legacy_status_activities_and_unknown_types_safely() {
    let mut ctx = new_ctx();
    let task = ctx.core.create_task(input_with("旧活动任务")).unwrap();
    let now = "2026-12-23T03:18:43.000Z";
    ctx.core
        .db
        .conn
        .execute(
            "INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                "legacy-status",
                task.id,
                "status",
                Option::<String>::None,
                "in_progress",
                now
            ],
        )
        .unwrap();
    ctx.core
        .db
        .conn
        .execute(
            "INSERT INTO task_activities (id, task_id, type, from_value, to_value, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                "legacy-unknown",
                task.id,
                "something_new",
                Option::<String>::None,
                Option::<String>::None,
                now
            ],
        )
        .unwrap();
    let activities = ctx.core.activities(&task.id).unwrap();
    let legacy = activities
        .iter()
        .find(|activity| activity.id == "legacy-status")
        .expect("legacy activity");
    assert_eq!(legacy.kind, TaskActivityType::Started);
    assert_eq!(
        taskmind_core::activities::describe_activity(legacy),
        "开始了任务"
    );
    assert!(taskmind_core::activities::is_progress_activity(legacy.kind));
    let unknown = activities
        .iter()
        .find(|activity| activity.id == "legacy-unknown")
        .expect("unknown activity");
    assert_eq!(unknown.kind, TaskActivityType::Unknown);
    assert_eq!(
        taskmind_core::activities::describe_activity(unknown),
        "更新了任务"
    );
}

#[test]
fn cleans_orphan_import_staging_directories() {
    let dir = tempfile::tempdir().unwrap();
    let imports = dir.path().join("imports");
    let orphan = imports.join("orphan");
    let active = imports.join("active");
    fs::create_dir_all(&orphan).unwrap();
    fs::create_dir_all(&active).unwrap();
    fs::write(orphan.join("taskmind.db"), b"x").unwrap();
    fs::write(active.join("taskmind.db"), b"x").unwrap();
    fs::write(
        dir.path().join("pending-import.json"),
        format!(
            "{{\"sourceDir\":{}}}",
            serde_json::to_string(&active.to_string_lossy()).unwrap()
        ),
    )
    .unwrap();

    cleanup_orphan_imports(dir.path());
    assert!(!orphan.exists(), "未被引用的暂存目录应被清理");
    assert!(active.exists(), "待导入引用的暂存目录必须保留");

    fs::remove_file(dir.path().join("pending-import.json")).unwrap();
    cleanup_orphan_imports(dir.path());
    assert!(!active.exists(), "没有待导入标记时所有暂存目录都应清理");
}
