use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Duration as ChronoDuration;
use eframe::egui::{
    self, Align, Align2, Color32, Context, Frame, Id, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use taskmind_core::constants::{
    APP_VERSION, MAX_SCREENSHOTS_PER_TASK, MAX_SEARCH_QUERY_CHARS, MAX_TASK_CLIENT_CHARS,
    MAX_TASK_CONTENT_CHARS, MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS, PROJECT_COLORS,
    UNDO_TIMEOUT_MS, UNASSIGNED_PROJECT_FILTER,
};
use taskmind_core::activities::describe_activity;
use taskmind_core::backup::{
    apply_pending_import, cleanup_orphan_imports, create_pre_migration_backup_if_needed,
};
use taskmind_core::core::Core;
use taskmind_core::media::MediaService;
use taskmind_core::reminder::ReminderEngine;
use taskmind_core::date::{
    format_due_label, format_short_date_time, format_timestamp, get_today_string,
    is_valid_date_string, is_valid_time_string, now_local, DueTone,
};
use taskmind_core::models::{
    CreateProjectInput, CreateTaskInput, Project, RepeatRule, ScreenshotMeta, SnoozeOption,
    Task, TaskAction, TaskActivity, TaskCounts, TaskStatus, TaskView, UpdateProjectInput,
    UpdateTaskInput,
};
use taskmind_core::settings::Settings;
use taskmind_core::status::{can_perform_action, default_view_for_task, sort_tasks_for_display};

use crate::theme;
use crate::ui_kit::{self, ButtonSize, ButtonVariant, Icon};
use crate::add_task::{
    draw_inline_project_form, AddDialog, AddDialogAction, InlineProjectAction, InlineProjectState,
};
use crate::export_ui::{ExportAction, ExportUi};
use crate::media::{self, ImageCache, IntakeOutcome, IntakeTarget};
use crate::screenshots::{self, DeleteConfirmOutcome, LightboxOutcome, LightboxState};
use crate::ball;
use crate::settings_ui::{OnboardingOutcome, OnboardingUi, SettingsUi};
use crate::weekly_ui::{WeeklyAction, WeeklyUi};
use crate::{BallState, Shared};


// ---------------- 配色（沿用旧版浅色主题） ----------------


pub fn install_style(ctx: &Context) {
    // 窗口标题栏深浅色由 main.rs 直接通过 DWM 属性控制，关闭 egui-winit 自带的
    // SetTheme 同步，避免它在随后重置深色标题栏状态。
    ctx.options_mut(|options| options.sync_window_theme = false);
    crate::setup_cjk_fonts(ctx);
    theme::apply_style(ctx, taskmind_core::settings::ThemeMode::Light);
}

fn parse_color(hex: &str) -> Color32 {
    let value = hex.trim().trim_start_matches('#');
    if value.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&value[0..2], 16),
            u8::from_str_radix(&value[2..4], 16),
            u8::from_str_radix(&value[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    theme::primary()
}


fn status_badge_colors(status: TaskStatus) -> (Color32, Color32) {
    let tone = theme::tone(status_tone(status));
    (tone.fg, tone.bg)
}


fn badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.5)
                    .family(ui_kit::medium_family())
                    .color(fg),
            );
        });
}

fn status_tone(status: TaskStatus) -> theme::Tone {
    match status {
        TaskStatus::Todo => theme::Tone::Neutral,
        TaskStatus::InProgress => theme::Tone::Progress,
        TaskStatus::Suspended => theme::Tone::Plum,
        TaskStatus::Done => theme::Tone::Success,
    }
}

fn highlighted_layout_job(
    text: &str,
    query: &str,
    font_id: egui::FontId,
    color: Color32,
    max_width: f32,
    max_rows: usize,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = true;
    let base = egui::TextFormat {
        font_id: font_id.clone(),
        color,
        ..Default::default()
    };
    let needle = query.trim().to_lowercase();
    if needle.is_empty() || text.is_empty() {
        job.append(text, 0.0, base);
        return job;
    }
    let mut lower = String::with_capacity(text.len());
    let mut map: Vec<(usize, usize)> = Vec::new();
    for (original_index, ch) in text.char_indices() {
        map.push((lower.len(), original_index));
        for lowered in ch.to_lowercase() {
            lower.push(lowered);
        }
    }
    map.push((lower.len(), text.len()));
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (start, _) in lower.match_indices(&needle) {
        let end = start + needle.len();
        let original_start = map
            .iter()
            .rev()
            .find(|(lower_index, _)| *lower_index <= start)
            .map(|(_, original)| *original)
            .unwrap_or(0);
        let original_end = map
            .iter()
            .find(|(lower_index, _)| *lower_index >= end)
            .map(|(_, original)| *original)
            .unwrap_or(text.len());
        if original_start < original_end
            && ranges
                .last()
                .is_none_or(|(_, last_end)| original_start >= *last_end)
        {
            ranges.push((original_start, original_end));
        }
    }
    let highlight = egui::TextFormat {
        font_id,
        color: theme::primary(),
        ..Default::default()
    };
    let mut cursor = 0;
    for (start, end) in ranges {
        if start > cursor {
            job.append(&text[cursor..start], 0.0, base.clone());
        }
        job.append(&text[start..end], 0.0, highlight.clone());
        cursor = end;
    }
    if cursor < text.len() {
        job.append(&text[cursor..], 0.0, base);
    }
    job
}

fn search_snippet(text: &str) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&compact, 90)
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= limit {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(limit).collect();
        out.push('…');
        out
    }
}

fn actions_for(status: TaskStatus) -> &'static [(TaskAction, bool)] {
    match status {
        TaskStatus::Todo => &[
            (TaskAction::Start, true),
            (TaskAction::Suspend, false),
            (TaskAction::Complete, false),
        ],
        TaskStatus::InProgress => &[(TaskAction::Complete, true), (TaskAction::Suspend, false)],
        TaskStatus::Suspended => &[(TaskAction::Resume, true), (TaskAction::Complete, false)],
        TaskStatus::Done => &[(TaskAction::Restore, true)],
    }
}

fn modal_frame() -> Frame {
    Frame::new()
        .fill(theme::surface())
        .corner_radius(20.0)
        .shadow(crate::ui_kit::shadow_strong())
        .inner_margin(Margin::same(24))
        .stroke(Stroke::new(1.0, theme::border()))
}

pub(crate) fn project_dropdown_label(project: &Project) -> String {
    if project.archived_at.is_some() {
        format!("{}（已归档）", project.name)
    } else {
        project.name.clone()
    }
}

fn draw_ai_banner(ui: &mut Ui) -> bool {
    let mut open_settings = false;
    Frame::new()
        .fill(theme::warning_soft())
        .stroke(Stroke::new(1.0, theme::warning_border()))
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                ui_kit::paint_icon(ui.painter(), Icon::Sparkles, rect, theme::warning(), 1.3);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui_kit::button(
                        ui,
                        "去设置",
                        None,
                        ButtonVariant::Secondary,
                        ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        open_settings = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "AI 识别还没配置。你仍然可以手动添加任务和截图；配置 Key 后，Ctrl+V 粘贴截图就能自动填写。",
                                )
                                .size(12.0)
                                .color(theme::warning()),
                            )
                            .wrap(),
                        );
                    });
                });
            });
        });
    open_settings
}

// ---------------- 表单 / 事件状态 ----------------

#[derive(Clone, Copy, PartialEq)]
enum ToastTone {
    Success,
    Error,
    Info,
}

struct ToastMsg {
    text: String,
    tone: ToastTone,
    until: Instant,
    show_undo: bool,
}

struct TaskForm {
    id: Option<String>,
    title: String,
    content: String,
    client: String,
    notes: String,
    project_id: Option<String>,
    due_date: String,
    due_time: String,
    repeat: Option<RepeatRule>,
    error: String,
    focus_title: bool,
    inline_project: InlineProjectState,
}

struct ProjectForm {
    id: Option<String>,
    name: String,
    color: String,
    pinned: bool,
    archived: bool,
    archived_initial: bool,
    error: String,
    focus_name: bool,
}

enum CardEvent {
    Open,
    ToggleSelect,
    RangeSelect,
    Action(TaskAction),
}

enum ChecklistOp {
    Add(String),
    Toggle(String, bool),
    Delete(String),
    Rename(String, String),
    Move(String, &'static str),
}

pub struct MainUi {
    core: Core,
    data_dir: PathBuf,
    media: MediaService,
    view: TaskView,
    project_filter: Option<String>,
    tasks: Vec<Task>,
    counts: TaskCounts,
    projects: Vec<Project>,
    archived_projects: Vec<Project>,
    show_archived: bool,
    last_day: String,

    task_form: Option<TaskForm>,
    add_dialog: Option<AddDialog>,
    project_form: Option<ProjectForm>,
    detail_id: Option<String>,
    detail_task: Option<Task>,
    detail_activities: Vec<TaskActivity>,
    detail_scroll_to_top: bool,
    detail_checklist_input: String,
    detail_checklist_editing: Option<String>,
    detail_checklist_edit_title: String,
    image_cache: ImageCache,
    lightbox: Option<LightboxState>,
    confirm_delete_screenshot: Option<ScreenshotMeta>,
    batch_delete_confirm: Option<Vec<String>>,
    project_delete_confirm: Option<String>,
    checklist_complete_prompt: Option<String>,
    search_open: bool,
    intake_tx: Sender<IntakeOutcome>,
    intake_rx: Receiver<IntakeOutcome>,
    search_query: String,
    search_results: Vec<Task>,
    search_selected: usize,
    search_hovered: Option<String>,
    focus_search: bool,

    selection_mode: bool,
    selected: HashSet<String>,
    selection_anchor: Option<String>,
    logo_tex: Option<egui::TextureHandle>,

    toast_msg: Option<ToastMsg>,
    undo_tokens: Vec<String>,
    undo_until: Option<Instant>,

    shared: Arc<Shared>,
    ball: Arc<Mutex<BallState>>,
    ball_dirty: bool,
    hide_requested: bool,
    applied_theme: Option<taskmind_core::settings::ThemeMode>,
    applied_system_dark: Option<bool>,
    weekly: WeeklyUi,
    export: ExportUi,
    settings: SettingsUi,
    onboarding: OnboardingUi,
    reminder_engine: ReminderEngine,
    last_reminder_tick: Option<Instant>,
    last_window_state: Option<(i64, i64, i64, i64)>,
    last_window_save: Option<Instant>,
}

impl MainUi {
    pub fn new(shared: Arc<Shared>, ball: Arc<Mutex<BallState>>) -> Self {
        Self::new_with_data_dir(resolve_data_dir(), shared, ball)
    }

    pub fn new_with_data_dir(
        data_dir: PathBuf,
        shared: Arc<Shared>,
        ball: Arc<Mutex<BallState>>,
    ) -> Self {
        let mut startup_notices: Vec<(String, bool)> = Vec::new();
        let pending_import = apply_pending_import(&data_dir);
        cleanup_orphan_imports(&data_dir);
        if pending_import.applied {
            startup_notices.push(("已导入备份数据".to_string(), false));
        }
        if let Some(error) = pending_import.error {
            startup_notices.push((format!("导入备份失败：{error}"), true));
        }
        if let Ok(settings_for_backup) = Settings::load(&data_dir) {
            let db_path = data_dir.join("taskmind.db");
            if let Ok(Some(path)) = create_pre_migration_backup_if_needed(&settings_for_backup, &db_path)
            {
                startup_notices.push((
                    format!("迁移前备份已创建：{}", path.display()),
                    false,
                ));
            }
        }
        let mut startup_error = None;
        let core = match Core::open(&data_dir) {
            Ok(core) => core,
            Err(error) => {
                startup_error = Some(format!("打开数据目录失败（{}）：{}", data_dir.display(), error.0));
                Core::open_in_memory(&data_dir).expect("open in-memory core")
            }
        };
        let initial_ball = core.settings.public().ball;
        if let Ok(mut ball_state) = ball.lock() {
            ball_state.apply_settings(&initial_ball);
        }
        // 开机自启偏好可能来自旧版共享设置或备份导入：启动时按当前 exe 路径同步 Run 项。
        if core.settings.public().autostart {
            if let Err(error) = crate::autostart::set_enabled(true) {
                startup_notices.push((format!("同步开机自启失败：{error}"), true));
            }
        }
        let (intake_tx, intake_rx) = mpsc::channel();
        let media = MediaService::new(&data_dir);
        let mut ui = Self {
            core,
            data_dir,
            media,
            view: TaskView::Today,
            project_filter: None,
            tasks: Vec::new(),
            counts: TaskCounts::default(),
            projects: Vec::new(),
            archived_projects: Vec::new(),
            show_archived: false,
            last_day: String::new(),
            task_form: None,
            add_dialog: None,
            project_form: None,
            detail_id: None,
            detail_task: None,
            detail_activities: Vec::new(),
            detail_scroll_to_top: false,
            detail_checklist_input: String::new(),
            detail_checklist_editing: None,
            detail_checklist_edit_title: String::new(),
            image_cache: ImageCache::default(),
            lightbox: None,
            confirm_delete_screenshot: None,
            batch_delete_confirm: None,
            project_delete_confirm: None,
            checklist_complete_prompt: None,
            intake_tx,
            intake_rx,
            search_open: false,
            search_query: String::new(),
            search_results: Vec::new(),
            search_selected: 0,
            search_hovered: None,
            focus_search: false,
            selection_mode: false,
            selected: HashSet::new(),
            selection_anchor: None,
            logo_tex: None,
            toast_msg: None,
            undo_tokens: Vec::new(),
            undo_until: None,
            shared,
            ball,
            ball_dirty: false,
            hide_requested: false,
            applied_theme: None,
            applied_system_dark: None,
            weekly: WeeklyUi::default(),
            export: ExportUi::default(),
            settings: SettingsUi::default(),
            onboarding: OnboardingUi::default(),
            reminder_engine: ReminderEngine::new(now_local()),
            last_reminder_tick: None,
            last_window_state: None,
            last_window_save: None,
        };
        ui.last_day = get_today_string(now_local());
        ui.refresh();
        if let Some(message) = startup_error {
            ui.toast(message, ToastTone::Error);
        }
        for (message, is_error) in startup_notices {
            ui.toast(
                message,
                if is_error {
                    ToastTone::Error
                } else {
                    ToastTone::Info
                },
            );
        }
        ui
    }

    pub fn set_ball_visible(&mut self, visible: bool) {
        let _ = self.core.settings.set_ball_visible(visible);
        let ball_settings = self.core.settings.public().ball;
        if let Ok(mut ball) = self.ball.lock() {
            ball.apply_settings(&ball_settings);
        }
    }

    fn sync_ball_persistence(&mut self) {
        let persist = self
            .ball
            .lock()
            .ok()
            .and_then(|mut ball| ball.take_persist());
        if let Some(persist) = persist {
            let _ = self
                .core
                .settings
                .update_ball_state(persist.x, persist.y, persist.dock);
        }
    }

    pub fn tick_reminders(&mut self, ctx: &Context) {
        if let Some(last) = self.last_reminder_tick {
            let elapsed = last.elapsed();
            let interval = Duration::from_secs(30);
            if elapsed < interval {
                ctx.request_repaint_after(interval.saturating_sub(elapsed));
                return;
            }
        }
        self.last_reminder_tick = Some(Instant::now());
        ctx.request_repaint_after(Duration::from_secs(30));
        self.core.maybe_run_daily_backup();
        let settings = self.core.settings.public();
        match self
            .reminder_engine
            .tick(&self.core.db, &settings, now_local())
        {
            Ok(result) => {
                if result.day_changed.is_some() {
                    self.refresh();
                }
                for notification in result.notifications {
                    crate::send_reminder_notification(
                        ctx.clone(),
                        self.shared.clone(),
                        notification.title,
                        notification.body,
                        notification.task_id,
                    );
                }
            }
            Err(_) => {}
        }
    }

    pub fn open_add_task(&mut self) {
        if self.core.settings.public().onboarding_completed {
            self.open_add_form();
        }
    }

    pub fn open_settings(&mut self) {
        if self.core.settings.public().onboarding_completed {
            self.settings.open_from(&self.core.settings.public());
        }
    }

    pub fn toggle_autostart(&mut self) -> Result<bool, String> {
        let next = !self.core.settings.public().autostart;
        crate::autostart::set_enabled(next)?;
        let patch = taskmind_core::settings::SettingsPatch {
            autostart: Some(next),
            ..Default::default()
        };
        self.core
            .settings
            .apply_patch(&patch)
            .map_err(|error| error.0)?;
        Ok(next)
    }

    pub fn observe_window_state(&mut self, ctx: &Context) {
        let (inner_rect, outer_rect) = ctx.input(|i| {
            (
                i.viewport().inner_rect,
                i.viewport().outer_rect,
            )
        });
        let Some(outer_rect) = outer_rect else {
            return;
        };
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            return;
        }
        let size_rect = inner_rect.unwrap_or(outer_rect);
        let width = size_rect.width().round() as i64;
        let height = size_rect.height().round() as i64;
        if width < 800 || height < 600 {
            return;
        }
        let state = (
            width,
            height,
            outer_rect.min.x.round() as i64,
            outer_rect.min.y.round() as i64,
        );
        if self.last_window_state == Some(state) {
            return;
        }
        if self
            .last_window_save
            .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        if self
            .core
            .settings
            .update_window_state(state.0, state.1, state.2, state.3)
            .is_ok()
        {
            self.last_window_state = Some(state);
            self.last_window_save = Some(Instant::now());
        }
    }

    fn apply_notice(&mut self, notice: Option<(String, bool)>) {
        if let Some((message, is_error)) = notice {
            self.toast(
                message,
                if is_error {
                    ToastTone::Error
                } else {
                    ToastTone::Success
                },
            );
        }
    }

    pub fn open_task_external(&mut self, id: &str) {
        self.open_task(id);
    }

    pub fn push_toast(&mut self, text: String, error: bool) {
        self.toast(text, if error { ToastTone::Error } else { ToastTone::Info });
    }

    pub fn take_hide_request(&mut self) -> bool {
        let requested = self.hide_requested;
        self.hide_requested = false;
        requested
    }

    fn toast(&mut self, text: impl Into<String>, tone: ToastTone) {
        self.toast_msg = Some(ToastMsg {
            text: text.into(),
            tone,
            until: Instant::now() + Duration::from_millis(3000),
            show_undo: false,
        });
    }

    fn toast_with_undo(&mut self, text: impl Into<String>, tone: ToastTone) {
        self.toast_msg = Some(ToastMsg {
            text: text.into(),
            tone,
            until: Instant::now() + Duration::from_millis(UNDO_TIMEOUT_MS),
            show_undo: true,
        });
    }

    fn refresh(&mut self) {
        let today = get_today_string(now_local());
        self.last_day = today.clone();
        let filter = self.project_filter.clone();
        match self.core.counts(filter.as_deref()) {
            Ok(counts) => self.counts = counts,
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
        match self.core.list_tasks_with_today(self.view, filter.as_deref(), &today) {
            Ok(raw) => self.tasks = sort_tasks_for_display(&raw, self.view),
            Err(error) => {
                self.tasks.clear();
                self.toast(&error.0, ToastTone::Error);
            }
        }
        match self.core.list_projects(true) {
            Ok(all) => {
                let (active, archived): (Vec<Project>, Vec<Project>) =
                    all.into_iter().partition(|project| project.archived_at.is_none());
                self.projects = active;
                self.archived_projects = archived;
            }
            Err(error) => self.toast(&error.0, ToastTone::Error),
        }
        if let Some(filter) = &self.project_filter {
            if filter != UNASSIGNED_PROJECT_FILTER
                && !self.projects.iter().any(|project| &project.id == filter)
            {
                self.project_filter = None;
            }
        }
        self.selected
            .retain(|id| self.tasks.iter().any(|task| &task.id == id));
        if let Ok(top) = self.core.get_ball_top() {
            if let Ok(mut ball) = self.ball.lock() {
                ball.set_top_tasks(top);
            }
            self.ball_dirty = true;
        }
        if let Some(id) = self.detail_id.clone() {
            self.load_detail(&id);
        }
        if let Some(form) = self.task_form.as_mut() {
            if let Some(id) = form.id.clone() {
                if self.core.get_task(&id).ok().flatten().is_none() {
                    self.task_form = None;
                }
            }
        }
    }

    fn load_detail(&mut self, id: &str) {
        match self.core.get_task(id) {
            Ok(Some(task)) => {
                self.detail_task = Some(task);
                self.detail_activities = self.core.activities(id).unwrap_or_default();
            }
            Ok(None) => {
                self.detail_id = None;
                self.detail_task = None;
                self.detail_activities.clear();
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn open_task(&mut self, id: &str) {
        self.detail_id = Some(id.to_string());
        self.detail_scroll_to_top = true;
        self.detail_checklist_input.clear();
        self.detail_checklist_editing = None;
        self.detail_checklist_edit_title.clear();
        self.lightbox = None;
        self.confirm_delete_screenshot = None;
        self.image_cache.clear();
        match self.core.get_task(id) {
            Ok(Some(task)) => {
                self.detail_task = Some(task);
                self.detail_activities = self.core.activities(id).unwrap_or_default();
            }
            Ok(None) => {
                self.close_detail();
                self.toast("任务不存在", ToastTone::Error);
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn close_detail(&mut self) {
        self.detail_id = None;
        self.detail_task = None;
        self.detail_activities.clear();
        self.detail_checklist_input.clear();
        self.detail_checklist_editing = None;
        self.detail_checklist_edit_title.clear();
        self.lightbox = None;
        self.confirm_delete_screenshot = None;
        self.image_cache.clear();
    }

    fn clear_selection(&mut self) {
        self.selection_mode = false;
        self.selected.clear();
        self.selection_anchor = None;
    }

    fn open_add_form(&mut self) {
        let has_key = Settings::load(&self.data_dir)
            .map(|settings| settings.has_api_key())
            .unwrap_or(false);
        let project_id = self
            .project_filter
            .clone()
            .filter(|filter| filter != UNASSIGNED_PROJECT_FILTER);
        self.add_dialog = Some(AddDialog::new(project_id, has_key));
    }

    fn start_file_intake(&self, ctx: &Context, target: IntakeTarget, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = paths.into_iter().take(MAX_SCREENSHOTS_PER_TASK).collect();
        media::spawn_file_job(ctx.clone(), self.intake_tx.clone(), target, paths);
    }

    fn start_clipboard_intake(
        &self,
        ctx: &Context,
        target: IntakeTarget,
        bitmaps: Vec<egui::ColorImage>,
    ) {
        if bitmaps.is_empty() {
            return;
        }
        media::spawn_clipboard_job(ctx.clone(), self.intake_tx.clone(), target, bitmaps);
    }

    fn handle_intake(&mut self, ctx: &Context) {
        loop {
            match self.intake_rx.try_recv() {
                Ok(outcome) => self.apply_intake(ctx, outcome),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
    }

    fn apply_intake(&mut self, ctx: &Context, outcome: IntakeOutcome) {
        if !outcome.errors.is_empty() {
            let message = outcome.errors.join("; ");
            if outcome.target == IntakeTarget::AddDialog {
                if let Some(dialog) = self.add_dialog.as_mut() {
                    dialog.push_error(message.clone());
                }
            }
            self.toast(message, ToastTone::Error);
        }
        if outcome.images.is_empty() {
            return;
        }
        match outcome.target {
            IntakeTarget::AddDialog => {
                if self.add_dialog.is_none() {
                    if self.task_form.is_some()
                        || self.project_form.is_some()
                        || self.search_open
                    {
                        self.toast("请先关闭当前弹窗再添加截图", ToastTone::Error);
                        return;
                    }
                    self.open_add_form();
                }
                if let Some(dialog) = self.add_dialog.as_mut() {
                    dialog.push_images(ctx, &self.data_dir, outcome.images);
                }
            }
            IntakeTarget::Detail => {
                let Some(task_id) = self.detail_id.clone() else {
                    self.toast("请先打开任务详情再添加截图", ToastTone::Error);
                    return;
                };
                let mut added = 0usize;
                let mut errors = Vec::new();
                for image in outcome.images {
                    match self.core.add_screenshot(&task_id, &image.data_url) {
                        Ok(_) => added += 1,
                        Err(error) => errors.push(error.0),
                    }
                }
                if added > 0 {
                    self.refresh();
                    self.toast(format!("已添加 {added} 张截图"), ToastTone::Success);
                }
                if !errors.is_empty() {
                    self.toast(errors.join("; "), ToastTone::Error);
                }
            }
        }
    }

    fn open_edit_form(&mut self, task: &Task) {
        self.task_form = Some(TaskForm {
            id: Some(task.id.clone()),
            title: task.title.clone(),
            content: task.content.clone(),
            client: task.client.clone().unwrap_or_default(),
            notes: task.notes.clone(),
            project_id: task.project_id.clone(),
            due_date: task.due_date.clone().unwrap_or_default(),
            due_time: task.due_time.clone().unwrap_or_default(),
            repeat: task.repeat_rule,
            error: String::new(),
            focus_title: true,
            inline_project: InlineProjectState::default(),
        });
    }

    fn run_action(&mut self, id: &str, action: TaskAction) {
        match self.core.transition(id, action) {
            Ok(_) => {
                self.refresh();
                self.toast(format!("{}成功", action.label()), ToastTone::Success);
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn run_batch(&mut self, action: TaskAction) {
        let ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|task| self.selected.contains(&task.id))
            .map(|task| task.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        match self.core.batch_transition(&ids, action) {
            Ok(result) => {
                self.clear_selection();
                self.refresh();
                let suffix = if result.skipped > 0 {
                    format!("，跳过 {} 个", result.skipped)
                } else {
                    String::new()
                };
                self.toast(
                    format!("已{} {} 个任务{}", action.label(), result.updated, suffix),
                    ToastTone::Success,
                );
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn run_batch_project(&mut self, project_id: Option<String>) {
        let ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|task| self.selected.contains(&task.id))
            .map(|task| task.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let changed = self
            .tasks
            .iter()
            .filter(|task| {
                self.selected.contains(&task.id)
                    && task.project_id.as_deref() != project_id.as_deref()
            })
            .count();
        match self.core.batch_set_project(&ids, project_id.as_deref()) {
            Ok(_) => {
                self.clear_selection();
                self.refresh();
                if changed == 0 {
                    self.toast("所选任务已在目标项目中", ToastTone::Info);
                } else {
                    self.toast(
                        format!("已移动 {changed} 个任务"),
                        ToastTone::Success,
                    );
                }
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn delete_task(&mut self, id: &str) {
        match self.core.delete_task_undo(id) {
            Ok(result) => {
                if let Some(token) = result.undo_token {
                    self.undo_tokens = vec![token];
                    self.undo_until =
                        Some(Instant::now() + Duration::from_millis(UNDO_TIMEOUT_MS));
                }
                if self.detail_id.as_deref() == Some(id) {
                    self.close_detail();
                }
                self.selected.remove(id);
                self.refresh();
                self.toast_with_undo("任务已删除", ToastTone::Info);
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn batch_delete(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        match self.core.delete_tasks_undo(&ids) {
            Ok(result) => {
                if !result.undo_tokens.is_empty() {
                    self.undo_tokens = result.undo_tokens;
                    self.undo_until =
                        Some(Instant::now() + Duration::from_millis(UNDO_TIMEOUT_MS));
                }
                if let Some(detail) = &self.detail_id {
                    if ids.contains(detail) {
                        self.close_detail();
                    }
                }
                self.clear_selection();
                self.refresh();
                if result.deleted == 1 {
                    self.toast_with_undo("任务已删除", ToastTone::Info);
                } else {
                    self.toast_with_undo(
                        format!("已删除 {} 个任务", result.deleted),
                        ToastTone::Info,
                    );
                }
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn do_undo(&mut self) {
        let tokens = std::mem::take(&mut self.undo_tokens);
        self.undo_until = None;
        let mut any_ok = false;
        let mut last_message = String::from("撤销已过期");
        for token in tokens {
            let result = self.core.undo_restore(&token);
            any_ok |= result.ok;
            last_message = result.message;
        }
        self.refresh();
        self.toast(
            last_message,
            if any_ok { ToastTone::Success } else { ToastTone::Error },
        );
    }

    fn save_task_form(&mut self, form: &mut TaskForm) -> Result<(), String> {
        let title = form.title.trim().to_string();
        if title.is_empty() {
            return Err("请输入任务标题".to_string());
        }
        let due_date = form.due_date.trim().to_string();
        let due_time = form.due_time.trim().to_string();
        if !due_date.is_empty() && !is_valid_date_string(Some(&due_date)) {
            return Err("日期格式应为 YYYY-MM-DD".to_string());
        }
        if !due_time.is_empty() && !is_valid_time_string(Some(&due_time)) {
            return Err("时间格式应为 HH:MM".to_string());
        }
        if due_date.is_empty() && !due_time.is_empty() {
            return Err("填写截止时间前请先填写截止日期".to_string());
        }
        let client = Some(form.client.trim().to_string()).filter(|value| !value.is_empty());
        let notes = form.notes.trim().to_string();
        let content = form.content.trim().to_string();
        let result = if let Some(id) = form.id.clone() {
            let patch = UpdateTaskInput {
                title: Some(title),
                content: Some(content),
                client: Some(client),
                notes: Some(notes),
                project_id: Some(form.project_id.clone()),
                due_date: Some(if due_date.is_empty() {
                    None
                } else {
                    Some(due_date)
                }),
                due_time: Some(if due_time.is_empty() {
                    None
                } else {
                    Some(due_time)
                }),
                repeat_rule: Some(form.repeat),
            };
            self.core.update_task(&id, patch).map(|_| ())
        } else {
            let input = CreateTaskInput {
                title,
                content: Some(content),
                client,
                notes: Some(notes),
                project_id: form.project_id.clone(),
                due_date: if due_date.is_empty() {
                    None
                } else {
                    Some(due_date)
                },
                due_time: if due_time.is_empty() {
                    None
                } else {
                    Some(due_time)
                },
                repeat_rule: form.repeat,
                screenshots: Vec::new(),
            };
            self.core.create_task(input).map(|_| ())
        };
        match result {
            Ok(()) => {
                let editing = form.id.is_some();
                self.refresh();
                self.toast(
                    if editing { "任务已更新" } else { "任务已创建" },
                    ToastTone::Success,
                );
                Ok(())
            }
            Err(error) => Err(error.0),
        }
    }

    fn save_project_form(&mut self, form: &mut ProjectForm) -> Result<(), String> {
        let name = form.name.trim().to_string();
        if name.is_empty() {
            return Err("请输入项目名称".to_string());
        }
        if let Some(id) = form.id.clone() {
            self.core
                .update_project(
                    &id,
                    UpdateProjectInput {
                        name: Some(name),
                        color: Some(form.color.clone()),
                        pinned: Some(form.pinned),
                    },
                )
                .map_err(|e| e.0)?;
            if form.archived != form.archived_initial {
                self.core
                    .set_project_archived(&id, form.archived)
                    .map_err(|e| e.0)?;
            }
        } else {
            let created = self
                .core
                .create_project(CreateProjectInput {
                    name,
                    color: Some(form.color.clone()),
                })
                .map_err(|e| e.0)?;
            if form.pinned {
                let _ = self.core.update_project(
                    &created.id,
                    UpdateProjectInput {
                        pinned: Some(true),
                        ..Default::default()
                    },
                );
            }
        }
        self.refresh();
        self.toast("项目已保存", ToastTone::Success);
        Ok(())
    }

    fn delete_project(&mut self, id: &str) {
        match self.core.delete_project_undo(id) {
            Ok(result) => {
                if let Some(token) = result.undo_token {
                    self.undo_tokens = vec![token];
                    self.undo_until =
                        Some(Instant::now() + Duration::from_millis(UNDO_TIMEOUT_MS));
                }
                if self.project_filter.as_deref() == Some(id) {
                    self.project_filter = None;
                    self.view = TaskView::AllOpen;
                }
                self.refresh();
                self.toast_with_undo("项目已删除", ToastTone::Info);
            }
            Err(error) => self.toast(error.0, ToastTone::Error),
        }
    }

    fn project_by_id(&self, id: Option<&str>) -> Option<&Project> {
        let id = id?;
        self.projects
            .iter()
            .find(|project| project.id == id)
            .or_else(|| self.archived_projects.iter().find(|project| project.id == id))
    }

    // ---------------- 主界面 ----------------

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let theme_mode = self.core.settings.public().theme;
        let system_dark = ctx.system_theme() == Some(egui::Theme::Dark);
        if self.applied_theme != Some(theme_mode)
            || (theme_mode == taskmind_core::settings::ThemeMode::System
                && self.applied_system_dark != Some(system_dark))
        {
            theme::apply_style(&ctx, theme_mode);
            self.applied_theme = Some(theme_mode);
            self.applied_system_dark = Some(system_dark);
            ball::request_ball_repaint(&ctx);
        }
        let today = get_today_string(now_local());
        if today != self.last_day {
            self.refresh();
        }
        if self
            .undo_until
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.undo_tokens.clear();
            self.undo_until = None;
        }
        let _ = self.core.undo_purge_expired(Instant::now());
        self.handle_intake(&ctx);
        self.sync_ball_persistence();

        let onboarding_visible = !self.core.settings.public().onboarding_completed;
        // 全局图片输入：Ctrl+V 位图与拖入文件按当前上下文路由（添加对话框 / 任务详情 / 主界面新建）。
        let pasted_bitmaps: Vec<egui::ColorImage> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::PasteImage(image) => Some((**image).clone()),
                    _ => None,
                })
                .collect()
        });
        let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        if !pasted_bitmaps.is_empty() || !dropped_paths.is_empty() {
            let target = if self.add_dialog.is_some() {
                Some(IntakeTarget::AddDialog)
            } else if onboarding_visible
                || self.task_form.is_some()
                || self.project_form.is_some()
                || self.search_open
                || self.lightbox.is_some()
                || self.confirm_delete_screenshot.is_some()
                || self.weekly.open
                || self.export.open
                || self.settings.open
            {
                None
            } else if self.detail_id.is_some() {
                Some(IntakeTarget::Detail)
            } else {
                self.open_add_form();
                Some(IntakeTarget::AddDialog)
            };
            if let Some(target) = target {
                if !pasted_bitmaps.is_empty() {
                    self.start_clipboard_intake(&ctx, target, pasted_bitmaps);
                }
                if !dropped_paths.is_empty() {
                    self.start_file_intake(&ctx, target, dropped_paths);
                }
            }
        }

        let select_popup_open = ui_kit::take_select_popup_open(&ctx);
        let (ctrl_k, ctrl_n, esc) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::K) && i.modifiers.command,
                i.key_pressed(egui::Key::N) && i.modifiers.command,
                i.key_pressed(egui::Key::Escape),
            )
        });
        if ctrl_k && !onboarding_visible {
            self.search_open = !self.search_open;
            if self.search_open {
                self.search_query.clear();
                self.search_results.clear();
                self.search_selected = 0;
                self.search_hovered = None;
                self.focus_search = true;
            }
        }
        if esc && !onboarding_visible && !select_popup_open {
            if self.lightbox.is_some() {
                self.lightbox = None;
            } else if self.confirm_delete_screenshot.is_some() {
                self.confirm_delete_screenshot = None;
            } else if self.batch_delete_confirm.is_some() {
                self.batch_delete_confirm = None;
            } else if self.checklist_complete_prompt.is_some() {
                self.checklist_complete_prompt = None;
            } else if self.project_delete_confirm.is_some() {
                self.project_delete_confirm = None;
            } else if self.weekly.open {
                self.weekly.open = false;
            } else if self.export.open {
                self.export.open = false;
            } else if self.settings.open {
                if !self.settings.handle_escape() {
                    self.settings.open = false;
                }
            } else if self.search_open {
                self.search_open = false;
            } else if self.add_dialog.is_some() {
                self.add_dialog = None;
            } else if self.task_form.is_some() {
                self.task_form = None;
            } else if self.project_form.is_some() {
                self.project_form = None;
            } else if self.detail_id.is_some() {
                self.close_detail();
            }
        }
        if ctrl_n && !onboarding_visible && self.task_form.is_none() && self.add_dialog.is_none() {
            self.open_add_form();
        }

        egui::Panel::left("tm_sidebar")
            .exact_size(248.0)
            .resizable(false)
            .frame(Frame::new().fill(theme::surface_soft()))
            .show(ui, |ui| {
                self.sidebar(ui);
            });

        egui::Panel::top("tm_header")
            .resizable(false)
            .frame(Frame::new().fill(theme::bg()))
            .show(ui, |ui| {
                self.header(ui);
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::bg()))
            .show(ui, |ui| {
                self.main_area(ui);
            });

        self.show_detail_drawer(&ctx);

        self.show_add_dialog(&ctx);
        self.show_task_form(&ctx);
        self.show_project_form(&ctx);
        self.show_project_delete_confirm(&ctx);
        self.show_search(&ctx);
        self.show_screenshot_confirm(&ctx);
        self.show_batch_delete_confirm(&ctx);
        self.show_checklist_complete_prompt(&ctx);
        self.show_lightbox(&ctx);
        match self.weekly.show(&ctx, &self.core) {
            WeeklyAction::Notice(message, is_error) => {
                self.toast(
                    message,
                    if is_error {
                        ToastTone::Error
                    } else {
                        ToastTone::Success
                    },
                );
            }
            WeeklyAction::None => {}
        }
        match self
            .export
            .show(&ctx, &self.core, self.view, self.project_filter.as_deref())
        {
            ExportAction::Notice(message, is_error) => {
                self.toast(
                    message,
                    if is_error {
                        ToastTone::Error
                    } else {
                        ToastTone::Success
                    },
                );
            }
            ExportAction::None => {}
        }
        let settings_outcome = self.settings.show(&ctx, &mut self.core);
        if let Some(downloaded) = settings_outcome.install_update {
            match crate::updater::launch_install(&downloaded) {
                Ok(()) => {
                    self.settings.open = false;
                    self.toast("正在重启并安装更新", ToastTone::Success);
                    self.shared.push(crate::Action::Quit);
                    ctx.request_repaint();
                }
                Err(error) => self.toast(error, ToastTone::Error),
            }
        }
        if let Some(ball_settings) = settings_outcome.ball {
            if let Ok(mut ball) = self.ball.lock() {
                ball.apply_settings(&ball_settings);
            }
            ball::request_ball_repaint(&ctx);
            ctx.request_repaint();
        }
        if settings_outcome.reset_ball {
            ball::reset_ball_position(&self.ball, &ctx);
        }
        if settings_outcome.test_notification {
            let notification = taskmind_core::reminder::test_notification();
            crate::send_reminder_notification(
                ctx.clone(),
                self.shared.clone(),
                notification.title,
                notification.body,
                notification.task_id,
            );
        }
        self.apply_notice(settings_outcome.notice);
        self.sync_ball_persistence();
        if self.ball_dirty {
            self.ball_dirty = false;
            ball::request_ball_repaint(&ctx);
        }
        let onboarding_outcome = self.onboarding.show(&ctx, &mut self.core);
        if matches!(onboarding_outcome, OnboardingOutcome::Completed) {
            self.refresh();
            self.toast("设置完成，开始使用 TaskMind", ToastTone::Success);
        }
        self.show_toast(&ctx);
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn logo_texture(&mut self, ctx: &Context) -> egui::TextureHandle {
        if let Some(texture) = &self.logo_tex {
            return texture.clone();
        }
        const BYTES: &[u8] = include_bytes!("../../../resources/icon.png");
        let image = image::load_from_memory(BYTES)
            .expect("app icon")
            .to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let texture = ctx.load_texture("tm_app_logo", color_image, egui::TextureOptions::LINEAR);
        self.logo_tex = Some(texture.clone());
        texture
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().vline(
            full.right() - 0.5,
            full.y_range(),
            Stroke::new(1.0, theme::border()),
        );
        let has_key = self.core.settings.public().has_api_key;
        egui::Panel::bottom("tm_sidebar_footer")
            .exact_size(if has_key { 72.0 } else { 124.0 })
            .resizable(false)
            .frame(Frame::new().fill(theme::surface_soft()))
            .show(ui, |ui| {
                self.sidebar_footer(ui, has_key);
            });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            let logo = self.logo_texture(ui.ctx());
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.add(egui::Image::from_texture(&logo).fit_to_exact_size(Vec2::splat(40.0)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new("TaskMind")
                        .font(ui_kit::display(18.5))
                        .color(theme::fg()),
                );
                ui_kit::text(ui, "把客户的活接住", 11.5, false, theme::muted());
            });
        });
        ui.add_space(12.0);

        let projects = self.projects.clone();
        let archived = self.archived_projects.clone();
        let counts = self.counts;
        let current_view = self.view;
        let project_filter_snapshot = self.project_filter.clone();
        let show_archived_snapshot = self.show_archived;
        let projects_empty = projects.is_empty();

        let mut set_view: Option<TaskView> = None;
        let mut open_weekly = false;
        let mut pending_filter: Option<Option<String>> = None;
        let mut pending_unassigned = false;
        let mut pending_edit: Option<Option<Project>> = None;
        let mut pending_archived_edit: Option<Project> = None;
        let mut toggle_archived = false;

        ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt("tm_sidebar_scroll")
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
                        let width = ui.available_width();
                        for view in TaskView::ORDER {
                            let active =
                                project_filter_snapshot.is_none() && current_view == view;
                            let response = sidebar_nav_item(
                                ui,
                                width,
                                view.label(),
                                Some(counts.get(view)),
                                active,
                                Some(view_icon(view)),
                                None,
                                false,
                            );
                            if response.clicked() {
                                set_view = Some(view);
                            }
                        }
                        let response = sidebar_nav_item(
                            ui,
                            width,
                            "本周总结",
                            None,
                            false,
                            Some(Icon::ClipboardList),
                            None,
                            false,
                        );
                        if response.clicked() {
                            open_weekly = true;
                        }

                        ui.add_space(4.0);
                        ui_kit::hairline(ui, theme::border());
                        ui.add_space(16.0);

                        Frame::new()
                            .inner_margin(Margin {
                                left: 12,
                                right: 4,
                                top: 0,
                                bottom: 4,
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(
                                        RichText::new("项目")
                                            .font(ui_kit::medium(11.5))
                                            .color(theme::muted()),
                                    );
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if ui_kit::icon_button(
                                                ui,
                                                Icon::Plus,
                                                "新建项目",
                                                ButtonVariant::Ghost,
                                                ButtonSize::Xs,
                                            )
                                            .clicked()
                                            {
                                                pending_edit = Some(None);
                                            }
                                            if project_filter_snapshot.is_some() {
                                                if ui_kit::pill_button(
                                                    ui,
                                                    "全部",
                                                    None,
                                                    11.0,
                                                    22.0,
                                                    8.0,
                                                    theme::muted(),
                                                    theme::surface_soft(),
                                                    Some(theme::border()),
                                                    false,
                                                )
                                                .clicked()
                                                {
                                                    pending_filter = Some(None);
                                                }
                                            }
                                        },
                                    );
                                });
                            });

                        if projects_empty {
                            let width = ui.available_width();
                            let resp = dashed_project_button(ui, width);
                            if resp.clicked() {
                                pending_edit = Some(None);
                            }
                        }
                        for project in &projects {
                            let active = project_filter_snapshot.as_deref()
                                == Some(project.id.as_str());
                            let (clicked, edit_clicked) =
                                sidebar_project_row(ui, width, project, active, false);
                            if edit_clicked {
                                pending_edit = Some(Some(project.clone()));
                            } else if clicked {
                                pending_filter = Some(if active {
                                    None
                                } else {
                                    Some(project.id.clone())
                                });
                            }
                        }

                        let unassigned_active = project_filter_snapshot.as_deref()
                            == Some(UNASSIGNED_PROJECT_FILTER);
                        let resp = sidebar_nav_item(
                            ui,
                            width,
                            "未关联项目",
                            None,
                            unassigned_active,
                            Some(Icon::CircleDashed),
                            None,
                            false,
                        );
                        if resp.clicked() {
                            pending_unassigned = true;
                        }

                        if !archived.is_empty() {
                            let label = if show_archived_snapshot {
                                "收起已归档".to_string()
                            } else {
                                format!("已归档 {}", archived.len())
                            };
                            let resp = sidebar_archive_toggle(ui, width, &label);
                            if resp.clicked() {
                                toggle_archived = true;
                            }
                            if show_archived_snapshot {
                                for project in &archived {
                                    let (clicked, _) =
                                        sidebar_project_row(ui, width, project, false, true);
                                    if clicked {
                                        pending_archived_edit = Some(project.clone());
                                    }
                                }
                            }
                        }
                    });
            });

        if let Some(view) = set_view {
            self.project_filter = None;
            self.view = view;
            self.clear_selection();
            self.refresh();
        }
        if open_weekly {
            self.weekly.open();
        }
        if let Some(project) = pending_edit {
            self.project_form = Some(new_project_form(project.as_ref()));
        }
        if let Some(project) = pending_archived_edit {
            self.project_form = Some(new_project_form(Some(&project)));
        }
        if pending_unassigned {
            if project_filter_snapshot.as_deref() == Some(UNASSIGNED_PROJECT_FILTER) {
                self.project_filter = None;
            } else {
                self.project_filter = Some(UNASSIGNED_PROJECT_FILTER.to_string());
                self.view = TaskView::AllOpen;
            }
            self.clear_selection();
            self.refresh();
        }
        if let Some(filter) = pending_filter {
            self.project_filter = filter;
            if self.project_filter.is_some() {
                self.view = TaskView::AllOpen;
            }
            self.clear_selection();
            self.refresh();
        }
        if toggle_archived {
            self.show_archived = !self.show_archived;
        }
    }

    fn sidebar_footer(&mut self, ui: &mut Ui, has_key: bool) {
        let full = ui.max_rect();
        ui.painter().hline(
            full.x_range(),
            full.top() + 0.5,
            Stroke::new(1.0, theme::border()),
        );
        let mut open_settings = false;
        Frame::new()
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                let width = ui.available_width();
                if !has_key {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
                    let hovered = response.hovered();
                    ui.painter().rect_filled(
                        rect,
                        10.0,
                        if hovered {
                            theme::surface_hover()
                        } else {
                            theme::warning_soft()
                        },
                    );
                    ui.painter().rect_stroke(
                        rect,
                        10.0,
                        Stroke::new(1.0, theme::warning_border()),
                        StrokeKind::Inside,
                    );
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(rect.left() + 20.0, rect.center().y),
                        Vec2::splat(14.0),
                    );
                    ui_kit::paint_icon(
                        ui.painter(),
                        Icon::Sparkles,
                        icon_rect,
                        theme::warning(),
                        1.3,
                    );
                    let text = "AI 识别未配置，贴图后可手动填写";
                    let galley = ui_kit::truncate_galley(
                        ui,
                        text,
                        ui_kit::font(11.5),
                        theme::warning(),
                        (rect.width() - 44.0).max(40.0),
                        2,
                        Some(15.0),
                    );
                    ui.painter().galley(
                        Pos2::new(
                            rect.left() + 32.0,
                            rect.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        theme::warning(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::accesskit::Role::Button,
                            true,
                            "AI 识别未配置，贴图后可手动填写",
                        )
                    });
                    let response = response
                        .accessible_name("AI 识别未配置，贴图后可手动填写".to_string());
                    if response.clicked() {
                        open_settings = true;
                    }
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    ui.add_space(4.0);
                }
                let resp = sidebar_nav_item(
                    ui,
                    width,
                    "设置",
                    None,
                    false,
                    Some(Icon::Settings),
                    None,
                    false,
                );
                if resp.clicked() {
                    open_settings = true;
                }
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("TaskMind {}", APP_VERSION))
                            .font(ui_kit::mono(11.0))
                            .color(theme::faint()),
                    );
                });
            });
        if open_settings {
            self.settings.open_from(&self.core.settings.public());
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let filter = self.project_filter.clone();
        let project = filter
            .as_deref()
            .and_then(|id| {
                if id == UNASSIGNED_PROJECT_FILTER {
                    None
                } else {
                    self.project_by_id(Some(id))
                }
            })
            .cloned();
        let unassigned = filter.as_deref() == Some(UNASSIGNED_PROJECT_FILTER);
        let title = if unassigned {
            "未关联项目".to_string()
        } else if let Some(project) = &project {
            project.name.clone()
        } else {
            self.view.label().to_string()
        };
        let subtitle = if unassigned {
            format!("未关联项目 · {}", self.view.subtitle())
        } else if project.is_some() {
            format!("项目内 · {}", self.view.subtitle())
        } else {
            self.view.subtitle().to_string()
        };
        let count = self.counts.get(self.view);
        let has_key = self.core.settings.public().has_api_key;
        let mut add_clicked = false;
        let mut search_clicked = false;
        let mut export_clicked = false;
        let mut settings_clicked = false;
        let mut clear_filter = false;

        let frame = Frame::new()
            .fill(theme::bg())
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 24,
                bottom: 20,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if let Some(project) = &project {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                ui.painter().circle_filled(
                                    rect.center(),
                                    5.0,
                                    parse_color(&project.color),
                                );
                            } else if unassigned {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                ui_kit::paint_icon(
                                    ui.painter(),
                                    Icon::CircleDashed,
                                    rect,
                                    theme::muted(),
                                    1.5,
                                );
                            }
                            let reserve = 270.0
                                + if project.is_some() || unassigned { 100.0 } else { 0.0 }
                                + if !has_key { 110.0 } else { 0.0 };
                            let title_max_w = (ui.available_width() - reserve).max(120.0);
                            let title_galley = ui_kit::layout_job_single_or_wrapped(
                                ui,
                                &title,
                                ui_kit::display(26.0),
                                theme::fg(),
                                title_max_w,
                                1,
                                None,
                            );
                            ui.add(egui::Label::new(title_galley));
                            ui_kit::pill(
                                ui,
                                &count.to_string(),
                                None,
                                11.0,
                                22.0,
                                8.0,
                                theme::muted(),
                                theme::surface_soft(),
                                Some(theme::border()),
                                true,
                            );
                            if project.is_some() || unassigned {
                                if ui_kit::pill_button(
                                    ui,
                                    "查看全部",
                                    Some(Icon::X),
                                    11.0,
                                    22.0,
                                    8.0,
                                    theme::muted(),
                                    theme::surface_soft(),
                                    Some(theme::border()),
                                    false,
                                )
                                .clicked()
                                {
                                    clear_filter = true;
                                }
                            }
                            if !has_key {
                                if ui_kit::pill_button(
                                    ui,
                                    "AI 未配置",
                                    Some(Icon::Sparkles),
                                    11.0,
                                    22.0,
                                    8.0,
                                    theme::warning(),
                                    theme::warning_soft(),
                                    Some(theme::warning_border()),
                                    true,
                                )
                                .clicked()
                                {
                                    settings_clicked = true;
                                }
                            }
                        });
                        ui_kit::text(ui, subtitle, 12.5, false, theme::muted());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui_kit::icon_button(
                            ui,
                            Icon::Settings2,
                            "设置",
                            ButtonVariant::Ghost,
                            ButtonSize::Icon,
                        )
                        .clicked()
                        {
                            settings_clicked = true;
                        }
                        if ui_kit::button(
                            ui,
                            "添加任务",
                            Some(Icon::Plus),
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                        )
                        .clicked()
                        {
                            add_clicked = true;
                        }
                        if ui_kit::icon_button(
                            ui,
                            Icon::Download,
                            "导出数据",
                            ButtonVariant::Ghost,
                            ButtonSize::Icon,
                        )
                        .clicked()
                        {
                            export_clicked = true;
                        }
                        if ui_kit::icon_button(
                            ui,
                            Icon::Search,
                            "搜索任务",
                            ButtonVariant::Ghost,
                            ButtonSize::Icon,
                        )
                        .clicked()
                        {
                            search_clicked = true;
                        }
                    });
                });
            });
        let rect = frame.response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::border()),
        );

        if add_clicked {
            self.open_add_form();
        }
        if search_clicked {
            self.search_open = true;
            self.search_query.clear();
            self.search_results.clear();
            self.focus_search = true;
        }
        if export_clicked {
            self.export.open();
        }
        if settings_clicked {
            self.settings.open_from(&self.core.settings.public());
        }
        if clear_filter {
            self.project_filter = None;
            self.clear_selection();
            self.refresh();
        }
    }

    fn main_area(&mut self, ui: &mut Ui) {
        let settings = self.core.settings.public();
        let show_ai_banner = settings.onboarding_completed && !settings.has_api_key;
        let mut open_settings = false;
        ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt("tm_main_scroll")
            .show(ui, |ui| {
                ui.add_space(24.0);
                let available = (ui.available_width() - 64.0).max(200.0);
                let content_width = available.min(1040.0);
                let side = 32.0 + ((available - content_width) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(content_width);
                        if show_ai_banner {
                            if draw_ai_banner(ui) {
                                open_settings = true;
                            }
                            ui.add_space(12.0);
                        }
                        self.task_list(ui);
                    });
                    ui.add_space(32.0);
                });
                ui.add_space(32.0);
            });
        if open_settings {
            self.settings.open_from(&self.core.settings.public());
        }
    }

    fn task_list(&mut self, ui: &mut Ui) {
        let tasks = self.tasks.clone();
        if tasks.is_empty() {
            let mut add_clicked = false;
            self.show_empty_state(ui, &mut add_clicked);
            if add_clicked {
                self.open_add_form();
            }
            return;
        }

        let selected_count = tasks
            .iter()
            .filter(|task| self.selected.contains(&task.id))
            .count();
        let selection_mode = self.selection_mode;

        let mut toggle_selection = false;
        let mut select_all = false;
        let mut clear_selection = false;
        let mut batch_action: Option<TaskAction> = None;
        let mut batch_project: Option<Option<String>> = None;
        let mut batch_delete = false;

        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui_kit::button(
                    ui,
                    if selection_mode { "退出多选" } else { "多选" },
                    Some(Icon::CheckSquare),
                    if selection_mode {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonSize::Xs,
                )
                .clicked()
                {
                    toggle_selection = true;
                }
                if selection_mode {
                    if ui_kit::button(ui, "全选", None, ButtonVariant::Ghost, ButtonSize::Xs)
                        .clicked()
                    {
                        select_all = true;
                    }
                    ui_kit::text(
                        ui,
                        format!("已选 {} 项", selected_count),
                        11.0,
                        false,
                        theme::muted(),
                    );
                }
            });
        });
        ui.add_space(8.0);

        if selection_mode && selected_count > 0 {
            let selected_tasks: Vec<Task> = tasks
                .iter()
                .filter(|task| self.selected.contains(&task.id))
                .cloned()
                .collect();
            let projects = self.projects.clone();
            Frame::new()
                .fill(ui_kit::fade(theme::primary_soft(), 0.35))
                .stroke(Stroke::new(
                    1.0,
                    ui_kit::fade(theme::primary(), 0.25),
                ))
                .corner_radius(16.0)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        ui_kit::text(
                            ui,
                            format!("已选 {} 项", selected_count),
                            12.0,
                            false,
                            theme::fg(),
                        );
                        for (action, icon) in [
                            (TaskAction::Complete, Icon::Check),
                            (TaskAction::Suspend, Icon::Pause),
                            (TaskAction::Resume, Icon::RotateCcw),
                        ] {
                            let enabled = selected_tasks
                                .iter()
                                .any(|task| can_perform_action(task.status, action));
                            let variant = if action == TaskAction::Complete {
                                ButtonVariant::Soft
                            } else {
                                ButtonVariant::Secondary
                            };
                            if ui_kit::button_enabled(
                                ui,
                                action.label(),
                                Some(icon),
                                variant,
                                ButtonSize::Xs,
                                enabled,
                            )
                            .clicked()
                            {
                                batch_action = Some(action);
                            }
                        }
                        let mut project_options = vec!["不关联项目".to_string()];
                        project_options.extend(
                            projects.iter().map(|project| project.name.clone()),
                        );
                        if let Some(index) = ui_kit::select(
                            ui,
                            "tm_batch_project",
                            None,
                            "移动到项目…",
                            &project_options,
                            142.0,
                        ) {
                            batch_project = Some(if index == 0 {
                                None
                            } else {
                                Some(projects[index - 1].id.clone())
                            });
                        }
                        if ui_kit::button(
                            ui,
                            "删除",
                            Some(Icon::Trash2),
                            ButtonVariant::GhostDanger,
                            ButtonSize::Xs,
                        )
                        .clicked()
                        {
                            batch_delete = true;
                        }
                        if ui_kit::button(
                            ui,
                            "取消选择",
                            None,
                            ButtonVariant::Ghost,
                            ButtonSize::Xs,
                        )
                        .clicked()
                        {
                            clear_selection = true;
                        }
                    });
                });
            ui.add_space(12.0);
        }

        if toggle_selection {
            if self.selection_mode {
                self.clear_selection();
            } else {
                self.selection_mode = true;
                self.selected.clear();
                self.selection_anchor = None;
            }
        }
        if select_all {
            self.selected = tasks.iter().map(|task| task.id.clone()).collect();
            self.selection_anchor = None;
        }
        if clear_selection {
            self.clear_selection();
        }
        if let Some(action) = batch_action {
            self.run_batch(action);
        }
        if let Some(project_id) = batch_project {
            self.run_batch_project(project_id);
        }
        if batch_delete {
            let ids: Vec<String> = tasks
                .iter()
                .filter(|task| self.selected.contains(&task.id))
                .map(|task| task.id.clone())
                .collect();
            if !ids.is_empty() {
                self.batch_delete_confirm = Some(ids);
            }
        }

        let projects = self.projects.clone();
        let archived_projects = self.archived_projects.clone();
        let hide_project_badge = self.project_filter.is_some();
        let mut events: Vec<(String, CardEvent)> = Vec::new();
        for task in &tasks {
            let project = if hide_project_badge {
                None
            } else {
                task.project_id.as_deref().and_then(|id| {
                    projects
                        .iter()
                        .find(|project| project.id == id)
                        .or_else(|| archived_projects.iter().find(|project| project.id == id))
                })
            };
            let selected = self.selected.contains(&task.id);
            if let Some(event) = draw_task_card(ui, task, project, self.selection_mode, selected) {
                events.push((task.id.clone(), event));
            }
            ui.add_space(12.0);
        }
        for (id, event) in events {
            match event {
                CardEvent::Open => self.open_task(&id),
                CardEvent::ToggleSelect => {
                    self.selection_mode = true;
                    if self.selected.contains(&id) {
                        self.selected.remove(&id);
                    } else {
                        self.selected.insert(id.clone());
                    }
                    self.selection_anchor = Some(id);
                }
                CardEvent::RangeSelect => {
                    self.selection_mode = true;
                    let anchor = self.selection_anchor.clone().unwrap_or_else(|| id.clone());
                    let from = tasks.iter().position(|task| task.id == anchor);
                    let to = tasks.iter().position(|task| task.id == id);
                    if let (Some(from), Some(to)) = (from, to) {
                        let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                        for task in &tasks[lo..=hi] {
                            self.selected.insert(task.id.clone());
                        }
                        self.selection_anchor = Some(anchor);
                    } else {
                        self.selected.insert(id.clone());
                        self.selection_anchor = Some(id);
                    }
                }
                CardEvent::Action(action) => self.run_action(&id, action),
            }
        }
    }

    fn show_empty_state(&mut self, ui: &mut Ui, add_clicked: &mut bool) {
        let (title, description, icon) = match self.view {
            TaskView::Today => (
                "今天没有要开始的任务",
                "添加一个任务，或者去「未完成」看看后面的安排。",
                Icon::CalendarDays,
            ),
            TaskView::AllOpen => (
                "所有任务都清空了",
                "现在没有没做完的任务，可以休息一下。",
                Icon::Inbox,
            ),
            TaskView::InProgress => (
                "还没有进行中的任务",
                "在任务上点「开始」，它就会出现在这里。",
                Icon::Play,
            ),
            TaskView::Completed => (
                "还没有完成记录",
                "完成任务后，会在这里留下记录，也可以随时还原。",
                Icon::Check,
            ),
            TaskView::Suspended => (
                "没有挂起的任务",
                "暂时不做的任务可以挂起，不会出现在浮球和提醒里。",
                Icon::Pause,
            ),
        };
        let width = ui.available_width();
        let desc_galley = ui_kit::layout_job_single_or_wrapped(
            ui,
            description,
            ui_kit::font(13.5),
            theme::muted(),
            440.0_f32.min(width - 96.0),
            3,
            Some(23.0),
        );
        let desc_h = desc_galley.size().y;
        let height = 56.0 + 72.0 + 24.0 + 32.0 + 12.0 + 2.0 + 16.0 + desc_h + 24.0 + 34.0 + 14.0 + 16.0 + 44.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = ui.painter().clone();
        painter.add(ui_kit::shadow_soft().as_shape(rect, 24.0));
        painter.rect_filled(rect, 24.0, theme::surface());
        painter.rect_stroke(
            rect,
            24.0,
            Stroke::new(1.0, theme::border()),
            StrokeKind::Inside,
        );
        // 右上角一圈很淡的纸感同心弧，增加温度但不抢内容
        let arc_center = Pos2::new(rect.right() - 84.0, rect.top() + 28.0);
        for (radius, alpha) in [(132.0, 0.35_f32), (96.0, 0.5_f32)] {
            painter.circle_stroke(
                arc_center,
                radius,
                Stroke::new(1.0, ui_kit::fade(theme::primary(), alpha * 0.18)),
            );
        }
        let tile_rect = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 56.0 + 36.0),
            Vec2::splat(72.0),
        );
        painter.rect_filled(tile_rect, 22.0, theme::primary_soft());
        painter.rect_stroke(
            tile_rect,
            22.0,
            Stroke::new(1.0, ui_kit::fade(theme::primary(), 0.16)),
            StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(tile_rect.center(), Vec2::splat(32.0));
        ui_kit::paint_icon(&painter, icon, icon_rect, theme::primary(), 1.8);
        let seal_center = Pos2::new(tile_rect.right() - 10.0, tile_rect.top() + 10.0);
        painter.circle_filled(seal_center, 5.5, theme::surface());
        painter.circle_filled(seal_center, 3.8, theme::accent());

        let title_y = tile_rect.bottom() + 24.0 + 15.0;
        painter.text(
            Pos2::new(rect.center().x, title_y),
            Align2::CENTER_CENTER,
            title,
            ui_kit::display(22.0),
            theme::fg(),
        );
        let rule_y = title_y + 22.0;
        painter.hline(
            (rect.center().x - 14.0)..=(rect.center().x + 14.0),
            rule_y,
            Stroke::new(2.0, theme::accent()),
        );
        let desc_top = rule_y + 16.0;
        let desc_pos = Pos2::new(rect.center().x - desc_galley.size().x * 0.5, desc_top);
        painter.galley(desc_pos, desc_galley.clone(), theme::muted());
        let button_y = desc_top + desc_h + 24.0;
        let button_h = 34.0;
        let button_w = ui_kit::button_width(ui, "添加任务", Some(Icon::Plus), ButtonSize::Sm);
        let button_rect = Rect::from_min_size(
            Pos2::new(rect.center().x - button_w * 0.5, button_y),
            Vec2::new(button_w, button_h),
        );
        let mut clicked = false;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(button_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                if ui_kit::button(
                    ui,
                    "添加任务",
                    Some(Icon::Plus),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                )
                .clicked()
                {
                    clicked = true;
                }
            },
        );
        if clicked {
            *add_clicked = true;
        }
        painter.text(
            Pos2::new(rect.center().x, button_y + button_h + 14.0 + 8.0),
            Align2::CENTER_CENTER,
            self.view.subtitle(),
            ui_kit::font(11.5),
            theme::faint(),
        );
    }

    fn detail_panel(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let Some(task) = self.detail_task.clone() else {
            self.close_detail();
            return;
        };
        let project = self.project_by_id(task.project_id.as_deref()).cloned();
        let repeat_next_task = task
            .repeat_next_task_id
            .as_deref()
            .and_then(|id| self.core.get_task(id).ok().flatten());

        let mut close_clicked = false;
        let mut action: Option<TaskAction> = None;
        let mut edit_clicked = false;
        let mut delete_clicked = false;
        let mut checklist_ops: Vec<ChecklistOp> = Vec::new();
        let mut add_checklist = false;
        let mut snooze_action: Option<Option<SnoozeOption>> = None;
        let mut shot_outcome: Option<screenshots::ScreenshotOutcome> = None;
        let mut open_next_task: Option<String> = None;
        let mut prompt_checklist_complete = false;

        // Header
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            let (dot, fg, bg, border) = status_palette(task.status);
            ui_kit::dot_pill(ui, task.status.label(), dot, fg, bg, Some(border), 11.5, true);
            let due = format_due_label(
                task.due_date.as_deref(),
                task.due_time.as_deref(),
                now_local(),
            );
            let (due_fg, due_bg, due_border, due_icon) = due_palette(due.tone);
            ui_kit::badge_row_item(ui, &due.text, Some(due_icon), due_fg, due_bg, due_border);
            if let Some(project) = &project {
                project_badge_item(ui, project);
            }
            if let Some(client) = task.client.as_deref().filter(|value| !value.trim().is_empty()) {
                client_badge_item(ui, client);
            }
        });
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let close_w = 36.0;
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - close_w - 8.0).max(120.0));
                ui.add(
                    egui::Label::new(
                        RichText::new(&task.title)
                            .font(ui_kit::display(24.0))
                            .color(theme::fg()),
                    )
                    .wrap(),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                if ui_kit::icon_button(
                    ui,
                    Icon::X,
                    "关闭",
                    ButtonVariant::Ghost,
                    ButtonSize::Icon,
                )
                .clicked()
                {
                    close_clicked = true;
                }
            });
        });

        if task.status != TaskStatus::Done {
            // keep layout stable for edits below
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let action_specs: Vec<(TaskAction, Icon, bool)> = match task.status {
                TaskStatus::Todo => vec![
                    (TaskAction::Start, Icon::Play, true),
                    (TaskAction::Suspend, Icon::Pause, false),
                    (TaskAction::Complete, Icon::Check, false),
                ],
                TaskStatus::InProgress => vec![
                    (TaskAction::Complete, Icon::Check, true),
                    (TaskAction::Suspend, Icon::Pause, false),
                ],
                TaskStatus::Suspended => vec![
                    (TaskAction::Resume, Icon::RotateCcw, true),
                    (TaskAction::Complete, Icon::Check, false),
                ],
                TaskStatus::Done => vec![(TaskAction::Restore, Icon::RotateCcw, true)],
            };
            for (item, icon, primary) in &action_specs {
                if ui_kit::button(
                    ui,
                    item.label(),
                    Some(*icon),
                    if *primary {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    },
                    ButtonSize::Sm,
                )
                .clicked()
                {
                    action = Some(*item);
                }
            }
            let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(5.0, 20.0), Sense::hover());
            ui.painter().vline(
                sep_rect.center().x,
                sep_rect.y_range(),
                Stroke::new(1.0, theme::border()),
            );
            if ui_kit::button(
                ui,
                "编辑",
                Some(Icon::Pencil),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
            )
            .clicked()
            {
                edit_clicked = true;
            }
            if ui_kit::button(
                ui,
                "删除",
                Some(Icon::Trash2),
                ButtonVariant::GhostDanger,
                ButtonSize::Sm,
            )
            .clicked()
            {
                delete_clicked = true;
            }
        });
        ui.add_space(10.0);
        ui_kit::hairline(ui, theme::border());
        ui.add_space(14.0);

        let detail_scroll = ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt("tm_detail_scroll");
        let detail_scroll = if self.detail_scroll_to_top {
            detail_scroll.vertical_scroll_offset(0.0)
        } else {
            detail_scroll
        };
        detail_scroll.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;

                // info grid
                Frame::new()
                    .fill(theme::surface_soft())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(14.0)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        egui::Grid::new(ui.scope_id().with("tm_detail_info"))
                            .num_columns(2)
                            .spacing([18.0, 11.0])
                            .show(ui, |ui| {
                                let field_label = |ui: &mut Ui, label: &str| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(label)
                                                .size(12.0)
                                                .family(ui_kit::medium_family())
                                                .color(theme::muted()),
                                        )
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                    );
                                    ui.add_space(4.0);
                                };
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "项目");
                                    if let Some(project) = &project {
                                        project_badge_item(ui, project);
                                    } else {
                                        ui_kit::text(ui, "—", 13.0, false, theme::fg());
                                    }
                                });
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "客户 / 来源");
                                    ui_kit::text(
                                        ui,
                                        task.client
                                            .as_deref()
                                            .filter(|v| !v.trim().is_empty())
                                            .unwrap_or("—"),
                                        13.5,
                                        false,
                                        theme::fg(),
                                    );
                                });
                                ui.end_row();
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "截止");
                                    let due = format_due_label(
                                        task.due_date.as_deref(),
                                        task.due_time.as_deref(),
                                        now_local(),
                                    );
                                    let (due_fg, due_bg, due_border, _) = due_palette(due.tone);
                                    ui_kit::badge_row_item(
                                        ui,
                                        &due.text,
                                        None,
                                        due_fg,
                                        due_bg,
                                        due_border,
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "创建时间");
                                    detail_timestamp_text(ui, format_timestamp(Some(&task.created_at)));
                                });
                                ui.end_row();
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "开始时间");
                                    detail_timestamp_text(
                                        ui,
                                        task.started_at
                                            .as_deref()
                                            .map(|v| format_timestamp(Some(v)))
                                            .unwrap_or_else(|| "—".to_string()),
                                    );
                                });
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "挂起时间");
                                    detail_timestamp_text(
                                        ui,
                                        task.suspended_at
                                            .as_deref()
                                            .map(|v| format_timestamp(Some(v)))
                                            .unwrap_or_else(|| "—".to_string()),
                                    );
                                });
                                ui.end_row();
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    field_label(ui, "完成时间");
                                    detail_timestamp_text(
                                        ui,
                                        task.completed_at
                                            .as_deref()
                                            .map(|v| format_timestamp(Some(v)))
                                            .unwrap_or_else(|| "—".to_string()),
                                    );
                                });
                                ui.end_row();
                            });
                    });
                ui.add_space(18.0);

                // repeat / snooze cards
                let show_repeat = task.repeat_rule.is_some();
                let show_snooze = matches!(task.status, TaskStatus::Todo | TaskStatus::InProgress)
                    || task.snooze_until.is_some();
                if show_repeat || show_snooze {
                    if show_repeat && show_snooze {
                        ui_kit::left_columns(ui, 2, |cols| {
                            if let Some(rule) = task.repeat_rule {
                                detail_repeat_card(
                                    &mut cols[0],
                                    rule,
                                    repeat_next_task.as_ref(),
                                    task.repeat_next_task_id.as_deref(),
                                    &mut open_next_task,
                                );
                            }
                            detail_snooze_card(
                                &mut cols[1],
                                &task,
                                &mut snooze_action,
                            );
                        });
                    } else if let Some(rule) = task.repeat_rule {
                        detail_repeat_card(
                            ui,
                            rule,
                            repeat_next_task.as_ref(),
                            task.repeat_next_task_id.as_deref(),
                            &mut open_next_task,
                        );
                    } else {
                        detail_snooze_card(ui, &task, &mut snooze_action);
                    }
                    ui.add_space(18.0);
                }

                // content
                detail_section_header(ui, None, "任务内容");
                ui.add_space(8.0);
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(14.0)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let empty = task.content.trim().is_empty();
                        let text = if empty {
                            "没有填写任务内容"
                        } else {
                            task.content.trim()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .size(if empty { 13.0 } else { 14.0 })
                                    .color(if empty { theme::muted() } else { theme::fg() }),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(18.0);

                if !task.notes.trim().is_empty() {
                    detail_section_header(ui, None, "备注");
                    ui.add_space(8.0);
                    Frame::new()
                        .fill(theme::surface_soft())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .corner_radius(14.0)
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(task.notes.trim())
                                        .size(14.0)
                                        .color(theme::fg()),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(18.0);
                }

                // checklist
                let checklist_done = task.checklist.iter().filter(|item| item.done).count();
                let checklist_label = if task.checklist.is_empty() {
                    "检查清单".to_string()
                } else {
                    format!(
                        "检查清单 ({}/{})",
                        checklist_done,
                        task.checklist.len()
                    )
                };
                detail_section_header(ui, Some(Icon::ListChecks), &checklist_label);
                ui.add_space(8.0);
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(14.0)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if task.checklist.is_empty() {
                            ui_kit::text(
                                ui,
                                "还没有子项，可以把联系客户、备料、上门安装等步骤拆开逐项勾选。",
                                12.5,
                                false,
                                theme::muted(),
                            );
                        }
                        let editing_checklist_id = self.detail_checklist_editing.clone();
                        let checklist_len = task.checklist.len();
                        for (index, item) in task.checklist.iter().enumerate() {
                            if editing_checklist_id.as_deref() == Some(item.id.as_str()) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let input_w = (ui.available_width() - 120.0).max(120.0);
                                    ui_kit::text_input(
                                        ui,
                                        Id::unique("tm_detail_checklist_edit"),
                                        &mut self.detail_checklist_edit_title,
                                        "子项内容",
                                        input_w,
                                    );
                                    if ui_kit::button(
                                        ui,
                                        "保存",
                                        None,
                                        ButtonVariant::Primary,
                                        ButtonSize::Xs,
                                    )
                                    .clicked()
                                    {
                                        let title =
                                            self.detail_checklist_edit_title.trim().to_string();
                                        if !title.is_empty() {
                                            checklist_ops.push(ChecklistOp::Rename(
                                                item.id.clone(),
                                                title,
                                            ));
                                        }
                                        self.detail_checklist_editing = None;
                                    }
                                    if ui_kit::button(
                                        ui,
                                        "取消",
                                        None,
                                        ButtonVariant::Ghost,
                                        ButtonSize::Xs,
                                    )
                                    .clicked()
                                    {
                                        self.detail_checklist_editing = None;
                                    }
                                });
                                continue;
                            }
                            let row = Frame::new()
                                .corner_radius(8.0)
                                .inner_margin(Margin::symmetric(4, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (check_rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(20.0),
                                            Sense::hover(),
                                        );
                                        let check_resp = ui.interact(
                                            check_rect,
                                            ui.scope_id().with(("check", item.id.as_str())),
                                            Sense::click(),
                                        );
                                        if check_resp.clicked() {
                                            let turning_done = !item.done;
                                            let all_others_done = task
                                                .checklist
                                                .iter()
                                                .all(|other| other.id == item.id || other.done);
                                            if turning_done
                                                && !task.checklist.is_empty()
                                                && all_others_done
                                                && task.status != TaskStatus::Done
                                            {
                                                prompt_checklist_complete = true;
                                            }
                                            checklist_ops.push(ChecklistOp::Toggle(
                                                item.id.clone(),
                                                !item.done,
                                            ));
                                        }
                                        let painter = ui.painter();
                                        painter.rect_filled(
                                            check_rect,
                                            6.0,
                                            if item.done {
                                                theme::primary()
                                            } else {
                                                theme::surface()
                                            },
                                        );
                                        painter.rect_stroke(
                                            check_rect,
                                            6.0,
                                            Stroke::new(
                                                1.0,
                                                if item.done {
                                                    theme::primary()
                                                } else {
                                                    theme::border_strong()
                                                },
                                            ),
                                            StrokeKind::Inside,
                                        );
                                        if item.done {
                                            ui_kit::paint_icon(
                                                painter,
                                                Icon::Check,
                                                check_rect.shrink(3.5),
                                                theme::primary_fg(),
                                                1.6,
                                            );
                                        }
                                        let check_label =
                                            format!("切换子项 {}", item.title);
                                        let check_resp = check_resp.accessible_name(
                                            check_label.clone(),
                                        );
                                        check_resp.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::accesskit::Role::CheckBox,
                                                true,
                                                item.done,
                                                &check_label,
                                            )
                                        });
                                        if check_resp.hovered() {
                                            ui.ctx().set_cursor_icon(
                                                egui::CursorIcon::PointingHand,
                                            );
                                        }
                                        let text_color = if item.done {
                                            theme::muted()
                                        } else {
                                            theme::fg()
                                        };
                                        let mut rich = RichText::new(&item.title)
                                            .size(13.5)
                                            .color(text_color);
                                        if item.done {
                                            rich = rich.strikethrough();
                                        }
                                        ui.add(
                                            egui::Label::new(rich)
                                                .wrap()
                                                .sense(Sense::hover()),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                if ui_kit::icon_button(
                                                    ui,
                                                    Icon::Trash2,
                                                    "删",
                                                    ButtonVariant::GhostDanger,
                                                    ButtonSize::Xs,
                                                )
                                                .clicked()
                                                {
                                                    checklist_ops.push(
                                                        ChecklistOp::Delete(
                                                            item.id.clone(),
                                                        ),
                                                    );
                                                }
                                                if ui_kit::icon_button(
                                                    ui,
                                                    Icon::Pencil,
                                                    "改",
                                                    ButtonVariant::Ghost,
                                                    ButtonSize::Xs,
                                                )
                                                .clicked()
                                                {
                                                    self.detail_checklist_editing =
                                                        Some(item.id.clone());
                                                    self.detail_checklist_edit_title =
                                                        item.title.clone();
                                                }
                                                if index + 1 < checklist_len
                                                    && ui_kit::icon_button(
                                                        ui,
                                                        Icon::ArrowDown,
                                                        "下",
                                                        ButtonVariant::Ghost,
                                                        ButtonSize::Xs,
                                                    )
                                                    .clicked()
                                                {
                                                    checklist_ops.push(
                                                        ChecklistOp::Move(
                                                            item.id.clone(),
                                                            "down",
                                                        ),
                                                    );
                                                }
                                                if index > 0
                                                    && ui_kit::icon_button(
                                                        ui,
                                                        Icon::ArrowUp,
                                                        "上",
                                                        ButtonVariant::Ghost,
                                                        ButtonSize::Xs,
                                                    )
                                                    .clicked()
                                                {
                                                    checklist_ops.push(
                                                        ChecklistOp::Move(
                                                            item.id.clone(),
                                                            "up",
                                                        ),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            let _ = row;
                            ui.add_space(2.0);
                        }
                        ui.add_space(6.0);
                        ui_kit::hairline(ui, theme::border());
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let input_w = (ui.available_width() - 64.0).max(120.0);
                            let input_resp = ui_kit::text_input(
                                ui,
                                Id::unique("tm_detail_checklist_add"),
                                &mut self.detail_checklist_input,
                                "添加子项，例如：联系客户 / 备料 / 上门安装",
                                input_w,
                            );
                            let enter = input_resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui_kit::button(
                                ui,
                                "添加",
                                None,
                                ButtonVariant::Secondary,
                                ButtonSize::Xs,
                            )
                            .clicked()
                                || enter
                            {
                                add_checklist = true;
                            }
                            if enter {
                                input_resp.request_focus();
                            }
                        });
                    });
                ui.add_space(18.0);

                // screenshots
                shot_outcome = Some(screenshots::show_screenshot_section(
                    ui,
                    &task,
                    &mut self.image_cache,
                    &self.media,
                ));
                ui.add_space(18.0);

                // activities
                detail_section_header(ui, None, "活动记录");
                ui.add_space(8.0);
                Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(14.0)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if self.detail_activities.is_empty() {
                            ui_kit::text(ui, "暂无活动记录", 12.5, false, theme::muted());
                        }
                        for activity in self.detail_activities.iter().rev().take(30) {
                            let line = describe_activity(activity);
                            ui.horizontal(|ui| {
                                let (dot_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                ui.painter().circle_filled(
                                    dot_rect.center(),
                                    3.0,
                                    theme::primary(),
                                );
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui_kit::text(ui, line, 12.5, false, theme::fg());
                                    ui_kit::text(
                                        ui,
                                        format_timestamp(Some(&activity.created_at)),
                                        11.0,
                                        false,
                                        theme::faint(),
                                    );
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
                ui.add_space(12.0);
            });
        self.detail_scroll_to_top = false;

        if add_checklist {
            let value = self.detail_checklist_input.trim().to_string();
            if !value.is_empty() {
                checklist_ops.push(ChecklistOp::Add(value));
            }
        }
        if close_clicked {
            self.close_detail();
            return;
        }
        if let Some(action) = action {
            self.run_action(&task.id, action);
        }
        if let Some(choice) = snooze_action {
            let result = match choice {
                Some(option) => self.core.set_snooze(&task.id, Some(option)).map(|_| ()),
                None => self.core.clear_snooze(&task.id),
            };
            match result {
                Ok(()) => {
                    self.refresh();
                    self.load_detail(&task.id);
                    self.toast(
                        if choice.is_some() {
                            "已设置稍后提醒"
                        } else {
                            "已清除稍后提醒"
                        },
                        ToastTone::Success,
                    );
                }
                Err(error) => self.toast(error.0, ToastTone::Error),
            }
        }
        if edit_clicked {
            self.open_edit_form(&task);
        }
        if delete_clicked {
            self.batch_delete_confirm = Some(vec![task.id.clone()]);
        }
        if !checklist_ops.is_empty() {
            let mut changed = false;
            for op in checklist_ops {
                let is_add = matches!(&op, ChecklistOp::Add(_));
                let result = match op {
                    ChecklistOp::Add(title) => self.core.add_checklist_item(&task.id, &title),
                    ChecklistOp::Toggle(item_id, done) => {
                        self.core.update_checklist_item(&item_id, None, Some(done))
                    }
                    ChecklistOp::Delete(item_id) => self.core.delete_checklist_item(&item_id),
                    ChecklistOp::Rename(item_id, title) => {
                        self.core.update_checklist_item(&item_id, Some(title), None)
                    }
                    ChecklistOp::Move(item_id, direction) => {
                        self.core.move_checklist_item(&item_id, direction)
                    }
                };
                match result {
                    Ok(updated) => {
                        self.detail_task = Some(updated);
                        if is_add {
                            self.detail_checklist_input.clear();
                        }
                        changed = true;
                    }
                    Err(error) => self.toast(error.0, ToastTone::Error),
                }
            }
            if changed {
                self.refresh();
                if let Some(id) = self.detail_id.clone() {
                    self.load_detail(&id);
                }
                if prompt_checklist_complete {
                    self.checklist_complete_prompt = Some(task.id.clone());
                }
            }
        }
        if let Some(outcome) = shot_outcome {
            if outcome.pick_files {
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("图片", &["png", "jpg", "jpeg", "webp"])
                    .set_title("选择截图")
                    .pick_files()
                {
                    self.start_file_intake(&ctx, IntakeTarget::Detail, paths);
                }
            }
            if let Some(index) = outcome.open_lightbox {
                self.lightbox = Some(LightboxState::new(task.id.clone(), index));
            }
            if let Some(shot) = outcome.delete_request {
                self.confirm_delete_screenshot = Some(shot);
            }
        }
        if let Some(next_id) = open_next_task {
            self.open_task(&next_id);
        }
    }

    fn show_detail_drawer(&mut self, ctx: &Context) {
        if self.detail_id.is_none() || self.detail_task.is_none() {
            return;
        }
        let screen = ctx.content_rect();
        let drawer_width = 620.0_f32.min(screen.width());
        let drawer_rect = Rect::from_min_max(
            Pos2::new(screen.right() - drawer_width, screen.top()),
            screen.max,
        );
        let mut close_requested = false;
        egui::Area::new(Id::unique("tm_detail_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let (backdrop_rect, backdrop) =
                    ui.allocate_exact_size(screen.size(), Sense::click());
                let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
                let painter = ui.painter().clone();
                painter.rect_filled(backdrop_rect, 0.0, theme::overlay());
                if backdrop.clicked()
                    && !pointer.is_some_and(|pos| drawer_rect.contains(pos))
                {
                    close_requested = true;
                }
                painter.add(ui_kit::shadow_strong().as_shape(drawer_rect, 0.0));
                painter.rect_filled(drawer_rect, 0.0, theme::surface());
                painter.vline(
                    drawer_rect.left() + 0.5,
                    drawer_rect.y_range(),
                    Stroke::new(1.0, theme::border()),
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(drawer_rect)
                        .layout(Layout::top_down(Align::LEFT)),
                    |ui| {
                        Frame::new()
                            .fill(theme::surface())
                            .inner_margin(Margin {
                                left: 26,
                                right: 26,
                                top: 18,
                                bottom: 16,
                            })
                            .show(ui, |ui| {
                                self.detail_panel(ui);
                            });
                    },
                );
            });
        if close_requested {
            self.close_detail();
        }
    }

    fn show_add_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.add_dialog.take() else {
            return;
        };
        let active_projects = self.projects.clone();
        let mut projects = active_projects.clone();
        projects.extend(self.archived_projects.iter().cloned());
        let action = dialog.show(ctx, &projects, &self.data_dir);
        if matches!(
            &action,
            AddDialogAction::None | AddDialogAction::PickFiles
        ) {
            dialog.tick_project_suggestion(ctx, &self.core, &active_projects);
        }
        match action {
            AddDialogAction::None => {
                self.add_dialog = Some(dialog);
            }
            AddDialogAction::Cancel => {}
            AddDialogAction::CreateProject { name, color } => {
                match self.core.create_project(CreateProjectInput {
                    name,
                    color: Some(color),
                }) {
                    Ok(project) => {
                        dialog.on_project_created(project.id);
                        self.refresh();
                        self.add_dialog = Some(dialog);
                    }
                    Err(error) => {
                        dialog.set_project_error(error.0);
                        self.add_dialog = Some(dialog);
                    }
                }
            }
            AddDialogAction::PickFiles => {
                self.add_dialog = Some(dialog);
                if let Some(paths) = rfd::FileDialog::new()
                    .add_filter("图片", &["png", "jpg", "jpeg", "webp"])
                    .set_title("选择截图")
                    .pick_files()
                {
                    self.start_file_intake(ctx, IntakeTarget::AddDialog, paths);
                }
            }
            AddDialogAction::Submit => match dialog.build_inputs() {
                Ok(inputs) => {
                    let result = if inputs.len() > 1 {
                        self.core.create_tasks(inputs)
                    } else {
                        let input = inputs
                            .into_iter()
                            .next()
                            .expect("build_inputs returns at least one input");
                        self.core.create_task(input).map(|task| vec![task])
                    };
                    match result {
                        Ok(created) => {
                            if created.len() > 1 {
                                self.view = TaskView::AllOpen;
                            } else if let Some(first) = created.first() {
                                self.view = default_view_for_task(
                                    first,
                                    &get_today_string(now_local()),
                                );
                            }
                            self.clear_selection();
                            self.refresh();
                            let count = created.len();
                            self.toast(
                                if count > 1 {
                                    format!("已添加 {count} 个任务")
                                } else {
                                    "任务已添加".to_string()
                                },
                                ToastTone::Success,
                            );
                        }
                        Err(error) => {
                            let message = error.0.clone();
                            self.toast(message.clone(), ToastTone::Error);
                            dialog.push_error(message);
                            self.add_dialog = Some(dialog);
                        }
                    }
                }
                Err(message) => {
                    self.toast(message.clone(), ToastTone::Error);
                    dialog.push_error(message);
                    self.add_dialog = Some(dialog);
                }
            },
        }
    }

    fn show_lightbox(&mut self, ctx: &Context) {
        let Some(state) = self.lightbox.as_mut() else {
            return;
        };
        let task_id = state.task_id.clone();
        let Some(task) = self.detail_task.clone().filter(|task| task.id == task_id) else {
            self.lightbox = None;
            return;
        };
        let outcome = screenshots::show_lightbox(
            ctx,
            &task,
            state,
            &mut self.image_cache,
            &self.media,
        );
        if matches!(outcome, LightboxOutcome::Close) {
            self.lightbox = None;
        }
    }

    fn show_checklist_complete_prompt(&mut self, ctx: &Context) {
        let Some(task_id) = self.checklist_complete_prompt.clone() else {
            return;
        };
        let task = self.core.get_task(&task_id).ok().flatten();
        if task.as_ref().is_none_or(|task| task.status == TaskStatus::Done) {
            self.checklist_complete_prompt = None;
            return;
        }
        let title = task.map(|task| task.title).unwrap_or_default();
        let mut confirm = false;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("tm_checklist_complete_prompt"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label(
                    RichText::new("全部子项已完成")
                        .font(ui_kit::display(21.0))
                        .color(theme::fg()),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "「{title}」的所有检查清单子项已勾选，是否将任务标记为完成？"
                    ))
                    .size(13.0)
                    .color(theme::fg()),
                );
                ui.add_space(12.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "标记完成",
                            Some(Icon::Check),
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            confirm = true;
                        }
                        if ui_kit::button(
                            ui,
                            "暂不",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            cancel = true;
        }
        if confirm {
            self.checklist_complete_prompt = None;
            self.run_action(&task_id, TaskAction::Complete);
        } else if cancel {
            self.checklist_complete_prompt = None;
        }
    }

    fn show_screenshot_confirm(&mut self, ctx: &Context) {
        let Some(shot) = self.confirm_delete_screenshot.clone() else {
            return;
        };
        match screenshots::show_delete_confirm(ctx, &shot) {
            DeleteConfirmOutcome::Confirm => {
                self.confirm_delete_screenshot = None;
                match self.core.delete_screenshot(&shot.id) {
                    Ok(()) => {
                        self.image_cache.remove(&shot.id);
                        self.refresh();
                        self.toast("截图已删除", ToastTone::Success);
                    }
                    Err(error) => self.toast(error.0, ToastTone::Error),
                }
            }
            DeleteConfirmOutcome::Cancel => {
                self.confirm_delete_screenshot = None;
            }
            DeleteConfirmOutcome::None => {}
        }
    }

    fn show_batch_delete_confirm(&mut self, ctx: &Context) {
        let Some(ids) = self.batch_delete_confirm.clone() else {
            return;
        };
        let count = ids.len();
        let mut confirm = false;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("tm_batch_delete_confirm"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(440.0);
                let (title, body) = if count == 1 {
                    (
                        "删除这个任务？",
                        "删除后可在 10 秒内撤销。".to_string(),
                    )
                } else {
                    (
                        "删除选中的任务？",
                        format!("将删除 {count} 个任务，删除后可在 10 秒内撤销。"),
                    )
                };
                ui.label(
                    RichText::new(title)
                        .font(ui_kit::display(21.0))
                        .color(theme::fg()),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(body).size(13.0).color(theme::fg()));
                ui.add_space(12.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "删除",
                            Some(Icon::Trash2),
                            ButtonVariant::Danger,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            confirm = true;
                        }
                        if ui_kit::button(
                            ui,
                            "取消",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            cancel = true;
        }
        if confirm {
            self.batch_delete_confirm = None;
            if ids.len() == 1 {
                self.delete_task(&ids[0]);
            } else {
                self.batch_delete(ids);
            }
        } else if cancel {
            self.batch_delete_confirm = None;
        }
    }

    fn show_project_delete_confirm(&mut self, ctx: &Context) {
        let Some(id) = self.project_delete_confirm.clone() else {
            return;
        };
        let name = self
            .project_by_id(Some(&id))
            .map(|project| project.name.clone())
            .unwrap_or_else(|| "该项目".to_string());
        let mut confirm = false;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("tm_project_delete_confirm"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(
                    RichText::new("删除项目？")
                        .font(ui_kit::display(21.0))
                        .color(theme::fg()),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "将删除项目「{name}」，项目下的任务会保留但不再关联项目。删除后可在 10 秒内撤销。"
                    ))
                    .size(13.0)
                    .color(theme::fg()),
                );
                ui.add_space(12.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "删除项目",
                            Some(Icon::Trash2),
                            ButtonVariant::Danger,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            confirm = true;
                        }
                        if ui_kit::button(
                            ui,
                            "取消",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            cancel = true;
        }
        if confirm {
            self.project_delete_confirm = None;
            self.project_form = None;
            self.delete_project(&id);
        } else if cancel {
            self.project_delete_confirm = None;
        }
    }

    // ---------------- 弹窗 ----------------

    fn show_task_form(&mut self, ctx: &Context) {
        let Some(mut form) = self.task_form.take() else {
            return;
        };
        let mut projects = self.projects.clone();
        projects.extend(self.archived_projects.iter().cloned());
        let today_now = now_local();
        let today = get_today_string(today_now);
        let tomorrow = get_today_string(today_now + ChronoDuration::days(1));
        let heading = if form.id.is_some() {
            "编辑任务"
        } else {
            "添加任务"
        };
        let mut keep = true;
        let mut submit = false;
        let mut project_create: Option<(String, String)> = None;

        let modal = egui::Modal::new(Id::unique("tm_task_form"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(580.0);
                ui.label(
                    RichText::new(heading)
                        .font(ui_kit::display(24.0))
                        .color(theme::fg()),
                );
                ui.add_space(12.0);

                let form_panel_h = (ctx.content_rect().height() * 0.58).clamp(240.0, 500.0);
                ScrollArea::vertical()
                    .max_height(form_panel_h)
                    .min_scrolled_height(form_panel_h)
                    .id_salt("tm_task_form_scroll")
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                    let title_label = ui_kit::field_label(ui, "标题");
                    ui.add_space(4.0);
                    let title_resp = ui_kit::text_input_limited(
                        ui,
                        Id::unique("tm_task_title"),
                        &mut form.title,
                        "要做什么？",
                        f32::INFINITY,
                        MAX_TASK_TITLE_CHARS,
                    )
                    .labelled_by(title_label.id);
                    if form.focus_title {
                        title_resp.request_focus();
                        form.focus_title = false;
                    }
                    ui.add_space(10.0);

                    let content_label = ui_kit::field_label(ui, "内容");
                    ui.add_space(4.0);
                    ui_kit::text_area_limited(
                        ui,
                        Id::unique("tm_task_content"),
                        &mut form.content,
                        "任务说明（可选）",
                        f32::INFINITY,
                        3,
                        MAX_TASK_CONTENT_CHARS,
                    )
                    .labelled_by(content_label.id);
                    ui.add_space(10.0);

                    ui_kit::left_columns(ui, 2, |cols| {
                        let left = &mut cols[0];
                        ui_kit::field_label(left, "客户 / 来源");
                        left.add_space(4.0);
                        ui_kit::text_input_limited(
                            left,
                            Id::unique("tm_task_client"),
                            &mut form.client,
                            "客户名称（可选）",
                            f32::INFINITY,
                            MAX_TASK_CLIENT_CHARS,
                        );
                        let right = &mut cols[1];
                        ui_kit::field_label(right, "项目");
                        right.add_space(4.0);
                        let mut options = vec!["未关联项目".to_string()];
                        options.extend(
                            projects.iter().map(project_dropdown_label),
                        );
                        let selected_idx = form.project_id.as_ref().and_then(|id| {
                            projects
                                .iter()
                                .position(|project| &project.id == id)
                                .map(|index| index + 1)
                        });
                        if let Some(index) = ui_kit::select(
                            right,
                            "tm_task_project",
                            selected_idx,
                            "未关联项目",
                            &options,
                            (right.available_width() - 8.0).max(140.0),
                        ) {
                            form.project_id = if index == 0 {
                                None
                            } else {
                                Some(projects[index - 1].id.clone())
                            };
                        }
                        if !form.inline_project.open {
                            right.add_space(4.0);
                            if ui_kit::button(
                                right,
                                "新建项目",
                                Some(Icon::Plus),
                                ButtonVariant::Ghost,
                                ButtonSize::Xs,
                            )
                            .clicked()
                            {
                                form.inline_project.start();
                            }
                        } else {
                            right.add_space(6.0);
                            if let InlineProjectAction::Create { name, color } =
                                draw_inline_project_form(right, "tm_task_edit", &mut form.inline_project)
                            {
                                project_create = Some((name, color));
                            }
                        }
                    });
                    ui.add_space(10.0);

                    ui_kit::field_label(ui, "截止时间");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                        let _ = crate::date_picker::date_input(
                            ui,
                            "tm_task_due_date",
                            &mut form.due_date,
                            142.0,
                            &today,
                        );
                        let _ = crate::date_picker::time_input(
                            ui,
                            "tm_task_due_time",
                            &mut form.due_date,
                            &mut form.due_time,
                            100.0,
                            &today,
                        );
                        for (label, action) in [("今天", 0u8), ("明天", 1u8), ("清除", 2u8)] {
                            if ui_kit::pill_button(
                                ui,
                                label,
                                None,
                                11.0,
                                26.0,
                                8.0,
                                theme::muted(),
                                theme::surface_soft(),
                                Some(theme::border()),
                                false,
                            )
                            .clicked()
                            {
                                match action {
                                    0 => form.due_date = today.clone(),
                                    1 => form.due_date = tomorrow.clone(),
                                    _ => {
                                        form.due_date.clear();
                                        form.due_time.clear();
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(10.0);

                    ui_kit::field_label(ui, "重复");
                    ui.add_space(4.0);
                    let rules = [RepeatRule::Daily, RepeatRule::Weekly, RepeatRule::Monthly];
                    let mut options = vec!["不重复".to_string()];
                    options.extend(rules.iter().map(|rule| rule.label().to_string()));
                    let selected_idx = form
                        .repeat
                        .and_then(|current| rules.iter().position(|rule| *rule == current))
                        .map(|index| index + 1);
                    if let Some(index) =
                        ui_kit::select(ui, "tm_task_repeat", selected_idx, "不重复", &options, 170.0)
                    {
                        form.repeat = if index == 0 {
                            None
                        } else {
                            Some(rules[index - 1])
                        };
                    }
                    ui.add_space(10.0);

                    ui_kit::field_label(ui, "备注");
                    ui.add_space(4.0);
                    ui_kit::text_area_limited(
                        ui,
                        Id::unique("tm_task_notes"),
                        &mut form.notes,
                        "备注（可选）",
                        f32::INFINITY,
                        2,
                        MAX_TASK_NOTES_CHARS,
                    );

                    });
                if !form.error.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(theme::danger(), &form.error);
                }
                ui.add_space(10.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "保存",
                            None,
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            submit = true;
                        }
                        if ui_kit::button(
                            ui,
                            "取消",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            keep = false;
                        }
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            keep = false;
        }

        if let Some((name, color)) = project_create {
            match self.core.create_project(CreateProjectInput {
                name,
                color: Some(color),
            }) {
                Ok(project) => {
                    form.project_id = Some(project.id);
                    form.inline_project.created();
                    self.refresh();
                    self.toast("项目已创建", ToastTone::Success);
                }
                Err(error) => form.inline_project.set_error(error.0),
            }
        }
        if submit {
            match self.save_task_form(&mut form) {
                Ok(()) => keep = false,
                Err(message) => form.error = message,
            }
        }
        if keep {
            self.task_form = Some(form);
        }
    }

    fn show_project_form(&mut self, ctx: &Context) {
        let Some(mut form) = self.project_form.take() else {
            return;
        };
        let heading = if form.id.is_some() {
            "编辑项目"
        } else {
            "新建项目"
        };
        let editing_id = form.id.clone();
        let (can_move_up, can_move_down) = editing_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|project| project.id == id))
            .map(|project| {
                let group: Vec<&Project> = self
                    .projects
                    .iter()
                    .filter(|candidate| candidate.pinned == project.pinned)
                    .collect();
                let index = group
                    .iter()
                    .position(|candidate| candidate.id == project.id)
                    .unwrap_or(0);
                (index > 0, index + 1 < group.len())
            })
            .unwrap_or((false, false));
        let mut keep = true;
        let mut submit = false;
        let mut delete = false;
        let mut move_up = false;
        let mut move_down = false;

        let modal = egui::Modal::new(Id::unique("tm_project_form"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(
                    RichText::new(heading)
                        .font(ui_kit::display(24.0))
                        .color(theme::fg()),
                );
                ui.add_space(12.0);
                ui_kit::field_label(ui, "项目名称");
                ui.add_space(4.0);
                let name_resp = ui_kit::text_input_limited(
                    ui,
                    Id::unique("tm_project_name"),
                    &mut form.name,
                    "例如：报价项目",
                    f32::INFINITY,
                    60,
                );
                if form.focus_name {
                    name_resp.request_focus();
                    form.focus_name = false;
                }
                ui.add_space(12.0);
                ui_kit::field_label(ui, "颜色");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for color in PROJECT_COLORS {
                        let color32 = parse_color(color);
                        let selected = form.color.eq_ignore_ascii_case(color);
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        let painter = ui.painter();
                        if response.hovered() || selected {
                            painter.circle_filled(rect.center(), 14.0, theme::surface_soft());
                        }
                        painter.circle_filled(rect.center(), 9.5, color32);
                        if selected {
                            painter.circle_stroke(
                                rect.center(),
                                12.5,
                                Stroke::new(1.8, color32),
                            );
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::accesskit::Role::Button,
                                true,
                                selected,
                                color,
                            )
                        });
                        let response = response.accessible_name(color.to_string());
                        if response.clicked() {
                            form.color = color.to_string();
                        }
                    }
                });
                if editing_id.is_some() && !form.archived {
                    ui.add_space(10.0);
                    ui_kit::field_label(ui, "排序");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if ui_kit::button_enabled(
                            ui,
                            "上移",
                            Some(Icon::ArrowUp),
                            ButtonVariant::Secondary,
                            ButtonSize::Xs,
                            can_move_up,
                        )
                        .clicked()
                        {
                            move_up = true;
                        }
                        if ui_kit::button_enabled(
                            ui,
                            "下移",
                            Some(Icon::ArrowDown),
                            ButtonVariant::Secondary,
                            ButtonSize::Xs,
                            can_move_down,
                        )
                        .clicked()
                        {
                            move_down = true;
                        }
                        ui.label(
                            RichText::new("在同一置顶分组内调整侧栏顺序")
                                .size(11.5)
                                .color(theme::muted()),
                        );
                    });
                }
                ui.add_space(10.0);
                ui.checkbox(&mut form.pinned, "置顶项目");
                if form.id.is_some() {
                    ui.checkbox(&mut form.archived, "归档项目（不在侧栏显示，可随时恢复）");
                }
                if !form.error.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(theme::danger(), &form.error);
                }
                ui.add_space(10.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if editing_id.is_some() {
                        if ui_kit::button(
                            ui,
                            "删除项目",
                            Some(Icon::Trash2),
                            ButtonVariant::GhostDanger,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            delete = true;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "保存",
                            None,
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            submit = true;
                        }
                        if ui_kit::button(
                            ui,
                            "取消",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            keep = false;
                        }
                    });
                });
            });
        if modal.backdrop_response.clicked() {
            keep = false;
        }

        if submit {
            match self.save_project_form(&mut form) {
                Ok(()) => keep = false,
                Err(message) => form.error = message,
            }
        }
        let move_allowed = (move_up && can_move_up) || (move_down && can_move_down);
        if move_allowed {
            if let Some(id) = editing_id.clone() {
                let direction = if move_up { "up" } else { "down" };
                match self.core.move_project(&id, direction) {
                    Ok(()) => {
                        self.refresh();
                        self.toast("项目顺序已更新", ToastTone::Success);
                    }
                    Err(error) => form.error = error.0,
                }
            }
        }
        if delete {
            if let Some(id) = editing_id {
                self.project_delete_confirm = Some(id);
            }
        }
        if keep {
            self.project_form = Some(form);
        }
    }

    fn show_search(&mut self, ctx: &Context) {
        if !self.search_open {
            return;
        }
        let focus = self.focus_search;
        let mut query = self.search_query.clone();
        let results = self.search_results.clone();
        let projects = self.projects.clone();
        let archived = self.archived_projects.clone();
        let mut close = false;
        let mut open_id: Option<String> = None;
        if !results.is_empty() {
            let (up, down, enter) = ctx.input(|input| {
                (
                    input.key_pressed(egui::Key::ArrowUp),
                    input.key_pressed(egui::Key::ArrowDown),
                    input.key_pressed(egui::Key::Enter),
                )
            });
            if down {
                self.search_selected = (self.search_selected + 1) % results.len();
            }
            if up {
                self.search_selected =
                    (self.search_selected + results.len() - 1) % results.len();
            }
            if enter {
                let index = self.search_selected.min(results.len() - 1);
                open_id = Some(results[index].id.clone());
            }
        }
        let selected_index = self.search_selected.min(results.len().saturating_sub(1));
        let hovered_previous = self.search_hovered.clone();
        let mut hovered_now: Option<String> = None;
        let mut heading_id = Id::NULL;

        let modal = egui::Modal::new(Id::unique("tm_search_modal"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(640.0);
                ui.horizontal(|ui| {
                    let heading = ui.label(
                        RichText::new("搜索任务")
                            .font(ui_kit::display(23.0))
                            .color(theme::fg()),
                    );
                    heading_id = heading.id;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "关闭",
                            Some(Icon::X),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                let resp = ui_kit::text_input_limited(
                    ui,
                    Id::unique("tm_search_input"),
                    &mut query,
                    "搜索标题、内容、客户、备注或项目名…",
                    f32::INFINITY,
                    MAX_SEARCH_QUERY_CHARS,
                )
                .labelled_by(heading_id);
                if focus {
                    resp.request_focus();
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("搜索范围：全部任务（不受当前视图和项目筛选影响）")
                        .size(11.5)
                        .color(theme::faint()),
                );
                ui.add_space(6.0);
                if query.trim().is_empty() {
                    ui.label(
                        RichText::new("输入关键词开始搜索")
                            .size(12.5)
                            .color(theme::muted()),
                    );
                } else if results.is_empty() {
                    ui.label(
                        RichText::new("没有找到匹配任务")
                            .size(12.5)
                            .color(theme::muted()),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "找到 {} 个任务 · ↑/↓ 选择 · Enter 打开",
                            results.len()
                        ))
                        .size(11.5)
                        .color(theme::muted()),
                    );
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .max_height(380.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, task) in results.iter().enumerate() {
                                let selected = index == selected_index;
                                let project_name = task
                                    .project_id
                                    .as_ref()
                                    .and_then(|id| {
                                        projects
                                            .iter()
                                            .find(|p| &p.id == id)
                                            .or_else(|| archived.iter().find(|p| &p.id == id))
                                    })
                                    .map(|p| p.name.clone());
                                let hovered = hovered_previous.as_deref() == Some(task.id.as_str());
                                let frame = Frame::new()
                                    .fill(if selected {
                                        theme::primary_soft()
                                    } else if hovered {
                                        theme::surface_hover()
                                    } else {
                                        theme::surface()
                                    })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if selected {
                                            theme::primary()
                                        } else {
                                            theme::border()
                                        },
                                    ))
                                    .corner_radius(12.0)
                                    .inner_margin(Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                                            let title_job = highlighted_layout_job(
                                                &task.title,
                                                &query,
                                                ui_kit::medium(13.5),
                                                theme::fg(),
                                                ui.available_width().max(200.0),
                                                1,
                                            );
                                            ui.add(egui::Label::new(egui::WidgetText::LayoutJob(
                                                title_job.into(),
                                            )));
                                            let (fg, bg) = status_badge_colors(task.status);
                                            badge(ui, task.status.label(), fg, bg);
                                            if let Some(name) = project_name {
                                                badge(
                                                    ui,
                                                    &name,
                                                    theme::muted(),
                                                    theme::surface_soft(),
                                                );
                                            }
                                            if let Some(client) = task
                                                .client
                                                .as_deref()
                                                .filter(|c| !c.trim().is_empty())
                                            {
                                                badge(
                                                    ui,
                                                    client,
                                                    theme::muted(),
                                                    theme::surface_soft(),
                                                );
                                            }
                                            let due = format_due_label(
                                                task.due_date.as_deref(),
                                                task.due_time.as_deref(),
                                                now_local(),
                                            );
                                            let (due_fg, _, _, _) = due_palette(due.tone);
                                            ui.label(
                                                RichText::new(due.text)
                                                    .size(11.5)
                                                    .color(due_fg),
                                            );
                                            if !task.screenshots.is_empty() {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "截图 {}",
                                                        task.screenshots.len()
                                                    ))
                                                    .size(11.5)
                                                    .color(theme::muted()),
                                                );
                                            }
                                        });
                                        let source = if !task.content.trim().is_empty() {
                                            task.content.trim()
                                        } else if !task.notes.trim().is_empty() {
                                            task.notes.trim()
                                        } else {
                                            ""
                                        };
                                        if !source.is_empty() {
                                            ui.add_space(3.0);
                                            let snippet = search_snippet(source);
                                            let job = highlighted_layout_job(
                                                &snippet,
                                                &query,
                                                ui_kit::font(12.0),
                                                theme::muted(),
                                                ui.available_width(),
                                                2,
                                            );
                                            ui.add(egui::Label::new(egui::WidgetText::LayoutJob(
                                                job.into(),
                                            ))
                                            .wrap());
                                        }
                                    });
                                let row_response = ui.interact(
                                    frame.response.rect,
                                    ui.make_persistent_id(("tm_search_result", task.id.as_str())),
                                    Sense::click(),
                                );
                                if selected {
                                    row_response.scroll_to_me(Some(Align::Center));
                                }
                                if row_response.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    hovered_now = Some(task.id.clone());
                                }
                                row_response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::accesskit::Role::Button,
                                        true,
                                        &task.title,
                                    )
                                });
                                let row_response = row_response.accessible_name(task.title.clone());
                                if row_response.clicked() {
                                    open_id = Some(task.id.clone());
                                }
                                ui.add_space(6.0);
                                let _ = index;
                            }
                        });
                }
                ui.add_space(8.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(8.0);
                ui.label(
                    RichText::new("↑/↓ 选择 · Enter 打开 · Esc 关闭")
                        .size(11.5)
                        .color(theme::faint()),
                );
            });

        if query != self.search_query {
            self.search_query = query;
            self.search_results = self
                .core
                .search_tasks(&self.search_query)
                .unwrap_or_default();
            self.search_selected = 0;
            self.search_hovered = None;
        } else {
            self.search_hovered = hovered_now;
        }
        self.focus_search = false;
        if let Some(id) = open_id {
            self.search_open = false;
            self.open_task(&id);
        }
        if close || modal.backdrop_response.clicked() {
            self.search_open = false;
        }
    }

    fn show_toast(&mut self, ctx: &Context) {
        if self
            .toast_msg
            .as_ref()
            .is_some_and(|toast| Instant::now() >= toast.until)
        {
            self.toast_msg = None;
        }
        let Some(toast) = self.toast_msg.as_ref() else {
            return;
        };
        let text = toast.text.clone();
        let tone = toast.tone;
        let show_undo = toast.show_undo;
        let (bg, fg) = match tone {
            ToastTone::Success => (theme::primary(), theme::primary_fg()),
            ToastTone::Error => (theme::danger(), theme::danger_fg()),
            ToastTone::Info => (theme::fg(), theme::surface()),
        };
        let has_undo = show_undo && !self.undo_tokens.is_empty();
        let mut undo_clicked = false;
        egui::Area::new(Id::unique("tm_toast"))
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -24.0))
            .order(egui::Order::Tooltip)
            .interactable(has_undo)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(bg)
                    .corner_radius(14.0)
                    .shadow(ui_kit::shadow_strong())
                    .inner_margin(Margin::symmetric(16, 11))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(
                                RichText::new(&text)
                                    .size(13.0)
                                    .family(ui_kit::medium_family())
                                    .color(fg),
                            );
                            if has_undo
                                && ui_kit::button(
                                    ui,
                                    "撤销",
                                    None,
                                    ButtonVariant::Secondary,
                                    ButtonSize::Xs,
                                )
                                .clicked()
                            {
                                undo_clicked = true;
                            }
                        });
                    });
            });
        if undo_clicked {
            self.do_undo();
        }
    }
}

impl Drop for MainUi {
    fn drop(&mut self) {
        // 应用退出时撤销窗口结束：保留删除结果并清理待删任务截图。
        self.core.undo_dispose();
    }
}

// ---------------- 自由函数 ----------------

pub(crate) fn resolve_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TASKMIND_DATA_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("TaskMind");
        }
    }
    PathBuf::from("TaskMindData")
}

fn new_project_form(project: Option<&Project>) -> ProjectForm {
    match project {
        Some(project) => ProjectForm {
            id: Some(project.id.clone()),
            name: project.name.clone(),
            color: project.color.clone(),
            pinned: project.pinned,
            archived: project.archived_at.is_some(),
            archived_initial: project.archived_at.is_some(),
            error: String::new(),
            focus_name: true,
        },
        None => ProjectForm {
            id: None,
            name: String::new(),
            color: PROJECT_COLORS[0].to_string(),
            pinned: false,
            archived: false,
            archived_initial: false,
            error: String::new(),
            focus_name: true,
        },
    }
}

fn project_badge_item(ui: &mut Ui, project: &Project) {
    let label = project.name.clone();
    let font_id = ui_kit::font(11.5);
    let text_w = ui_kit::measure_text(ui, &label, font_id.clone()).x;
    let width = (text_w + 30.0).min(220.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 11.0, theme::surface_soft());
    painter.rect_stroke(
        rect,
        11.0,
        Stroke::new(1.0, theme::border()),
        StrokeKind::Inside,
    );
    painter.circle_filled(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        3.8,
        parse_color(&project.color),
    );
    let galley = ui_kit::layout_job_single_or_wrapped(
        ui,
        &label,
        font_id,
        theme::muted(),
        (width - 26.0).max(10.0),
        1,
        None,
    );
    painter.galley(
        Pos2::new(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        theme::muted(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &label)
    });
}

fn client_badge_item(ui: &mut Ui, client: &str) {
    let label = truncate_chars(client, 18);
    let font_id = ui_kit::font(11.5);
    let text_w = ui_kit::measure_text(ui, &label, font_id.clone()).x;
    let width = (text_w + 32.0).min(260.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 11.0, theme::surface_soft());
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        Vec2::splat(13.0),
    );
    ui_kit::paint_icon(painter, Icon::UserRound, icon_rect, theme::muted(), 1.25);
    painter.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label.clone(),
        font_id,
        theme::muted(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &label)
    });
}

fn detail_section_header(ui: &mut Ui, icon: Option<Icon>, label: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        if let Some(icon) = icon {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            ui_kit::paint_icon(ui.painter(), icon, rect, theme::primary(), 1.4);
        }
        ui.label(
            RichText::new(label)
                .size(14.0)
                .family(ui_kit::bold_family())
                .color(theme::fg()),
        );
    });
}

fn detail_repeat_card(
    ui: &mut Ui,
    rule: RepeatRule,
    next_task: Option<&Task>,
    next_task_id: Option<&str>,
    open_next: &mut Option<String>,
) {
    Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(12.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui_kit::paint_icon(ui.painter(), Icon::Repeat, rect, theme::muted(), 1.3);
                ui_kit::text(ui, "重复", 11.0, true, theme::muted());
            });
            ui.add_space(8.0);
            ui_kit::text(ui, rule.label(), 14.0, false, theme::fg());
            ui.add_space(4.0);
            if let Some(next) = next_task {
                ui.label(
                    RichText::new(format!("下一次任务：{}", next.title))
                        .size(12.5)
                        .color(theme::fg()),
                );
                ui.add_space(4.0);
                if ui_kit::button(
                    ui,
                    "查看下一次任务",
                    None,
                    ButtonVariant::Secondary,
                    ButtonSize::Xs,
                )
                .clicked()
                {
                    *open_next = Some(next.id.clone());
                }
            } else if next_task_id.is_some() {
                ui.label(
                    RichText::new("下一次任务已被删除")
                        .size(12.0)
                        .color(theme::danger()),
                );
            } else {
                ui_kit::text(
                    ui,
                    "完成后会自动生成下一次任务",
                    12.0,
                    false,
                    theme::muted(),
                );
            }
        });
}

fn detail_timestamp_text(ui: &mut Ui, value: impl Into<String>) -> egui::Response {
    ui.add(
        egui::Label::new(RichText::new(value.into()).size(13.5).color(theme::fg()))
            .extend(),
    )
}

fn detail_snooze_card(
    ui: &mut Ui,
    task: &Task,
    snooze_action: &mut Option<Option<SnoozeOption>>,
) {
    Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(12.0)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui_kit::paint_icon(ui.painter(), Icon::Bell, rect, theme::muted(), 1.3);
                ui_kit::text(ui, "稍后提醒", 11.0, true, theme::muted());
            });
            if let Some(until) = &task.snooze_until {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui_kit::text(
                        ui,
                        format!("已设置：{}", format_short_date_time(Some(until))),
                        12.0,
                        false,
                        theme::fg(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "清除稍后",
                            None,
                            ButtonVariant::Ghost,
                            ButtonSize::Xs,
                        )
                        .clicked()
                        {
                            *snooze_action = Some(None);
                        }
                    });
                });
            }
            if matches!(task.status, TaskStatus::Todo | TaskStatus::InProgress) {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for option in [
                        SnoozeOption::TenMinutes,
                        SnoozeOption::OneHour,
                        SnoozeOption::Tomorrow,
                    ] {
                        if ui_kit::button(
                            ui,
                            option.label(),
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Xs,
                        )
                        .clicked()
                        {
                            *snooze_action = Some(Some(option));
                        }
                    }
                });
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new("到时间会重新触发通知；挂起和已完成的任务不会提醒。")
                            .size(11.5)
                            .color(theme::muted()),
                    )
                    .wrap(),
                );
            }
        });
}

fn view_icon(view: TaskView) -> Icon {
    match view {
        TaskView::Today => Icon::CalendarDays,
        TaskView::AllOpen => Icon::Inbox,
        TaskView::InProgress => Icon::Play,
        TaskView::Completed => Icon::Check,
        TaskView::Suspended => Icon::Pause,
    }
}

fn status_palette(status: TaskStatus) -> (Color32, Color32, Color32, Color32) {
    let t = theme::tone(status_tone(status));
    (t.dot, t.fg, t.bg, t.border)
}

fn due_palette(tone: DueTone) -> (Color32, Color32, Option<Color32>, Icon) {
    match tone {
        DueTone::Overdue => {
            let t = theme::tone(theme::Tone::Danger);
            (t.fg, t.bg, Some(t.border), Icon::AlertTriangle)
        }
        DueTone::Today => {
            let t = theme::tone(theme::Tone::Warning);
            (t.fg, t.bg, Some(t.border), Icon::CalendarDays)
        }
        DueTone::Soon => {
            let t = theme::tone(theme::Tone::Info);
            (t.fg, t.bg, Some(t.border), Icon::CalendarDays)
        }
        DueTone::Normal => (
            theme::muted(),
            theme::surface_soft(),
            Some(theme::border()),
            Icon::CalendarDays,
        ),
        DueTone::None => (theme::muted(), Color32::TRANSPARENT, None, Icon::Clock),
    }
}

fn paint_count_badge(
    painter: &egui::Painter,
    right_center: Pos2,
    count: i64,
    active: bool,
) -> f32 {
    let text = count.to_string();
    let font_id = ui_kit::medium(10.5);
    let tw = painter
        .layout_no_wrap(text.clone(), font_id.clone(), Color32::WHITE)
        .size()
        .x;
    let w = if active { (tw + 13.0).max(20.0) } else { tw + 4.0 };
    let rect = Rect::from_center_size(
        Pos2::new(right_center.x - w * 0.5, right_center.y),
        Vec2::new(w, 19.0),
    );
    let fg = if active {
        painter.rect_filled(rect, 9.5, theme::primary());
        theme::primary_fg()
    } else if count > 0 {
        theme::muted()
    } else {
        theme::faint()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font_id,
        fg,
    );
    w
}

fn sidebar_nav_item(
    ui: &mut Ui,
    width: f32,
    label: &str,
    count: Option<i64>,
    active: bool,
    icon: Option<Icon>,
    dot: Option<Color32>,
    pinned: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 11.0, theme::primary_soft());
        painter.rect_stroke(
            rect,
            11.0,
            Stroke::new(1.0, ui_kit::fade(theme::primary(), 0.16)),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, 11.0, theme::surface());
    }
    let text_color = if active {
        theme::primary()
    } else if hovered {
        theme::fg()
    } else {
        theme::muted()
    };
    let icon_color = if active {
        theme::primary()
    } else if hovered {
        theme::fg()
    } else {
        theme::muted()
    };
    let label_x;
    if let Some(color) = dot {
        painter.circle_filled(Pos2::new(rect.left() + 20.0, rect.center().y), 4.5, color);
        label_x = rect.left() + 34.0;
    } else if let Some(icon) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 23.0, rect.center().y),
            Vec2::splat(17.0),
        );
        if active {
            ui_kit::paint_icon_fill(painter, icon, icon_rect, icon_color);
        } else {
            ui_kit::paint_icon(painter, icon, icon_rect, icon_color, 1.4);
        }
        label_x = rect.left() + 42.0;
    } else {
        label_x = rect.left() + 14.0;
    }
    painter.text(
        Pos2::new(label_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        if active {
            ui_kit::medium(13.5)
        } else {
            ui_kit::font(13.5)
        },
        text_color,
    );
    let mut right = rect.right() - 12.0;
    if let Some(count) = count {
        let w = paint_count_badge(painter, Pos2::new(right, rect.center().y), count, active);
        right -= w + 4.0;
    }
    if pinned {
        let pin_rect = Rect::from_center_size(
            Pos2::new(right - 6.0, rect.center().y),
            Vec2::splat(13.0),
        );
        ui_kit::paint_icon(painter, Icon::Pin, pin_rect, theme::primary(), 1.2);
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label)
    });
    response.accessible_name(label.to_string())
}

fn sidebar_project_row(
    ui: &mut Ui,
    width: f32,
    project: &Project,
    active: bool,
    archived: bool,
) -> (bool, bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let edit_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 34.0, rect.center().y - 14.0),
        Vec2::splat(28.0),
    );
    let edit_response = ui.interact(
        edit_rect,
        ui.scope_id().with(("project_edit", project.id.as_str())),
        Sense::click(),
    );
    let hovered = response.hovered() || edit_response.hovered();
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 11.0, theme::primary_soft());
        painter.rect_stroke(
            rect,
            11.0,
            Stroke::new(1.0, ui_kit::fade(theme::primary(), 0.16)),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, 11.0, theme::surface());
    }
    let text_color = if archived {
        ui_kit::fade(theme::muted(), 0.78)
    } else if active {
        theme::fg()
    } else if hovered {
        theme::fg()
    } else {
        theme::muted()
    };
    let dot_color = if archived {
        ui_kit::fade(parse_color(&project.color), 0.55)
    } else {
        parse_color(&project.color)
    };
    painter.circle_filled(Pos2::new(rect.left() + 20.0, rect.center().y), 4.5, dot_color);
    let label_x = rect.left() + 34.0;
    let reserve_right = if archived { 38.0 } else { 34.0 };
    let mut right = rect.right() - reserve_right;
    if !archived {
        let count = project.open_task_count;
        let w = paint_count_badge(painter, Pos2::new(right, rect.center().y), count, active);
        right -= w + 4.0;
        if project.pinned {
            let pin_rect = Rect::from_center_size(
                Pos2::new(right - 6.0, rect.center().y),
                Vec2::splat(13.0),
            );
            ui_kit::paint_icon(painter, Icon::Pin, pin_rect, theme::primary(), 1.2);
            right -= 16.0;
        }
    } else {
        let count = project.total_task_count;
        paint_count_badge(painter, Pos2::new(right, rect.center().y), count, false);
    }
    let max_text_w = (right - label_x - 4.0).max(20.0);
    let galley = ui_kit::layout_job_single_or_wrapped(
        ui,
        &project.name,
        if active || archived {
            ui_kit::font(if archived { 12.5 } else { 13.5 })
        } else {
            ui_kit::font(13.5)
        },
        text_color,
        max_text_w,
        1,
        None,
    );
    painter.galley(
        Pos2::new(label_x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
    if !archived && (hovered || edit_response.hovered()) {
        painter.rect_filled(edit_rect, 8.0, theme::surface_hover());
        let icon_rect = Rect::from_center_size(edit_rect.center(), Vec2::splat(14.0));
        ui_kit::paint_icon(painter, Icon::Pencil, icon_rect, theme::muted(), 1.3);
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &project.name)
    });
    let response = response.accessible_name(project.name.clone());
    let edit_response = if !archived {
        edit_response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::accesskit::Role::Button,
                true,
                format!("编辑项目：{}", project.name),
            )
        });
        edit_response
            .accessible_name(format!("编辑项目：{}", project.name))
            .on_hover_text("编辑项目")
    } else {
        edit_response
    };
    let edit_clicked = !archived && edit_response.clicked();
    let clicked = response.clicked() && !edit_clicked;
    (clicked, edit_clicked)
}

fn dashed_project_button(ui: &mut Ui, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let hovered = response.hovered();
    let fill = if hovered {
        theme::surface()
    } else {
        Color32::TRANSPARENT
    };
    let stroke = Stroke::new(
        1.0,
        if hovered {
            theme::primary()
        } else {
            theme::border_strong()
        },
    );
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, 12.0, fill);
    }
    ui_kit::paint_dashed_rounded_rect(painter, rect.shrink(0.5), 12.0, stroke);
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Vec2::splat(14.0),
    );
    let color = if hovered { theme::fg() } else { theme::muted() };
    ui_kit::paint_icon(painter, Icon::Plus, icon_rect, color, 1.35);
    painter.text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        "新建第一个项目",
        ui_kit::font(11.0),
        color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::Button,
            true,
            "新建第一个项目",
        )
    });
    response.accessible_name("新建第一个项目".to_string())
}

fn sidebar_archive_toggle(ui: &mut Ui, width: f32, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter().rect_filled(rect, 8.0, theme::surface());
    }
    let color = if hovered { theme::fg() } else { theme::muted() };
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(12.0),
    );
    ui_kit::paint_icon(ui.painter(), Icon::Archive, icon_rect, color, 1.2);
    ui.painter().text(
        Pos2::new(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        ui_kit::font(11.0),
        color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label)
    });
    response.accessible_name(label.to_string())
}

fn draw_task_card(
    ui: &mut Ui,
    task: &Task,
    project: Option<&Project>,
    selection_mode: bool,
    selected: bool,
) -> Option<CardEvent> {
    let mut event: Option<CardEvent> = None;
    let width = ui.available_width();
    let inner_left = 20.0_f32;
    let inner_right = 20.0_f32;
    let inner_top = 18.0_f32;
    let inner_bottom = 18.0_f32;
    let inner_width = (width - inner_left - inner_right).max(40.0);
    let actions = actions_for(task.status);
    let show_actions = !selection_mode;

    let action_specs: Vec<(TaskAction, Icon, bool)> = match task.status {
        TaskStatus::Todo => vec![
            (TaskAction::Start, Icon::Play, true),
            (TaskAction::Suspend, Icon::Pause, false),
            (TaskAction::Complete, Icon::Check, false),
        ],
        TaskStatus::InProgress => vec![
            (TaskAction::Complete, Icon::Check, true),
            (TaskAction::Suspend, Icon::Pause, false),
        ],
        TaskStatus::Suspended => vec![
            (TaskAction::Resume, Icon::RotateCcw, true),
            (TaskAction::Complete, Icon::Check, false),
        ],
        TaskStatus::Done => vec![(TaskAction::Restore, Icon::RotateCcw, true)],
    };
    let _ = actions;
    let action_heights = 32.0_f32;
    let actions_width = if show_actions {
        let mut total = 0.0;
        for (action, _, _) in &action_specs {
            total += ui_kit::button_width(ui, action.label(), Some(icon_for_action(*action)), ButtonSize::Sm);
        }
        total += 4.0 * (action_specs.len().saturating_sub(1)) as f32;
        total
    } else {
        0.0
    };
    let gap_between = if show_actions { 16.0 } else { 0.0 };
    let left_width = (inner_width - actions_width - gap_between).max(80.0);

    let title_font = if task.status == TaskStatus::Done {
        ui_kit::bold(15.5)
    } else {
        ui_kit::bold(15.5)
    };
    let title_color = if task.status == TaskStatus::Done {
        theme::muted()
    } else {
        theme::fg()
    };
    let checkbox_w = if selection_mode { 28.0 } else { 0.0 };
    let project_pill_w = project
        .map(|project| {
            ui_kit::measure_text(ui, &project.name, ui_kit::font(12.0)).x + 20.0
        })
        .unwrap_or(0.0);
    let client_text = task
        .client
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    let client_w = client_text
        .map(|value| {
            let shown = truncate_chars(value, 16);
            ui_kit::measure_text(ui, &shown, ui_kit::font(12.0)).x + 20.0
        })
        .unwrap_or(0.0);
    let gaps_inline = 8.0 * ((project.is_some() as u8 + client_text.is_some() as u8) as f32);
    let title_max_w = (left_width - checkbox_w - project_pill_w - client_w - gaps_inline - if project.is_some() || client_text.is_some() { 0.0 } else { 0.0 }).max(50.0);

    if let Some(project) = project {
        let _ = project;
    }
    let title_galley = ui_kit::layout_job_single_or_wrapped(
        ui,
        &task.title,
        title_font.clone(),
        title_color,
        title_max_w,
        1,
        None,
    );
    let content_galley = if task.content.trim().is_empty() {
        None
    } else {
        Some(ui_kit::layout_job_single_or_wrapped(
            ui,
            task.content.trim(),
            ui_kit::font(13.0),
            theme::muted(),
            left_width,
            2,
            Some(20.0),
        ))
    };
    let due = format_due_label(
        task.due_date.as_deref(),
        task.due_time.as_deref(),
        now_local(),
    );
    let (due_fg, due_bg, due_border, due_icon) = due_palette(due.tone);
    let (dot_color, status_fg, status_bg, status_border) = status_palette(task.status);
    let checklist_done = task.checklist.iter().filter(|item| item.done).count();
    let time_text = if task.status == TaskStatus::Done {
        task.completed_at
            .as_deref()
            .map(|at| format!("完成于 {}", format_short_date_time(Some(at))))
    } else if task.status == TaskStatus::Suspended {
        task.suspended_at
            .as_deref()
            .map(|at| format!("挂起于 {}", format_short_date_time(Some(at))))
    } else {
        None
    };

    // Measure badges to wrap into rows.
    let badge_font = ui_kit::font(11.5);
    let mut badge_items: Vec<(String, Option<Icon>, Color32, Color32, Option<Color32>, Option<Color32>)> = Vec::new();
    badge_items.push((
        task.status.label().to_string(),
        None,
        status_fg,
        status_bg,
        Some(status_border),
        Some(dot_color),
    ));
    badge_items.push((due.text.clone(), Some(due_icon), due_fg, due_bg, due_border, None));
    if !task.screenshots.is_empty() {
        badge_items.push((
            task.screenshots.len().to_string(),
            Some(Icon::Image),
            theme::muted(),
            Color32::TRANSPARENT,
            Some(theme::border()),
            None,
        ));
    }
    if !task.checklist.is_empty() {
        badge_items.push((
            format!("{}/{}", checklist_done, task.checklist.len()),
            Some(Icon::ListChecks),
            theme::muted(),
            Color32::TRANSPARENT,
            Some(theme::border()),
            None,
        ));
    }
    let mut badge_rows: Vec<Vec<usize>> = Vec::new();
    let mut current_row: Vec<usize> = Vec::new();
    let mut current_w = 0.0_f32;
    let mut badge_widths = Vec::new();
    for (label, icon, _fg, _bg, _border, dot) in &badge_items {
        let tw = ui_kit::measure_text(ui, label, badge_font.clone()).x;
        if dot.is_some() {
            badge_widths.push(30.0 + tw);
        } else if icon.is_some() {
            let gap = if label.is_empty() { 0.0 } else { 4.0 };
            badge_widths.push(16.0 + tw + 12.0 + gap);
        } else {
            badge_widths.push(16.0 + tw);
        }
    }
    for (index, width_item) in badge_widths.iter().enumerate() {
        let extra = if current_row.is_empty() { 0.0 } else { 8.0 };
        if !current_row.is_empty() && current_w + extra + width_item > left_width {
            badge_rows.push(std::mem::take(&mut current_row));
            current_w = 0.0;
        }
        let extra = if current_row.is_empty() { 0.0 } else { 8.0 };
        current_w += extra + width_item;
        current_row.push(index);
    }
    if !current_row.is_empty() {
        badge_rows.push(current_row);
    }
    let mut badge_with_time = badge_rows.clone();
    if let Some(time_text) = &time_text {
        let tw = ui_kit::measure_text(ui, time_text, badge_font.clone()).x;
        let last_w: f32 = badge_with_time
            .last()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(i, index)| badge_widths[*index] + if i > 0 { 8.0 } else { 0.0 })
                    .sum()
            })
            .unwrap_or(0.0);
        if last_w + 8.0 + tw > left_width {
            badge_with_time.push(vec![usize::MAX]);
        } else if let Some(last) = badge_with_time.last_mut() {
            last.push(usize::MAX);
        } else {
            badge_with_time.push(vec![usize::MAX]);
        }
    }
    let badge_row_h = 20.0_f32;
    let badge_row_gap = 8.0_f32;
    let badge_total_h = badge_with_time.len() as f32 * badge_row_h
        + badge_with_time.len().saturating_sub(1) as f32 * badge_row_gap;

    let title_row_h = 26.0_f32;
    let content_h = content_galley
        .as_ref()
        .map(|galley| 6.0 + galley.size().y)
        .unwrap_or(0.0);
    let left_height = title_row_h + content_h + 12.0 + badge_total_h;
    let content_height = inner_top + left_height.max(action_heights) + inner_bottom;
    let (card_rect, card_response) =
        ui.allocate_exact_size(Vec2::new(width, content_height), Sense::click());
    let hovered = card_response.hovered();
    let hover_t = ui.ctx().animate_bool_with_time(
        card_response.id.with("hover"),
        hovered,
        0.2,
    );
    let draw_rect = card_rect.translate(Vec2::new(0.0, -1.0 * hover_t));
    let border_color = if selected {
        theme::primary()
    } else if hovered {
        theme::border_strong()
    } else {
        theme::border()
    };
    let fill = if task.status == TaskStatus::Done {
        theme::surface_soft()
    } else {
        theme::surface()
    };
    let painter = ui.painter().clone();
    if hovered {
        painter.add(ui_kit::shadow_soft().as_shape(draw_rect, 16.0));
    }
    painter.rect_filled(draw_rect, 16.0, fill);
    if selected {
        painter.rect_stroke(
            draw_rect.expand(1.5),
            17.5,
            Stroke::new(2.0, ui_kit::fade(theme::primary(), 0.25)),
            StrokeKind::Middle,
        );
    }
    painter.rect_stroke(
        draw_rect,
        16.0,
        Stroke::new(1.0, border_color),
        StrokeKind::Inside,
    );
    // status accent bar
    let accent = theme::tone(status_tone(task.status)).dot;
    let accent_rect = Rect::from_min_max(
        Pos2::new(draw_rect.left() + 0.5, draw_rect.top() + 16.0),
        Pos2::new(draw_rect.left() + 3.5, draw_rect.bottom() - 16.0),
    );
    painter.rect_filled(accent_rect, 1.5, ui_kit::fade(accent, 0.82));

    let inner_left_x = draw_rect.left() + inner_left;
    let inner_top_y = draw_rect.top() + inner_top;
    let mut cursor_x = inner_left_x;
    let mut title_x = inner_left_x;
    if selection_mode {
        let check_rect = Rect::from_min_size(
            Pos2::new(inner_left_x, inner_top_y + 2.0),
            Vec2::splat(20.0),
        );
        let check_response = ui.interact(
            check_rect,
            card_response.id.with("select"),
            Sense::click(),
        );
        if check_response.clicked() {
            event = Some(CardEvent::ToggleSelect);
        }
        painter.rect_filled(
            check_rect,
            6.0,
            if selected {
                theme::primary()
            } else {
                theme::surface()
            },
        );
        painter.rect_stroke(
            check_rect,
            6.0,
            Stroke::new(
                1.0,
                if selected {
                    theme::primary()
                } else {
                    theme::border_strong()
                },
            ),
            StrokeKind::Inside,
        );
        if selected {
            ui_kit::paint_icon(
                &painter,
                Icon::Check,
                check_rect.shrink(3.5),
                theme::primary_fg(),
                1.6,
            );
        }
        let label = format!("选择任务 {}", task.title);
        check_response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::accesskit::Role::CheckBox,
                true,
                selected,
                &label,
            )
        });
        let check_response = check_response.accessible_name(label);
        if check_response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        cursor_x += checkbox_w;
        title_x = cursor_x;
    }
    let title_rect = Rect::from_min_size(
        Pos2::new(title_x, inner_top_y),
        Vec2::new(title_galley.size().x.max(24.0), 26.0),
    );
    let title_response = ui.interact(
        title_rect,
        card_response.id.with("title"),
        Sense::click(),
    );
    painter.galley(
        Pos2::new(title_x, inner_top_y + (26.0 - title_galley.size().y) * 0.5),
        title_galley.clone(),
        title_color,
    );
    if task.status == TaskStatus::Done {
        let strike_y = inner_top_y + 13.0 + 1.0;
        painter.hline(
            title_x..=(title_x + title_galley.size().x),
            strike_y,
            Stroke::new(1.0, theme::faint()),
        );
    }
    title_response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &task.title)
    });
    let title_response = title_response.accessible_name(task.title.clone());
    let mut click_within_x = cursor_x + title_galley.size().x + 10.0;
    if let Some(project) = project {
        let label_w = ui_kit::measure_text(ui, &project.name, ui_kit::font(12.0)).x;
        let pill_w = (label_w + 20.0).min(220.0);
        let row_y = inner_top_y + 3.0;
        let pill_rect = Rect::from_min_size(Pos2::new(click_within_x, row_y), Vec2::new(pill_w, 20.0));
        painter.circle_filled(
            Pos2::new(pill_rect.left() + 4.5, pill_rect.center().y),
            3.5,
            parse_color(&project.color),
        );
        let galley = ui_kit::layout_job_single_or_wrapped(
            ui,
            &project.name,
            ui_kit::font(12.0),
            theme::muted(),
            (pill_w - 14.0).max(10.0),
            1,
            None,
        );
        painter.galley(
            Pos2::new(pill_rect.left() + 13.0, pill_rect.center().y - galley.size().y * 0.5),
            galley,
            theme::muted(),
        );
        click_within_x += pill_w + 8.0;
    }
    if let Some(client) = client_text {
        let shown = truncate_chars(client, 16);
        let label_w = ui_kit::measure_text(ui, &shown, ui_kit::font(12.0)).x;
        let pill_w = label_w + 20.0;
        let row_y = inner_top_y + 3.0;
        let pill_rect = Rect::from_min_size(Pos2::new(click_within_x, row_y), Vec2::new(pill_w, 20.0));
        let icon_rect = Rect::from_center_size(
            Pos2::new(pill_rect.left() + 6.0, pill_rect.center().y),
            Vec2::splat(13.0),
        );
        ui_kit::paint_icon(&painter, Icon::UserRound, icon_rect, theme::muted(), 1.25);
        painter.text(
            Pos2::new(pill_rect.left() + 17.0, pill_rect.center().y),
            Align2::LEFT_CENTER,
            shown,
            ui_kit::font(12.0),
            theme::muted(),
        );
    }
    let mut y = inner_top_y + title_row_h;
    if let Some(galley) = &content_galley {
        y += 6.0;
        painter.galley(Pos2::new(inner_left_x, y), galley.clone(), theme::muted());
        y += galley.size().y;
    }
    y += 12.0;
    for row in &badge_with_time {
        let mut x = inner_left_x;
        for index in row {
            if *index == usize::MAX {
                let text = time_text.clone().unwrap_or_default();
                painter.text(
                    Pos2::new(x, y + badge_row_h * 0.5),
                    Align2::LEFT_CENTER,
                    text,
                    badge_font.clone(),
                    theme::muted(),
                );
                x += ui_kit::measure_text(ui, &time_text.clone().unwrap_or_default(), badge_font.clone()).x + 8.0;
                continue;
            }
            let (label, icon, fg, bg, border, dot) = badge_items[*index].clone();
            let row_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(badge_widths[*index], badge_row_h));
            let _ = row_rect;
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            if let Some(dot) = dot {
                ui_kit::dot_pill(
                    &mut child,
                    &label,
                    dot,
                    fg,
                    bg,
                    border,
                    11.5,
                    false,
                );
            } else {
                ui_kit::badge_row_item(&mut child, &label, icon, fg, bg, border);
            }
            x += badge_widths[*index] + 8.0;
        }
        y += badge_row_h + badge_row_gap;
    }

    // action buttons (top right)
    let mut action_clicked: Option<TaskAction> = None;
    if show_actions {
        let mut x = draw_rect.right() - inner_right - actions_width;
        for (action, _icon, primary) in &action_specs {
            let width_button = ui_kit::button_width(
                ui,
                action.label(),
                Some(icon_for_action(*action)),
                ButtonSize::Sm,
            );
            let rect_button = Rect::from_min_size(
                Pos2::new(x, inner_top_y),
                Vec2::new(width_button, action_heights),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect_button)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let resp = ui_kit::button(
                &mut child,
                action.label(),
                Some(icon_for_action(*action)),
                if *primary {
                    ButtonVariant::Soft
                } else {
                    ButtonVariant::Ghost
                },
                ButtonSize::Sm,
            );
            if resp.clicked() {
                action_clicked = Some(*action);
            }
            x += width_button + 4.0;
        }
    }
    let _ = title_font;
    let _ = actions_width;
    let _ = cursor_x;
    let _ = paint_count_badge;

    if let Some(action) = action_clicked {
        event = Some(CardEvent::Action(action));
        card_response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &task.title)
        });
        return event;
    }
    if event.is_none() {
        let clicked = title_response.clicked() || card_response.clicked();
        if clicked {
            let (command, shift) = ui.input(|input| {
                (
                    input.modifiers.command || input.modifiers.ctrl,
                    input.modifiers.shift,
                )
            });
            event = Some(if shift {
                CardEvent::RangeSelect
            } else if selection_mode || command {
                CardEvent::ToggleSelect
            } else {
                CardEvent::Open
            });
        }
    }
    if card_response.hovered() || title_response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    event
}

fn icon_for_action(action: TaskAction) -> Icon {
    match action {
        TaskAction::Start => Icon::Play,
        TaskAction::Suspend => Icon::Pause,
        TaskAction::Complete => Icon::Check,
        TaskAction::Resume | TaskAction::Restore => Icon::RotateCcw,
    }
}

#[cfg(test)]
mod headless_tests {
    use super::*;
    use eframe::egui::accesskit::Role;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;
    use std::path::PathBuf;
    use taskmind_core::models::{CreateTaskInput, TaskStatus};
    use taskmind_core::status::default_view_for_task;

    fn make_ui(data_dir: PathBuf) -> MainUi {
        make_ui_raw(data_dir.clone(), true)
    }

    fn make_ui_raw(data_dir: PathBuf, complete_onboarding: bool) -> MainUi {
        let shared = Arc::new(Shared::default());
        let ball = Arc::new(Mutex::new(BallState::default()));
        let mut ui = MainUi::new_with_data_dir(data_dir, shared, ball);
        if complete_onboarding {
            ui.core
                .settings
                .apply_patch(&taskmind_core::settings::SettingsPatch {
                    onboarding_completed: Some(true),
                    ..Default::default()
                })
                .unwrap();
            ui.refresh();
        }
        ui
    }

    fn make_harness<'a>(ui_state: MainUi) -> Harness<'a, MainUi> {
        Harness::builder()
            .with_size([1240.0, 820.0])
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .with_max_steps(8)
            .with_context_setup(|ctx| install_style(ctx))
            .build_ui_state(|ui, state: &mut MainUi| state.show(ui), ui_state)
    }

    fn wheel_down(harness: &mut Harness<'_, MainUi>, pos: egui::Pos2, delta_y: f32) {
        harness.hover_at(pos);
        harness.step();
        harness
            .input_mut()
            .events
            .push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, delta_y),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            });
        harness.step();
        harness.run_steps(2);
    }

    fn press_ctrl_k(harness: &mut Harness<'_, MainUi>) {
        let modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        harness
            .input_mut()
            .events
            .push(egui::Event::ModifiersChanged(modifiers));
        harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
        harness.step();
        harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::K,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        });
        harness
            .input_mut()
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        harness.run_steps(3);
    }

    fn png_data_url(seed: u8) -> String {
        use base64::Engine as _;
        let image = image::RgbaImage::from_pixel(
            6,
            6,
            image::Rgba([seed, 80, 120, 255]),
        );
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("encode png");
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    #[test]
    fn add_task_with_pasted_image_and_manual_save_is_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            assert!(!buttons.is_empty(), "应有一个添加任务按钮");
            buttons[0].click();
        }
        harness.run_steps(2);
        assert!(harness.state().add_dialog.is_some(), "添加任务对话框应打开");

        let bitmap = egui::ColorImage::filled([8, 8], Color32::from_rgb(10, 20, 30));
        harness
            .input_mut()
            .events
            .push(egui::Event::PasteImage(std::sync::Arc::new(bitmap)));
        harness.step();

        let mut image_visible = false;
        for _ in 0..100 {
            harness.step();
            if harness.query_by_label("1 / 12").is_some() {
                image_visible = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(image_visible, "粘贴的剪贴板图片应出现在添加任务对话框");

        {
            let title = harness.get_by_label("任务名称");
            title.click();
        }
        harness.step();
        {
            let title = harness.get_by_label("任务名称");
            title.type_text("无Key手动任务");
        }
        harness.run_steps(2);

        {
            let submit_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            let submit = submit_buttons.last().expect("提交按钮");
            submit.click();
        }
        harness.run_steps(3);
        assert!(
            harness.state().add_dialog.is_none(),
            "保存成功后应关闭添加任务对话框"
        );

        let tasks = harness.state().core.list_all_tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "无Key手动任务");
        assert_eq!(tasks[0].status, TaskStatus::Todo);
        assert_eq!(tasks[0].screenshots.len(), 1);
        let shot = &tasks[0].screenshots[0];
        assert!(dir.path().join("images").join(&shot.file_name).is_file());
        let thumb = shot.thumb_name.as_ref().expect("缩略图文件名");
        assert!(dir.path().join("images").join(thumb).is_file());
        let today = get_today_string(now_local());
        assert_eq!(harness.state().view, default_view_for_task(&tasks[0], &today));
        assert_eq!(harness.state().counts.all_open, 1);
    }

    #[test]
    fn task_actions_and_sidebar_navigation_are_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let today = get_today_string(now_local());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "流转测试任务".to_string(),
                due_date: Some(today),
                ..Default::default()
            })
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        assert!(harness.query_by_label("流转测试任务").is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "开始")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::InProgress
        );
        assert!(harness.query_by_label("流转测试任务").is_none(), "今日视图只剩未开始任务");

        {
            harness
                .get_by_role_and_label(Role::Button, "进行中")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(harness.state().view, TaskView::InProgress);
        assert!(harness.query_by_label("流转测试任务").is_some());

        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "挂起")
                .collect();
            buttons.last().expect("card suspend button").click();
        }
        harness.run_steps(2);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::Suspended
        );

        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "挂起")
                .collect();
            buttons.last().expect("sidebar suspended view button").click();
        }
        harness.run_steps(2);
        assert_eq!(harness.state().view, TaskView::Suspended);
        {
            harness
                .get_by_role_and_label(Role::Button, "恢复")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::InProgress
        );
        {
            harness
                .get_by_role_and_label(Role::Button, "进行中")
                .click();
        }
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "完成")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::Done
        );
        {
            harness
                .get_by_role_and_label(Role::Button, "已完成")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(harness.state().view, TaskView::Completed);
        {
            harness
                .get_by_role_and_label(Role::Button, "还原")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::InProgress
        );
    }

    #[test]
    fn detail_paste_lightbox_and_delete_screenshot_are_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "截图查看任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        let first = ui_state
            .core
            .add_screenshot(&task.id, &png_data_url(200))
            .unwrap();
        let first_file = dir.path().join("images").join(&first.file_name);
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        {
            harness.get_by_label("截图查看任务").click();
        }
        harness.run_steps(2);
        assert!(harness.state().detail_id.is_some());
        assert!(harness.query_by_label("截图（1）").is_some());

        // 详情打开时注入 Ctrl+V 位图，应追加到当前任务。
        let bitmap = egui::ColorImage::filled([10, 10], Color32::from_rgb(90, 30, 200));
        harness
            .input_mut()
            .events
            .push(egui::Event::PasteImage(std::sync::Arc::new(bitmap)));
        harness.step();
        let mut count = 0usize;
        for _ in 0..120 {
            harness.step();
            count = harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .screenshots
                .len();
            if count == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);
        assert_eq!(count, 2, "详情页粘贴应追加第 2 张截图");
        assert!(harness.query_by_label("截图（2）").is_some());

        wheel_down(&mut harness, egui::pos2(930.0, 500.0), -520.0);
        {
            harness.get_by_label("截图 1").click();
        }
        harness.run_steps(2);
        assert!(harness.state().lightbox.is_some());
        assert!(harness.query_by_label("1 / 2 · 截图预览").is_some());
        assert!(harness.query_by_label("100%").is_some());

        {
            harness.get_by_role_and_label(Role::Button, "+").click();
        }
        harness.run_steps(2);
        assert_eq!(harness.state().lightbox.as_ref().unwrap().zoom, 1.5);
        assert!(harness.query_by_label("150%").is_some());

        {
            harness
                .get_by_role_and_label(Role::Button, "下一张")
                .click();
        }
        harness.run_steps(2);
        assert_eq!(harness.state().lightbox.as_ref().unwrap().index, 1);
        assert_eq!(harness.state().lightbox.as_ref().unwrap().zoom, 1.0);
        assert!(harness.query_by_label("2 / 2 · 截图预览").is_some());

        {
            let close_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "关闭")
                .collect();
            close_buttons.last().expect("lightbox close button").click();
        }
        harness.run_steps(2);
        assert!(harness.state().lightbox.is_none());

        wheel_down(&mut harness, egui::pos2(930.0, 500.0), -520.0);
        {
            harness.get_by_label("删除截图 1").click();
        }
        harness.run_steps(2);
        assert!(harness.state().confirm_delete_screenshot.is_some());
        assert!(harness.query_by_label("删除这张截图？").is_some());

        {
            let delete_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除")
                .collect();
            delete_buttons.last().expect("confirm delete button").click();
        }
        harness.run_steps(2);
        let remaining = harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .unwrap()
            .screenshots;
        assert_eq!(remaining.len(), 1, "确认删除后应删掉第 1 张截图");
        assert!(!first_file.exists(), "删除截图应清理磁盘原图");
        assert!(harness.query_by_label("截图（1）").is_some());
    }

    #[test]
    fn onboarding_is_shown_and_completed_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui_raw(dir.path().to_path_buf(), false);
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        assert!(harness.query_by_label("欢迎使用 TaskMind").is_some());
        assert!(!harness.state().core.settings.public().onboarding_completed);

        {
            harness
                .get_by_role_and_label(Role::Button, "稍后配置")
                .click();
        }
        harness.run_steps(3);
        assert!(harness.state().core.settings.public().onboarding_completed);
        assert!(harness.query_by_label("欢迎使用 TaskMind").is_none());
    }

    #[test]
    fn settings_dialog_saves_notifications_appearance_and_backup_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        assert!(harness.state().settings.open);
        assert!(harness.query_all_by_label("AI 识别").next().is_some());

        {
            harness
                .get_by_role_and_label(Role::Button, "提醒")
                .click();
        }
        harness.run_steps(5);
        {
            harness.get_by_label("开启提醒").click();
        }
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "保存提醒设置")
                .click();
        }
        harness.run_steps(5);
        assert!(!harness
            .state()
            .core
            .settings
            .public()
            .notifications
            .enabled);

        {
            harness
                .get_by_role_and_label(Role::Button, "外观与启动")
                .click();
        }
        harness.run_steps(5);
        {
            let combos: Vec<_> = harness.get_all_by_role(Role::ComboBox).collect();
            combos.last().expect("theme combobox").click();
        }
        harness.run_steps(3);
        {
            let items: Vec<_> = harness.get_all_by_label("深色").collect();
            items.last().expect("dark theme option").click();
        }
        harness.run_steps(3);
        {
            harness.get_by_label("显示桌面浮球").click();
        }
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "保存外观与启动设置")
                .click();
        }
        harness.run_steps(5);
        assert!(!harness.state().core.settings.public().ball.visible);
        assert!(!harness.state().ball.lock().unwrap().visible);
        assert_eq!(
            harness.state().core.settings.public().theme,
            taskmind_core::settings::ThemeMode::Dark
        );
        assert!(crate::theme::dark());

        {
            harness
                .get_by_role_and_label(Role::Button, "数据与备份")
                .click();
        }
        harness.run_steps(5);
        {
            harness
                .get_by_role_and_label(Role::Button, "立即备份")
                .click();
        }
        harness.run_steps(5);
        let backup_path = harness
            .state()
            .core
            .settings
            .public()
            .backup
            .last_backup_path
            .clone()
            .expect("manual backup path");
        assert!(std::path::Path::new(&backup_path).is_file());

        {
            let close_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "关闭")
                .collect();
            close_buttons.last().expect("settings close").click();
        }
        harness.run_steps(2);
        assert!(!harness.state().settings.open);
    }

    #[test]
    fn settings_update_tab_shows_available_release_and_notes_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::Button, "更新")
                .click();
        }
        harness.run_steps(4);
        {
            let state = harness.state_mut();
            state.settings.set_update_result_for_test(
                taskmind_core::models::UpdateCheckResult {
                    ok: true,
                    message: "发现新版本 v0.3.1".to_string(),
                    current_version: "0.3.0".to_string(),
                    latest_version: Some("0.3.1".to_string()),
                    update_available: Some(true),
                    release_name: Some("TaskMind-RS v0.3.1".to_string()),
                    release_url: Some(
                        "https://github.com/ErikeYJ/TaskMind-RS/releases/tag/v0.3.1"
                            .to_string(),
                    ),
                    notes: Some("### 更新说明".to_string()),
                    published_at: None,
                    installer: None,
                    portable: None,
                },
            );
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("发现新版本 v0.3.1").is_some());
        assert!(harness.query_by_label("最新版本：v0.3.1").is_some());
        assert!(harness.query_by_label("### 更新说明").is_some());
        assert!(harness.query_by_label("打开发布页").is_some());

        {
            let state = harness.state_mut();
            state.settings.set_update_result_for_test(
                taskmind_core::models::UpdateCheckResult {
                    ok: true,
                    message: "当前已是最新版本".to_string(),
                    current_version: "0.3.1".to_string(),
                    latest_version: Some("0.3.1".to_string()),
                    update_available: Some(false),
                    release_name: None,
                    release_url: None,
                    notes: None,
                    published_at: None,
                    installer: None,
                    portable: None,
                },
            );
        }
        harness.run_steps(4);
        assert_eq!(
            harness.get_all_by_label("当前已是最新版本").count(),
            1,
            "最新版本提示不应重复显示"
        );
        assert!(harness.query_by_label("打开发布页").is_none());
    }

    #[test]
    fn settings_update_tab_switches_to_restart_button_after_download_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::Button, "更新")
                .click();
        }
        harness.run_steps(4);
        {
            let state = harness.state_mut();
            state.settings.set_update_result_for_test(
                taskmind_core::models::UpdateCheckResult {
                    ok: true,
                    message: "发现新版本 v0.3.3".to_string(),
                    current_version: "0.3.2".to_string(),
                    latest_version: Some("0.3.3".to_string()),
                    update_available: Some(true),
                    release_name: Some("TaskMind-RS v0.3.3".to_string()),
                    release_url: Some(
                        "https://github.com/ErikeYJ/TaskMind-RS/releases/tag/v0.3.3"
                            .to_string(),
                    ),
                    notes: Some("### 更新说明".to_string()),
                    published_at: None,
                    installer: None,
                    portable: None,
                },
            );
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("下载并安装更新").is_some());
        assert!(harness.query_by_label("打开发布页").is_some());
        assert!(harness.query_by_label("重启并安装更新").is_none());

        {
            let state = harness.state_mut();
            state.settings.set_downloaded_update_for_test(
                crate::updater::DownloadedUpdate {
                    version: "0.3.3".to_string(),
                    kind: crate::updater::UpdateAssetKind::Installer,
                    path: std::path::PathBuf::from(
                        r"C:\Temp\TaskMind-update\TaskMind-0.3.3-x64.exe",
                    ),
                },
            );
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("重启并安装更新").is_some());
        assert!(harness.query_by_label("下载并安装更新").is_none());
        assert!(harness
            .query_by_label("v0.3.3 更新已下载，重启后完成安装")
            .is_some());
    }

    #[test]
    fn weekly_report_dialog_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "周报项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "周报完成任务".to_string(),
                project_id: Some(project.id.clone()),
                ..Default::default()
            })
            .unwrap();
        ui_state.core.transition(&task.id, TaskAction::Complete).unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);

        {
            harness
                .get_by_role_and_label(Role::Button, "本周总结")
                .click();
        }
        harness.run_steps(8);
        assert!(harness.state().weekly.open);
        assert!(harness.query_all_by_label("本周工作小结").next().is_some());
        assert!(harness.query_all_by_label("周报完成任务").next().is_some());
        assert!(harness.query_all_by_label("周报项目").next().is_some());

        {
            harness
                .get_by_role_and_label(Role::Button, "上一周")
                .click();
        }
        harness.run_steps(6);
        assert!(harness.query_all_by_label("上周工作小结").next().is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "回到本周")
                .click();
        }
        harness.run_steps(6);
        assert!(harness.query_all_by_label("本周工作小结").next().is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "复制全文")
                .click();
        }
        harness.run_steps(3);
        {
            let close_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "关闭")
                .collect();
            close_buttons.last().expect("weekly close").click();
        }
        harness.run_steps(2);
        assert!(!harness.state().weekly.open);
    }

    #[test]
    fn export_dialog_opens_and_closes_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "待导出任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "导出数据")
                .click();
        }
        harness.run_steps(8);
        assert!(harness.state().export.open);
        assert!(harness.query_all_by_label("导出数据").next().is_some());
        assert!(harness.query_all_by_label("任务 CSV").next().is_some());
        {
            let close_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "关闭")
                .collect();
            close_buttons.last().expect("export close").click();
        }
        harness.run_steps(5);
        assert!(!harness.state().export.open);
    }

    #[test]
    fn detail_snooze_and_checklist_actions_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "详情动作任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .add_checklist_item(&task.id, "第一项")
            .unwrap();
        ui_state
            .core
            .add_checklist_item(&task.id, "第二项")
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("详情动作任务").click();
        }
        harness.run_steps(2);
        assert!(harness.state().detail_id.is_some());

        {
            harness
                .get_by_role_and_label(Role::Button, "10 分钟")
                .click();
        }
        harness.run_steps(2);
        let snoozed = harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .unwrap();
        assert!(snoozed.snooze_until.is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "清除稍后")
                .click();
        }
        harness.run_steps(2);
        assert!(harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .unwrap()
            .snooze_until
            .is_none());

        {
            harness
                .get_by_role_and_label(Role::Button, "下")
                .click();
        }
        harness.run_steps(2);
        let checklist = harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .unwrap()
            .checklist;
        assert_eq!(checklist[0].title, "第二项");
        assert_eq!(checklist[1].title, "第一项");

        {
            let edit_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "改")
                .collect();
            edit_buttons.first().expect("checklist edit").click();
        }
        harness.run_steps(3);
        assert!(harness.state().detail_checklist_editing.is_some());
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::TextInput).collect();
            let edit_input = inputs
                .iter()
                .find(|node| node.value().as_deref() == Some("第二项"))
                .expect("checklist edit input");
            edit_input.focus();
        }
        harness.run_steps(2);
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::TextInput).collect();
            let edit_input = inputs
                .iter()
                .find(|node| node.value().as_deref() == Some("第二项"))
                .expect("checklist edit input");
            edit_input.type_text("（改）");
        }
        harness.run_steps(2);
        {
            let save_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "保存")
                .collect();
            save_buttons.last().expect("checklist rename save").click();
        }
        harness.run_steps(4);
        assert!(harness.state().detail_checklist_editing.is_none());
        let checklist = harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .unwrap()
            .checklist;
        assert_eq!(checklist[0].title, "第二项（改）");
    }

    #[test]
    fn batch_move_project_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "批量项目".to_string(),
                color: Some("#0d9488".to_string()),
            })
            .unwrap();
        let a = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "批量A".to_string(),
                ..Default::default()
            })
            .unwrap();
        let b = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "批量B".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "多选")
                .click();
        }
        harness.run_steps(2);
        {
            harness.get_by_label("选择任务 批量A").click();
        }
        harness.run_steps(2);
        {
            harness.get_by_label("选择任务 批量B").click();
        }
        harness.run_steps(2);
        {
            let combos: Vec<_> = harness.get_all_by_role(Role::ComboBox).collect();
            combos.last().expect("batch project combobox").click();
        }
        harness.run_steps(4);
        {
            let items: Vec<_> = harness.get_all_by_label("批量项目").collect();
            items.last().expect("project option").click();
        }
        harness.run_steps(5);
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&a.id)
                .unwrap()
                .unwrap()
                .project_id
                .as_deref(),
            Some(project.id.as_str())
        );
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&b.id)
                .unwrap()
                .unwrap()
                .project_id
                .as_deref(),
            Some(project.id.as_str())
        );
    }


    #[test]
    fn startup_applies_pending_backup_import_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui = make_ui(dir.path().to_path_buf());
        ui.core
            .create_task(CreateTaskInput {
                title: "备份前任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        let zip_path = dir.path().join("manual-export.zip");
        let result = ui.core.export_backup_to(&zip_path);
        assert!(result.ok, "export backup: {}", result.message);
        ui.core
            .create_task(CreateTaskInput {
                title: "备份后任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(ui.core.list_all_tasks().unwrap().len(), 2);
        drop(ui);

        let staging =
            taskmind_core::backup::stage_import(dir.path(), &zip_path).unwrap();
        taskmind_core::backup::write_pending_import(dir.path(), &staging).unwrap();

        let restored = make_ui(dir.path().to_path_buf());
        let tasks = restored.core.list_all_tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "备份前任务");
        assert!(taskmind_core::backup::apply_pending_import(dir.path()).error.is_none());
    }


    #[test]
    fn add_dialog_suggests_project_from_title_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "华东项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(8);
        {
            let title = harness.get_by_label("任务名称");
            title.click();
        }
        harness.step();
        {
            let title = harness.get_by_label("任务名称");
            title.type_text("华东项目报价单");
        }
        harness.run_steps(2);
        std::thread::sleep(Duration::from_millis(420));
        harness.run_steps(4);
        {
            let submit_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            submit_buttons.last().expect("submit").click();
        }
        harness.run_steps(3);
        let tasks = harness.state().core.list_all_tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].project_id.as_deref(), Some(project.id.as_str()));
    }


    #[test]
    fn settings_ball_size_slider_persists_and_applies_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        assert!(harness.state().settings.open);
        {
            harness
                .get_by_role_and_label(Role::Button, "外观与启动")
                .click();
        }
        harness.run_steps(5);
        assert!(harness
            .query_by_label("当前 88px。拖到屏幕边缘会自动缩小贴边，拖离后恢复大小。")
            .is_some());
        {
            let sliders: Vec<_> = harness.get_all_by_role(Role::Slider).collect();
            assert_eq!(sliders.len(), 1, "外观页应只有浮球大小一个滑杆");
            sliders[0].set_value_accesskit(104.0);
        }
        harness.run_steps(3);
        assert!(
            harness
                .query_by_label("当前 104px。拖到屏幕边缘会自动缩小贴边，拖离后恢复大小。")
                .is_some(),
            "滑杆应更新到 104px（56..=120 步进 8）"
        );
        {
            harness
                .get_by_role_and_label(Role::Button, "保存外观与启动设置")
                .click();
        }
        harness.run_steps(5);
        assert_eq!(harness.state().core.settings.public().ball.size, 104);
        assert_eq!(
            harness
                .state()
                .ball
                .lock()
                .unwrap()
                .configured_size(),
            104
        );
        assert!(harness.state().settings.error_message().is_empty());
        let reloaded = Settings::load(dir.path()).unwrap().public();
        assert_eq!(reloaded.ball.size, 104);
    }

    #[test]
    fn backup_import_confirmation_cancel_and_confirm_headless() {
        let dir = tempfile::tempdir().unwrap();
        let export_dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "备份前任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.refresh();
        let zip_path = export_dir.path().join("backup.zip");
        let exported = ui_state.core.export_backup_to(&zip_path);
        assert!(exported.ok, "export backup: {}", exported.message);

        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::Button, "数据与备份")
                .click();
        }
        harness.run_steps(5);

        let data_dir = dir.path().to_path_buf();
        let marker = data_dir.join("pending-import.json");
        let imports_dir = data_dir.join("imports");
        let staging_is_empty = || {
            std::fs::read_dir(&imports_dir)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true)
        };

        // 选包并校验通过后只弹确认框，不写 pending-import
        {
            let state = harness.state_mut();
            state.settings.begin_import(&data_dir, &zip_path);
        }
        harness.run_steps(8);
        assert!(harness.state().settings.has_pending_import_confirm());
        assert!(!marker.exists(), "确认前不应写入 pending-import");
        assert!(harness
            .query_by_label("导入会替换当前任务、项目和截图数据。")
            .is_some());
        assert!(harness.query_by_label("确认导入").is_some());

        // 取消：清理暂存目录，不写标记，设置页保持打开
        {
            harness
                .get_by_role_and_label(Role::Button, "取消")
                .click();
        }
        harness.run_steps(5);
        assert!(!harness.state().settings.has_pending_import_confirm());
        assert!(!marker.exists());
        assert!(staging_is_empty(), "取消后应清理暂存目录");
        assert!(harness.state().settings.open);

        // Esc 同样取消确认框并保持设置页
        {
            let state = harness.state_mut();
            state.settings.begin_import(&data_dir, &zip_path);
        }
        harness.run_steps(8);
        assert!(harness.state().settings.has_pending_import_confirm());
        harness.key_press(egui::Key::Escape);
        harness.run_steps(3);
        assert!(!harness.state().settings.has_pending_import_confirm());
        assert!(harness.state().settings.open);
        assert!(!marker.exists());
        assert!(staging_is_empty());

        // 确认：写入 pending-import 并提示重启，暂存目录保留供重启导入
        {
            let state = harness.state_mut();
            state.settings.begin_import(&data_dir, &zip_path);
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::Button, "确认导入")
                .click();
        }
        harness.run_steps(5);
        assert!(!harness.state().settings.has_pending_import_confirm());
        assert!(marker.exists(), "确认后应写入 pending-import.json");
        let marker_text = std::fs::read_to_string(&marker).unwrap();
        assert!(marker_text.contains("sourceDir"), "pending marker: {marker_text}");
        assert!(!staging_is_empty(), "待导入暂存目录应保留到重启");
        assert!(harness.state().settings.error_message().is_empty());
        let toast = harness
            .state()
            .toast_msg
            .as_ref()
            .map(|msg| msg.text.clone())
            .unwrap_or_default();
        assert!(
            toast.contains("请退出并重新打开 TaskMind"),
            "应提示重启生效，实际 toast：{toast}"
        );
    }

    #[test]
    fn backup_import_invalid_zip_fails_before_confirm_headless() {
        let dir = tempfile::tempdir().unwrap();
        let export_dir = tempfile::tempdir().unwrap();
        let bad_zip = export_dir.path().join("bad.zip");
        std::fs::write(&bad_zip, b"not a zip archive").unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_all_by_role_and_label(Role::Button, "设置")
                .next()
                .expect("设置按钮")
                .click();
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::Button, "数据与备份")
                .click();
        }
        harness.run_steps(5);
        let data_dir = dir.path().to_path_buf();
        {
            let state = harness.state_mut();
            state.settings.begin_import(&data_dir, &bad_zip);
        }
        harness.run_steps(5);
        assert!(!harness.state().settings.has_pending_import_confirm());
        assert!(harness
            .state()
            .settings
            .error_message()
            .starts_with("导入备份失败"));
        assert!(!data_dir.join("pending-import.json").exists());
        let imports_dir = data_dir.join("imports");
        let empty = std::fs::read_dir(&imports_dir)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(true);
        assert!(empty, "校验失败应清理暂存目录");
    }


    #[test]
    fn add_dialog_inline_new_project_creates_and_selects_headless() {
        let dir = tempfile::tempdir().unwrap();
        let ui_state = make_ui(dir.path().to_path_buf());
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(6);
        assert!(harness.state().add_dialog.is_some());
        {
            let title = harness.get_by_label("任务名称");
            title.click();
        }
        harness.step();
        {
            let title = harness.get_by_label("任务名称");
            title.type_text("内联项目任务");
        }
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "新建项目")
                .collect();
            buttons.last().expect("inline project toggle").click();
        }
        harness.run_steps(3);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.focus();
        }
        harness.run_steps(1);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.type_text("现场项目");
        }
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "创建")
                .collect();
            buttons.last().expect("create project button").click();
        }
        harness.run_steps(4);
        let projects = harness.state().core.list_projects(false).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "现场项目");
        let project_id = projects[0].id.clone();
        assert!(harness.state().add_dialog.is_some(), "创建项目后添加弹窗应保持打开");
        {
            let submit_buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            submit_buttons.last().expect("submit").click();
        }
        harness.run_steps(4);
        assert!(harness.state().add_dialog.is_none(), "保存成功后应关闭添加弹窗");
        let tasks = harness.state().core.list_all_tasks().unwrap();
        assert_eq!(tasks.len(), 1, "标题与已建项目选择应保留");
        assert_eq!(tasks[0].title, "内联项目任务");
        assert_eq!(tasks[0].project_id.as_deref(), Some(project_id.as_str()));

        // 重名项目应在内联表单内提示错误，且不关闭弹窗
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(6);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "新建项目")
                .collect();
            buttons.last().expect("inline project toggle").click();
        }
        harness.run_steps(3);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.focus();
        }
        harness.run_steps(1);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.type_text("现场项目");
        }
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "创建")
                .collect();
            buttons.last().expect("create project button").click();
        }
        harness.run_steps(4);
        assert!(harness.state().add_dialog.is_some());
        assert_eq!(harness.state().core.list_projects(false).unwrap().len(), 1);
        assert!(harness.query_by_label("项目名称已存在").is_some());
    }

    #[test]
    fn project_form_move_up_down_reorders_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let a = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "项目A".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        let b = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "项目B".to_string(),
                color: Some("#0d9488".to_string()),
            })
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "编辑项目：项目B")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.state().project_form.is_some());
        assert!(harness.query_by_label("排序").is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "上移")
                .click();
        }
        harness.run_steps(4);
        let order: Vec<String> = harness
            .state()
            .core
            .list_projects(false)
            .unwrap()
            .into_iter()
            .map(|project| project.id)
            .collect();
        assert_eq!(order, vec![b.id.clone(), a.id.clone()]);
        assert!(harness
            .state()
            .toast_msg
            .as_ref()
            .is_some_and(|toast| toast.text.contains("项目顺序已更新")));
        {
            harness
                .get_by_role_and_label(Role::Button, "下移")
                .click();
        }
        harness.run_steps(4);
        let order: Vec<String> = harness
            .state()
            .core
            .list_projects(false)
            .unwrap()
            .into_iter()
            .map(|project| project.id)
            .collect();
        assert_eq!(order, vec![a.id.clone(), b.id.clone()]);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "取消")
                .collect();
            buttons.last().expect("project cancel").click();
        }
        harness.run_steps(3);
        assert!(harness.state().project_form.is_none());
    }

    #[test]
    fn batch_delete_requires_confirm_and_supports_undo_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "删除A".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "删除B".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "多选")
                .click();
        }
        harness.run_steps(2);
        {
            harness.get_by_label("选择任务 删除A").click();
        }
        harness.run_steps(2);
        {
            harness.get_by_label("选择任务 删除B").click();
        }
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除")
                .collect();
            buttons.last().expect("batch delete button").click();
        }
        harness.run_steps(3);
        assert!(harness.query_by_label("删除选中的任务？").is_some());
        assert!(harness
            .query_by_label("将删除 2 个任务，删除后可在 10 秒内撤销。")
            .is_some());
        assert_eq!(harness.state().core.list_all_tasks().unwrap().len(), 2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "取消")
                .collect();
            buttons.last().expect("batch delete cancel").click();
        }
        harness.run_steps(3);
        assert!(harness.state().batch_delete_confirm.is_none());
        assert_eq!(
            harness.state().core.list_all_tasks().unwrap().len(),
            2,
            "取消确认后任务应保留"
        );

        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除")
                .collect();
            buttons.last().expect("batch delete button").click();
        }
        harness.run_steps(3);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除")
                .collect();
            buttons.last().expect("confirm batch delete").click();
        }
        harness.run_steps(4);
        assert!(harness.state().core.list_all_tasks().unwrap().is_empty());
        assert!(!harness.state().undo_tokens.is_empty());
        let undo_remaining = harness
            .state()
            .undo_until
            .expect("undo deadline")
            .saturating_duration_since(Instant::now());
        assert!(
            undo_remaining >= Duration::from_secs(8),
            "批量删除撤销期应为 10 秒，剩余 {undo_remaining:?}"
        );
        assert!(harness
            .state()
            .toast_msg
            .as_ref()
            .is_some_and(|toast| toast.text.contains("已删除 2 个任务")));
        {
            harness
                .get_by_role_and_label(Role::Button, "撤销")
                .click();
        }
        harness.run_steps(4);
        assert_eq!(harness.state().core.list_all_tasks().unwrap().len(), 2);
        assert!(harness.state().undo_tokens.is_empty());
    }

    #[test]
    fn weekly_summary_override_can_reset_to_default_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "周报重置项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "周报小结任务".to_string(),
                project_id: Some(project.id),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .transition(&task.id, TaskAction::Complete)
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "本周总结")
                .click();
        }
        harness.run_steps(8);
        assert!(harness.query_by_label("本周完成").is_some());
        assert!(harness.query_by_label("恢复默认").is_none());
        let default_summary = {
            let inputs: Vec<_> = harness.get_all_by_role(Role::MultilineTextInput).collect();
            assert!(!inputs.is_empty(), "周报分组小结输入框应存在");
            inputs[0].value().expect("default summary value")
        };
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::MultilineTextInput).collect();
            inputs[0].focus();
        }
        harness.run_steps(1);
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::MultilineTextInput).collect();
            inputs[0].type_text("（自定义）");
        }
        harness.run_steps(5);
        assert!(harness.query_by_label("恢复默认").is_some());
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "恢复默认")
                .collect();
            buttons.first().expect("reset summary button").click();
        }
        harness.run_steps(6);
        assert!(harness.query_by_label("恢复默认").is_none());
        let restored = {
            let inputs: Vec<_> = harness.get_all_by_role(Role::MultilineTextInput).collect();
            inputs[0].value().expect("restored summary value")
        };
        assert_eq!(restored, default_summary, "恢复默认后应回到自动生成的小结");
        assert!(restored.contains("周报小结任务"));
        {
            harness
                .get_by_role_and_label(Role::Button, "自定义范围")
                .click();
        }
        harness.run_steps(6);
        assert!(harness.query_by_label("范围内完成").is_some());
        assert!(harness.query_by_label("恢复默认").is_none());
    }

    #[test]
    fn repeat_task_detail_shows_and_opens_next_occurrence_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let today = get_today_string(now_local());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "重复巡检".to_string(),
                due_date: Some(today),
                repeat_rule: Some(RepeatRule::Daily),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .transition(&task.id, TaskAction::Complete)
            .unwrap();
        let original = ui_state
            .core
            .get_task(&task.id)
            .unwrap()
            .expect("completed original task");
        let next_id = original
            .repeat_next_task_id
            .clone()
            .expect("下次任务 id");
        ui_state.view = TaskView::Completed;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("重复巡检").click();
        }
        harness.run_steps(4);
        assert_eq!(harness.state().detail_id.as_deref(), Some(task.id.as_str()));
        assert!(harness.query_by_label("下一次任务：重复巡检").is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "查看下一次任务")
                .click();
        }
        harness.run_steps(4);
        assert_eq!(
            harness.state().detail_id.as_deref(),
            Some(next_id.as_str()),
            "点击后应打开下一次任务详情"
        );
        assert_eq!(
            harness
                .state()
                .detail_task
                .as_ref()
                .map(|task| task.title.as_str()),
            Some("重复巡检")
        );
    }

    #[test]
    fn checklist_completion_prompts_to_complete_task_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "清单任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .add_checklist_item(&task.id, "步骤一")
            .unwrap();
        ui_state
            .core
            .add_checklist_item(&task.id, "步骤二")
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("清单任务").click();
        }
        harness.run_steps(4);
        assert!(harness.state().detail_id.is_some());
        {
            harness
                .get_by_role_and_label(Role::CheckBox, "切换子项 步骤一")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("全部子项已完成").is_none());
        {
            harness
                .get_by_role_and_label(Role::CheckBox, "切换子项 步骤二")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("全部子项已完成").is_some());
        assert!(harness
            .query_by_label("「清单任务」的所有检查清单子项已勾选，是否将任务标记为完成？")
            .is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "暂不")
                .click();
        }
        harness.run_steps(3);
        assert!(harness.query_by_label("全部子项已完成").is_none());
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::Todo
        );
        // 再次触发完整勾选并确认标记完成
        {
            harness
                .get_by_role_and_label(Role::CheckBox, "切换子项 步骤一")
                .click();
        }
        harness.run_steps(3);
        {
            harness
                .get_by_role_and_label(Role::CheckBox, "切换子项 步骤一")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("全部子项已完成").is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "标记完成")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("全部子项已完成").is_none());
        assert_eq!(
            harness
                .state()
                .core
                .get_task(&task.id)
                .unwrap()
                .unwrap()
                .status,
            TaskStatus::Done
        );
    }

    #[test]
    fn global_search_keyboard_navigation_and_hints_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "搜索项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        let exact = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "键盘".to_string(),
                ..Default::default()
            })
            .unwrap();
        let second = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "键盘 二号".to_string(),
                client: Some("华东客户".to_string()),
                content: Some("消防验收资料".to_string()),
                project_id: Some(project.id.clone()),
                ..Default::default()
            })
            .unwrap();
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        press_ctrl_k(&mut harness);
        assert!(harness.state().search_open);
        assert!(harness
            .query_by_label("搜索范围：全部任务（不受当前视图和项目筛选影响）")
            .is_some());
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "搜索任务");
            input.focus();
        }
        harness.run_steps(1);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "搜索任务");
            input.type_text("消防");
        }
        harness.run_steps(4);
        assert_eq!(harness.state().search_results.len(), 1);
        assert_eq!(harness.state().search_results[0].id, second.id);
        assert_eq!(
            harness.state().search_results[0].client.as_deref(),
            Some("华东客户")
        );
        assert_eq!(
            harness.state().search_results[0].project_id.as_deref(),
            Some(project.id.as_str())
        );
        assert!(harness
            .query_by_label("找到 1 个任务 · ↑/↓ 选择 · Enter 打开")
            .is_some());
        let result_width = harness
            .get_by_role_and_label(Role::Button, "键盘 二号")
            .rect()
            .width();
        assert!(
            result_width >= 540.0,
            "搜索结果卡片应铺满弹窗宽度，实际 {result_width}"
        );

        // Ctrl+K 切换关闭后重新打开会清空查询
        press_ctrl_k(&mut harness);
        assert!(!harness.state().search_open);
        press_ctrl_k(&mut harness);
        assert!(harness.state().search_open);
        assert!(harness.state().search_query.is_empty());
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "搜索任务");
            input.focus();
        }
        harness.run_steps(1);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "搜索任务");
            input.type_text("键盘");
        }
        harness.run_steps(4);
        assert_eq!(harness.state().search_results.len(), 2);
        assert_eq!(harness.state().search_results[0].id, exact.id);
        assert_eq!(harness.state().search_results[1].id, second.id);
        assert_eq!(harness.state().search_selected, 0);
        assert!(harness
            .query_by_label("找到 2 个任务 · ↑/↓ 选择 · Enter 打开")
            .is_some());
        harness.key_press(egui::Key::ArrowDown);
        harness.run_steps(1);
        assert_eq!(harness.state().search_selected, 1);
        harness.key_press(egui::Key::ArrowUp);
        harness.run_steps(1);
        assert_eq!(harness.state().search_selected, 0);
        // 首尾边界循环选择
        harness.key_press(egui::Key::ArrowUp);
        harness.run_steps(1);
        assert_eq!(harness.state().search_selected, 1);
        harness.key_press(egui::Key::ArrowDown);
        harness.run_steps(1);
        assert_eq!(harness.state().search_selected, 0);
        harness.key_press(egui::Key::ArrowDown);
        harness.run_steps(1);
        assert_eq!(harness.state().search_selected, 1);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(4);
        assert!(!harness.state().search_open, "Enter 打开任务后应关闭搜索");
        assert_eq!(
            harness.state().detail_id.as_deref(),
            Some(second.id.as_str()),
            "Enter 应打开当前选中的第二个结果"
        );
    }

    #[test]
    fn task_edit_modal_scroll_and_inline_project_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "编辑表单任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("编辑表单任务").click();
        }
        harness.run_steps(4);
        assert!(harness.state().detail_id.is_some());
        {
            harness
                .get_by_role_and_label(Role::Button, "编辑")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.query_by_label("编辑任务").is_some());
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "新建项目")
                .collect();
            buttons.last().expect("edit inline project toggle").click();
        }
        harness.run_steps(3);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.focus();
        }
        harness.run_steps(1);
        {
            let input = harness.get_by_role_and_label(Role::TextInput, "新建项目");
            input.type_text("编辑新建项目");
        }
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "创建")
                .collect();
            buttons.last().expect("edit create project").click();
        }
        harness.run_steps(4);
        let project = harness
            .state()
            .core
            .list_projects(false)
            .unwrap()
            .into_iter()
            .find(|project| project.name == "编辑新建项目")
            .expect("created project");
        {
            harness
                .get_by_role_and_label(Role::Button, "保存")
                .click();
        }
        harness.run_steps(5);
        let updated = harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .expect("edited task");
        assert_eq!(updated.project_id.as_deref(), Some(project.id.as_str()));
    }

    #[test]
    fn suspended_task_detail_hides_empty_snooze_card_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "挂起详情任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .transition(&task.id, TaskAction::Suspend)
            .unwrap();
        ui_state.view = TaskView::Suspended;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("挂起详情任务").click();
        }
        harness.run_steps(4);
        assert!(harness.state().detail_id.is_some());
        assert!(
            harness.query_by_label("稍后提醒").is_none(),
            "挂起且未设置提醒时不应显示空白稍后提醒卡片"
        );
        assert!(harness.query_by_label("任务内容").is_some());
    }

    #[test]
    fn date_picker_selects_date_and_time_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(8);
        {
            let title = harness.get_by_label("任务名称");
            title.click();
        }
        harness.step();
        {
            let title = harness.get_by_label("任务名称");
            title.type_text("日期选择任务");
        }
        harness.run_steps(2);
        let today = get_today_string(now_local());
        {
            harness
                .get_by_role_and_label(Role::Button, "选择日期")
                .click();
        }
        harness.run_steps(3);
        assert!(
            harness
                .query_all_by_role_and_label(Role::Button, "选择分钟 05")
                .next()
                .is_none(),
            "时间选择器不应在未打开时出现"
        );
        {
            harness
                .get_by_role_and_label(Role::Button, &format!("选择日期 {today}"))
                .click();
        }
        harness.run_steps(3);
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::TextInput).collect();
            assert!(
                inputs
                    .iter()
                    .any(|input| input.value().as_deref() == Some(today.as_str())),
                "选择日期后应写回日期输入框"
            );
        }
        {
            harness
                .get_by_role_and_label(Role::Button, "选择时间")
                .click();
        }
        harness.run_steps(3);
        {
            harness
                .get_by_role_and_label(Role::Button, "选择小时 01")
                .click();
        }
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "选择分钟 05")
                .click();
        }
        harness.run_steps(3);
        {
            let inputs: Vec<_> = harness.get_all_by_role(Role::TextInput).collect();
            assert!(
                inputs
                    .iter()
                    .any(|input| input.value().as_deref() == Some("01:05")),
                "选择小时和分钟后应写回 HH:MM"
            );
        }
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.last().expect("submit").click();
        }
        harness.run_steps(4);
        let tasks = harness.state().core.list_all_tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "日期选择任务");
        assert_eq!(tasks[0].due_date.as_deref(), Some(today.as_str()));
        assert_eq!(tasks[0].due_time.as_deref(), Some("01:05"));
    }

    #[test]
    fn ctrl_and_shift_click_select_tasks_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let mut ids = Vec::new();
        for (title, due) in [
            ("选择任务A", "2099-01-01"),
            ("选择任务B", "2099-01-02"),
            ("选择任务C", "2099-01-03"),
        ] {
            let task = ui_state
                .core
                .create_task(CreateTaskInput {
                    title: title.to_string(),
                    due_date: Some(due.to_string()),
                    ..Default::default()
                })
                .unwrap();
            ids.push(task.id);
        }
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        {
            harness
                .get_by_label("选择任务A")
                .click_modifiers(ctrl);
        }
        harness.run_steps(3);
        assert!(harness.state().selection_mode);
        assert!(harness.state().selected.contains(&ids[0]));
        assert!(harness.state().detail_id.is_none(), "Ctrl+点击不应打开详情");
        let shift = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        {
            harness
                .get_by_label("选择任务C")
                .click_modifiers(shift);
        }
        harness.run_steps(3);
        for id in &ids {
            assert!(
                harness.state().selected.contains(id),
                "Shift+点击应选中锚点到目标之间的全部任务"
            );
        }
        assert!(harness.state().detail_id.is_none());
    }

    #[test]
    fn undo_toast_is_only_attached_to_delete_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui = make_ui(dir.path().to_path_buf());
        let a = ui
            .core
            .create_task(CreateTaskInput {
                title: "撤销A".to_string(),
                ..Default::default()
            })
            .unwrap();
        let b = ui
            .core
            .create_task(CreateTaskInput {
                title: "撤销B".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui.refresh();
        ui.delete_task(&a.id);
        {
            let toast = ui.toast_msg.as_ref().expect("delete toast");
            assert!(toast.show_undo, "删除 Toast 应绑定撤销按钮");
            assert!(ui.undo_tokens.len() == 1);
        }
        ui.run_action(&b.id, TaskAction::Start);
        {
            let toast = ui.toast_msg.as_ref().expect("action toast");
            assert!(!toast.show_undo, "无关操作 Toast 不应携带撤销按钮");
            let remaining = toast.until.saturating_duration_since(Instant::now());
            assert!(
                remaining <= Duration::from_secs(4),
                "普通 Toast 应恢复 3 秒时长，剩余 {remaining:?}"
            );
        }
    }

    #[test]
    fn detail_delete_requires_confirmation_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "删除确认任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("删除确认任务").click();
        }
        harness.run_steps(3);
        {
            harness
                .get_by_role_and_label(Role::Button, "删除")
                .click();
        }
        harness.run_steps(3);
        assert_eq!(harness.state().core.list_all_tasks().unwrap().len(), 1);
        assert!(harness.state().batch_delete_confirm.is_some());
        assert!(harness.query_by_label("删除这个任务？").is_some());
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除")
                .collect();
            buttons.last().expect("confirm delete").click();
        }
        harness.run_steps(4);
        assert!(harness
            .state()
            .core
            .get_task(&task.id)
            .unwrap()
            .is_none());
        assert!(!harness.state().undo_tokens.is_empty());
    }

    #[test]
    fn add_dialog_escape_closes_only_open_dropdown_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(8);
        {
            harness
                .get_by_role_and_label(Role::ComboBox, "未关联项目")
                .click();
        }
        harness.run_steps(3);
        let base_unassigned_buttons = 1; // 侧栏“未关联项目”导航项
        assert!(
            harness
                .query_all_by_role_and_label(Role::Button, "未关联项目")
                .count()
                > base_unassigned_buttons,
            "下拉选项应已展开"
        );
        harness.key_press(egui::Key::Escape);
        harness.run_steps(3);
        assert!(
            harness.state().add_dialog.is_some(),
            "下拉展开时按 Esc 应只关闭下拉，不关闭整个弹窗"
        );
        assert_eq!(
            harness
                .query_all_by_role_and_label(Role::Button, "未关联项目")
                .count(),
            base_unassigned_buttons,
            "Esc 应关闭下拉"
        );
        harness.key_press(egui::Key::Escape);
        harness.run_steps(3);
        assert!(harness.state().add_dialog.is_none());
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        harness.run_steps(4);
        assert!(harness.state().add_dialog.is_some());
        assert_eq!(
            harness
                .query_all_by_role_and_label(Role::Button, "未关联项目")
                .count(),
            base_unassigned_buttons,
            "重新打开弹窗时下拉不应自动展开"
        );
    }

    #[test]
    fn archived_project_is_labeled_in_edit_form_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "归档项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        let task = ui_state
            .core
            .create_task(CreateTaskInput {
                title: "归档项目任务".to_string(),
                project_id: Some(project.id.clone()),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .set_project_archived(&project.id, true)
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness.get_by_label("归档项目任务").click();
        }
        harness.run_steps(3);
        {
            harness
                .get_by_role_and_label(Role::Button, "编辑")
                .click();
        }
        harness.run_steps(4);
        assert!(
            harness
                .query_all_by_role_and_label(Role::ComboBox, "归档项目（已归档）")
                .next()
                .is_some(),
            "编辑表单应把归档项目显示为已归档而不是未关联项目"
        );
        {
            harness
                .get_by_role_and_label(Role::ComboBox, "归档项目（已归档）")
                .click();
        }
        harness.run_steps(3);
        assert!(
            harness
                .query_all_by_role_and_label(Role::Button, "归档项目（已归档）")
                .next()
                .is_some(),
            "项目下拉选项应包含归档项目"
        );
        let _ = task;
    }

    #[test]
    fn modal_backdrop_click_closes_add_dialog_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        ui_state.view = TaskView::AllOpen;
        ui_state.refresh();
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "添加任务")
                .collect();
            buttons.first().expect("add button").click();
        }
        harness.run_steps(8);
        assert!(harness.state().add_dialog.is_some());
        let pos = Pos2::new(12.0, 12.0);
        harness.hover_at(pos);
        harness.run_steps(1);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run_steps(1);
        }
        harness.run_steps(3);
        assert!(
            harness.state().add_dialog.is_none(),
            "点击遮罩应关闭添加任务弹窗"
        );
    }

    #[test]
    fn export_scope_resets_when_project_filter_is_cleared_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "导出筛选项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "项目内导出任务".to_string(),
                project_id: Some(project.id.clone()),
                ..Default::default()
            })
            .unwrap();
        ui_state
            .core
            .create_task(CreateTaskInput {
                title: "未关联导出任务".to_string(),
                ..Default::default()
            })
            .unwrap();
        ui_state.view = TaskView::AllOpen;
        ui_state.project_filter = Some(project.id.clone());
        ui_state.refresh();
        ui_state.export.open();
        ui_state.export.set_scope_for_test(taskmind_core::csv_export::TaskExportScope::CurrentProject);
        let mut harness = make_harness(ui_state);
        harness.run_steps(4);
        assert_eq!(
            harness.state().export.current_scope(),
            taskmind_core::csv_export::TaskExportScope::CurrentProject
        );
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "关闭")
                .collect();
            buttons.last().expect("export close").click();
        }
        harness.run_steps(4);
        {
            harness
                .get_by_role_and_label(Role::Button, "查看全部")
                .click();
        }
        harness.run_steps(4);
        assert!(harness.state().project_filter.is_none());
        {
            harness
                .get_by_role_and_label(Role::Button, "导出数据")
                .click();
        }
        harness.run_steps(5);
        assert_eq!(
            harness.state().export.current_scope(),
            taskmind_core::csv_export::TaskExportScope::All,
            "清除项目筛选后再次打开导出应回退到全部任务"
        );
    }

    #[test]
    fn project_delete_requires_confirmation_headless() {
        let dir = tempfile::tempdir().unwrap();
        let mut ui_state = make_ui(dir.path().to_path_buf());
        let project = ui_state
            .core
            .create_project(CreateProjectInput {
                name: "待删项目".to_string(),
                color: Some("#2563eb".to_string()),
            })
            .unwrap();
        ui_state.project_form = Some(new_project_form(Some(&project)));
        let mut harness = make_harness(ui_state);
        harness.run_steps(2);
        {
            harness
                .get_by_role_and_label(Role::Button, "删除项目")
                .click();
        }
        harness.run_steps(3);
        assert!(
            harness.state().project_delete_confirm.is_some(),
            "应弹出项目删除确认"
        );
        assert!(harness.query_by_label("删除项目？").is_some());
        assert!(
            harness
                .state()
                .core
                .list_projects(true)
                .unwrap()
                .iter()
                .any(|item| item.id == project.id),
            "确认前项目仍应存在"
        );
        {
            let buttons: Vec<_> = harness
                .get_all_by_role_and_label(Role::Button, "删除项目")
                .collect();
            buttons.last().expect("confirm project delete").click();
        }
        harness.run_steps(4);
        assert!(harness
            .state()
            .core
            .list_projects(true)
            .unwrap()
            .iter()
            .all(|item| item.id != project.id));
        assert!(!harness.state().undo_tokens.is_empty());
    }

}
