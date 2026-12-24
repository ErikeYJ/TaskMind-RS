use std::path::Path;
use std::sync::mpsc::{ Receiver, TryRecvError};
use std::time::{Duration, Instant};

use chrono::Duration as ChronoDuration;
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, Context, FontId, Frame, Id, Layout, Margin,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2,
};
use taskmind_core::ai_draft::{
    apply_ai_override, merge_ai_into_form, AiDraftForm, AiEditedFields, AiFormField,
};
use taskmind_core::ai_service;
use taskmind_core::constants::{
    MAX_SCREENSHOTS_PER_TASK, MAX_TASK_CLIENT_CHARS, MAX_TASK_CONTENT_CHARS,
    MAX_TASK_NOTES_CHARS, MAX_TASK_TITLE_CHARS, PROJECT_COLORS,
};
use taskmind_core::core::Core;
use taskmind_core::date::{
    get_today_string, is_valid_date_string, is_valid_time_string, now_local,
};
use taskmind_core::models::{
    AiErrorCode, AiExtractionError, AiExtractionResult, AiTaskExtraction, CreateTaskInput, Project,
    RepeatRule, ScreenshotInput, SuggestProjectInput,
};

use crate::theme;
use crate::ui_kit::Icon;
use crate::ai::{spawn_extract, AiJobResult};
use crate::media::{texture_from_preview, PendingImage};


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AiState {
    Idle,
    Loading,
    Done,
    Error,
}

struct ImageItem {
    data_url: String,
    file_name: Option<String>,
    preview: ColorImage,
    texture: Option<TextureHandle>,
    uid: u64,
}

#[derive(Clone)]
pub struct DraftForm {
    title: String,
    content: String,
    client: String,
    notes: String,
    project_id: Option<String>,
    due_date: String,
    due_time: String,
    repeat: Option<RepeatRule>,
}

#[derive(Clone, Debug)]
pub(crate) struct InlineProjectState {
    pub open: bool,
    pub name: String,
    pub color: String,
    pub error: String,
    focus_name: bool,
    scroll_requested: bool,
}

impl Default for InlineProjectState {
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            color: PROJECT_COLORS[0].to_string(),
            error: String::new(),
            focus_name: false,
            scroll_requested: false,
        }
    }
}

impl InlineProjectState {
    pub(crate) fn start(&mut self) {
        self.open = true;
        self.name.clear();
        self.color = PROJECT_COLORS[0].to_string();
        self.error.clear();
        self.focus_name = true;
        self.scroll_requested = true;
    }

    pub(crate) fn set_error(&mut self, message: String) {
        self.error = message;
    }

    pub(crate) fn created(&mut self) {
        self.open = false;
        self.name.clear();
        self.error.clear();
        self.focus_name = false;
        self.scroll_requested = false;
    }
}

pub(crate) enum InlineProjectAction {
    None,
    Create { name: String, color: String },
}

fn project_color(hex: &str) -> Color32 {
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

pub(crate) fn draw_inline_project_form(
    ui: &mut Ui,
    prefix: &str,
    state: &mut InlineProjectState,
) -> InlineProjectAction {
    let mut action = InlineProjectAction::None;
    let inner = Frame::new()
        .fill(theme::surface_soft())
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let name_label = crate::ui_kit::field_label(ui, "新建项目");
            ui.add_space(3.0);
            let name_resp = crate::ui_kit::text_input(
                ui,
                Id::unique(format!("{prefix}_new_project_name")),
                &mut state.name,
                "项目名称",
                f32::INFINITY,
            )
            .labelled_by(name_label.id);
            if state.focus_name {
                name_resp.request_focus();
                state.focus_name = false;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for color in PROJECT_COLORS {
                    let color32 = project_color(color);
                    let selected = state.color.eq_ignore_ascii_case(color);
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    let painter = ui.painter();
                    if response.hovered() || selected {
                        painter.circle_filled(rect.center(), 10.5, theme::surface());
                    }
                    painter.circle_filled(rect.center(), 7.0, color32);
                    if selected {
                        painter.circle_stroke(rect.center(), 9.2, Stroke::new(1.6, color32));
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
                        state.color = color.to_string();
                    }
                }
            });
            if !state.error.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(&state.error)
                        .size(12.0)
                        .color(theme::danger()),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let enabled = !state.name.trim().is_empty();
                if crate::ui_kit::button_enabled(
                    ui,
                    "创建",
                    None,
                    crate::ui_kit::ButtonVariant::Primary,
                    crate::ui_kit::ButtonSize::Xs,
                    enabled,
                )
                .clicked()
                {
                    action = InlineProjectAction::Create {
                        name: state.name.trim().to_string(),
                        color: state.color.clone(),
                    };
                }
                if crate::ui_kit::button(
                    ui,
                    "取消",
                    None,
                    crate::ui_kit::ButtonVariant::Ghost,
                    crate::ui_kit::ButtonSize::Xs,
                )
                .clicked()
                {
                    state.open = false;
                    state.name.clear();
                    state.error.clear();
                    state.focus_name = false;
                    state.scroll_requested = false;
                }
            });
        });
    if state.scroll_requested {
        inner.response.scroll_to_me(Some(Align::Max));
        state.scroll_requested = false;
    }
    action
}

struct FormFields<'a> {
    title: &'a mut String,
    content: &'a mut String,
    client: &'a mut String,
    notes: &'a mut String,
    project_id: &'a mut Option<String>,
    due_date: &'a mut String,
    due_time: &'a mut String,
}

pub enum AddDialogAction {
    None,
    Cancel,
    PickFiles,
    Submit,
    CreateProject { name: String, color: String },
}

pub struct AddDialog {
    title: String,
    content: String,
    client: String,
    notes: String,
    project_id: Option<String>,
    due_date: String,
    due_time: String,
    repeat: Option<RepeatRule>,
    images: Vec<ImageItem>,
    next_uid: u64,
    drafts: Vec<DraftForm>,
    edited: AiEditedFields,
    pending_ai: Option<AiTaskExtraction>,
    skipped_fields: Vec<AiFormField>,
    ai_state: AiState,
    ai_error: String,
    ai_diagnostic: Option<String>,
    has_api_key: bool,
    generation: u64,
    debounce_until: Option<Instant>,
    ai_rx: Option<Receiver<AiJobResult>>,
    pub error: String,
    focus_title: bool,
    project_touched: bool,
    project_suggestion: Option<String>,
    suggest_deadline: Option<Instant>,
    inline_project: InlineProjectState,
}

impl AddDialog {
    pub fn new(project_id: Option<String>, has_api_key: bool) -> Self {
        let project_touched = project_id.is_some();
        Self {
            title: String::new(),
            content: String::new(),
            client: String::new(),
            notes: String::new(),
            project_id,
            due_date: String::new(),
            due_time: String::new(),
            repeat: None,
            images: Vec::new(),
            next_uid: 1,
            drafts: Vec::new(),
            edited: AiEditedFields::default(),
            pending_ai: None,
            skipped_fields: Vec::new(),
            ai_state: AiState::Idle,
            ai_error: String::new(),
            ai_diagnostic: None,
            has_api_key,
            generation: 0,
            debounce_until: None,
            ai_rx: None,
            error: String::new(),
            focus_title: true,
            project_touched,
            project_suggestion: None,
            suggest_deadline: None,
            inline_project: InlineProjectState::default(),
        }
    }

    pub fn on_project_created(&mut self, project_id: String) {
        self.project_id = Some(project_id);
        self.project_touched = true;
        self.project_suggestion = None;
        self.suggest_deadline = None;
        self.inline_project.created();
    }

    pub fn set_project_error(&mut self, message: String) {
        self.inline_project.set_error(message);
    }

    pub fn push_images(&mut self, ctx: &Context, data_dir: &Path, images: Vec<PendingImage>) {
        if images.is_empty() {
            return;
        }
        let remaining = MAX_SCREENSHOTS_PER_TASK.saturating_sub(self.images.len());
        if remaining == 0 {
            self.error = format!("每个任务最多 {MAX_SCREENSHOTS_PER_TASK} 张截图");
            return;
        }
        if images.len() > remaining {
            self.error = format!(
                "每个任务最多 {MAX_SCREENSHOTS_PER_TASK} 张截图，已忽略多余的图片"
            );
        }
        for image in images.into_iter().take(remaining) {
            let uid = self.next_uid;
            self.next_uid += 1;
            self.images.push(ImageItem {
                data_url: image.data_url,
                file_name: image.file_name,
                preview: image.preview,
                texture: None,
                uid,
            });
        }
        self.images_changed(ctx, data_dir);
    }

    pub fn push_error(&mut self, message: impl Into<String>) {
        self.error = message.into();
    }

    fn images_changed(&mut self, ctx: &Context, data_dir: &Path) {
        self.generation += 1;
        self.ai_rx = None;
        self.pending_ai = None;
        self.skipped_fields.clear();
        self.ai_error.clear();
        self.ai_diagnostic = None;
        if self.images.is_empty() {
            self.drafts.clear();
            self.ai_state = AiState::Idle;
            self.debounce_until = None;
            return;
        }
        if self.has_api_key {
            self.ai_state = AiState::Idle;
            self.debounce_until = Some(Instant::now() + Duration::from_millis(450));
            let _ = ctx;
            let _ = data_dir;
        }
    }

    fn schedule_ai_now(&mut self, ctx: &Context, data_dir: &Path) {
        if self.images.is_empty() || !self.has_api_key {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let urls: Vec<String> = self
            .images
            .iter()
            .map(|image| image.data_url.clone())
            .collect();
        self.ai_rx = Some(spawn_extract(
            ctx.clone(),
            data_dir.to_path_buf(),
            urls,
            generation,
        ));
        self.debounce_until = None;
        self.ai_state = AiState::Loading;
        self.ai_error.clear();
        self.ai_diagnostic = None;
        self.pending_ai = None;
        self.skipped_fields.clear();
    }

    fn poll_ai(&mut self, ctx: &Context, data_dir: &Path) {
        let Some(rx) = self.ai_rx.as_ref() else {
            return;
        };
        let received = match rx.try_recv() {
            Ok(job) => Some(Ok(job)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(())),
        };
        match received {
            Some(Ok(job)) => {
                self.ai_rx = None;
                if job.generation != self.generation {
                    return;
                }
                self.apply_ai_result(job.result, data_dir);
            }
            Some(Err(())) => {
                self.ai_rx = None;
                if self.ai_state == AiState::Loading {
                    let error = AiExtractionError {
                        code: AiErrorCode::Unknown,
                        message: "AI 识别线程已中断，请重试或手动填写".to_string(),
                    };
                    self.ai_state = AiState::Error;
                    self.ai_error = error.message.clone();
                    self.record_ai_failure(data_dir, &error);
                }
            }
            None => {
                let _ = ctx;
            }
        }
    }

    fn record_ai_failure(&mut self, data_dir: &Path, error: &AiExtractionError) {
        let urls: Vec<String> = self
            .images
            .iter()
            .map(|image| image.data_url.clone())
            .collect();
        let names: Vec<Option<String>> = self
            .images
            .iter()
            .map(|image| image.file_name.clone())
            .collect();
        self.ai_diagnostic = ai_service::write_ai_failure_diagnostic(
            data_dir, error, &urls, &names,
        )
        .map(|path| path.to_string_lossy().to_string());
    }

    fn apply_ai_result(&mut self, result: AiExtractionResult, data_dir: &Path) {
        match result {
            AiExtractionResult::Ok { tasks } => {
                if tasks.len() > 1 {
                    let project_id = self.project_id.clone();
                    self.drafts = tasks
                        .into_iter()
                        .map(|task| DraftForm::from_extraction(&task, project_id.clone()))
                        .collect();
                    self.pending_ai = None;
                    self.skipped_fields.clear();
                    self.ai_state = AiState::Done;
                    self.ai_error.clear();
                    self.ai_diagnostic = None;
                } else if let Some(data) = tasks.into_iter().next() {
                    self.drafts.clear();
                    let current = self.to_ai_form();
                    let (next, skipped) =
                        merge_ai_into_form(&current, &data, &self.edited);
                    self.apply_ai_form(next);
                    self.pending_ai = Some(data);
                    self.skipped_fields = skipped;
                    self.ai_state = AiState::Done;
                    self.ai_error.clear();
                    self.ai_diagnostic = None;
                    if !self.project_touched {
                        self.suggest_deadline =
                            Some(Instant::now() + Duration::from_millis(350));
                    }
                } else {
                    let error = AiExtractionError {
                        code: AiErrorCode::NoTask,
                        message: "没有识别到明确的任务，请手动填写或换一张截图".to_string(),
                    };
                    self.ai_state = AiState::Error;
                    self.ai_error = error.message.clone();
                    self.record_ai_failure(data_dir, &error);
                }
            }
            AiExtractionResult::Err { error } => {
                self.ai_state = AiState::Error;
                self.ai_error = error.message.clone();
                self.record_ai_failure(data_dir, &error);
            }
        }
    }

    fn to_ai_form(&self) -> AiDraftForm {
        AiDraftForm {
            title: self.title.clone(),
            project_id: self.project_id.clone().unwrap_or_default(),
            client: self.client.clone(),
            content: self.content.clone(),
            notes: self.notes.clone(),
            due_date: self.due_date.clone(),
            due_time: self.due_time.clone(),
        }
    }

    fn apply_ai_form(&mut self, form: AiDraftForm) {
        self.title = form.title;
        self.client = form.client;
        self.content = form.content;
        self.notes = form.notes;
        self.due_date = form.due_date;
        self.due_time = form.due_time;
    }

    fn apply_override(&mut self) {
        let Some(data) = self.pending_ai.take() else {
            return;
        };
        let current = self.to_ai_form();
        let next = apply_ai_override(&current, &data);
        self.apply_ai_form(next);
        self.edited.reset();
        self.skipped_fields.clear();
    }

    pub fn build_inputs(&self) -> Result<Vec<CreateTaskInput>, String> {
        let screenshots: Vec<ScreenshotInput> = self
            .images
            .iter()
            .map(|image| ScreenshotInput {
                data_url: image.data_url.clone(),
                file_name: image.file_name.clone(),
            })
            .collect();
        if !self.drafts.is_empty() {
            let mut inputs = Vec::with_capacity(self.drafts.len());
            for (index, draft) in self.drafts.iter().enumerate() {
                let label = format!("任务 {}", index + 1);
                let input = build_create_input(
                    &draft.title,
                    &draft.content,
                    &draft.client,
                    &draft.notes,
                    &draft.project_id,
                    &draft.due_date,
                    &draft.due_time,
                    draft.repeat,
                    &screenshots,
                )
                .map_err(|message| {
                    if draft.title.trim().is_empty() {
                        format!("请填写任务 {} 的名称", index + 1)
                    } else {
                        format!("{label}：{message}")
                    }
                })?;
                inputs.push(input);
            }
            return Ok(inputs);
        }
        let input = build_create_input(
            &self.title,
            &self.content,
            &self.client,
            &self.notes,
            &self.project_id,
            &self.due_date,
            &self.due_time,
            self.repeat,
            &screenshots,
        )
        .map_err(|message| {
            if self.title.trim().is_empty() {
                "请先填写任务名称".to_string()
            } else {
                message
            }
        })?;
        Ok(vec![input])
    }

    pub fn show(&mut self, ctx: &Context, projects: &[Project], data_dir: &Path) -> AddDialogAction {
        if let Some(deadline) = self.debounce_until {
            if Instant::now() >= deadline {
                self.schedule_ai_now(ctx, data_dir);
            }
        }
        self.poll_ai(ctx, data_dir);

        let today_now = now_local();
        let today = get_today_string(today_now);
        let tomorrow = get_today_string(today_now + ChronoDuration::days(1));
        let before = (
            self.title.clone(),
            self.client.clone(),
            self.content.clone(),
            self.notes.clone(),
            self.due_date.clone(),
            self.due_time.clone(),
        );
        let before_project = self.project_id.clone();
        let focus_title = self.focus_title;
        self.focus_title = false;

        let mut cancel = false;
        let mut submit = false;
        let mut pick_files = false;
        let mut retry_ai = false;
        let mut apply_override_flag = false;
        let mut remove_image: Option<usize> = None;
        let mut remove_draft: Option<usize> = None;
        let mut project_create: Option<(String, String)> = None;

        let modal = egui::Modal::new(Id::unique("tm_add_dialog"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(20.0)
                    .shadow(crate::ui_kit::shadow_strong())
                    .inner_margin(Margin::same(24))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(920.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(
                            RichText::new("添加任务")
                                .font(crate::ui_kit::display(24.0))
                                .color(theme::fg()),
                        );
                        ui.label(
                            RichText::new("粘贴微信截图让 AI 帮你填写，也可以直接手动写。")
                                .size(12.5)
                                .color(theme::muted()),
                        );
                    });
                });
                ui.add_space(12.0);

                let panel_h = (ctx.content_rect().height() * 0.62).clamp(380.0, 500.0);
                ScrollArea::vertical()
                    .max_height(panel_h)
                    .min_scrolled_height(panel_h)
                    .show(ui, |ui| {
                    crate::ui_kit::left_columns(ui, 2, |columns| {
                        let left = &mut columns[0];
                        if self.drafts.is_empty() {
                            if let InlineProjectAction::Create { name, color } = draw_fields(
                                left,
                                "tm_add_single",
                                FormFields {
                                    title: &mut self.title,
                                    content: &mut self.content,
                                    client: &mut self.client,
                                    notes: &mut self.notes,
                                    project_id: &mut self.project_id,
                                    due_date: &mut self.due_date,
                                    due_time: &mut self.due_time,
                                },
                                projects,
                                Some(&mut self.repeat),
                                focus_title,
                                false,
                                &today,
                                &tomorrow,
                                Some(&mut self.inline_project),
                            ) {
                                project_create = Some((name, color));
                            }
                        } else {
                            left.label(
                                RichText::new(format!(
                                    "AI 已识别出 {} 个任务草稿，请逐条检查并编辑",
                                    self.drafts.len()
                                ))
                                .size(12.5)
                                .family(crate::ui_kit::medium_family())
                                .color(theme::success()),
                            );
                            left.add_space(4.0);
                            for (index, draft) in self.drafts.iter_mut().enumerate() {
                                Frame::new()
                                    .fill(theme::surface_soft())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(14.0)
                                    .inner_margin(Margin::same(14))
                                    .show(left, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("任务 {}", index + 1))
                                                    .size(12.5)
                                                    .family(crate::ui_kit::medium_family())
                                                    .color(theme::fg()),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if crate::ui_kit::button(
                                                        ui,
                                                        "移除",
                                                        Some(Icon::X),
                                                        crate::ui_kit::ButtonVariant::GhostDanger,
                                                        crate::ui_kit::ButtonSize::Xs,
                                                    )
                                                    .clicked()
                                                    {
                                                        remove_draft = Some(index);
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(4.0);
                                        draw_fields(
                                            ui,
                                            &format!("tm_draft_{index}"),
                                            FormFields {
                                                title: &mut draft.title,
                                                content: &mut draft.content,
                                                client: &mut draft.client,
                                                notes: &mut draft.notes,
                                                project_id: &mut draft.project_id,
                                                due_date: &mut draft.due_date,
                                                due_time: &mut draft.due_time,
                                            },
                                            projects,
                                            Some(&mut draft.repeat),
                                            false,
                                            true,
                                            &today,
                                            &tomorrow,
                                            None,
                                        );
                                    });
                                left.add_space(6.0);
                            }
                        }

                        let right = &mut columns[1];
                        let dragging = ctx.input(|i| !i.raw.hovered_files.is_empty());
                        ui_labels(right, self.images.len());
                        self.draw_image_panel(
                            right,
                            ctx,
                            dragging,
                            &mut pick_files,
                            &mut remove_image,
                        );
                        right.add_space(6.0);
                        self.draw_ai_status(
                            right,
                            &mut retry_ai,
                            &mut apply_override_flag,
                        );
                    });
                });

                if !self.error.is_empty() {
                    ui.add_space(6.0);
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.add_space(8.0);
                crate::ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let hint = if self.has_api_key {
                        "AI 结果只作为草稿，保存前请检查"
                    } else {
                        "截图会随任务一起保存"
                    };
                    ui.label(RichText::new(hint).size(12.0).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.drafts.len() > 1 {
                            format!("添加 {} 个任务", self.drafts.len())
                        } else {
                            "添加任务".to_string()
                        };
                        if crate::ui_kit::button(
                            ui,
                            &label,
                            Some(Icon::Plus),
                            crate::ui_kit::ButtonVariant::Primary,
                            crate::ui_kit::ButtonSize::Md,
                        )
                        .clicked()
                        {
                            submit = true;
                        }
                        if crate::ui_kit::button(
                            ui,
                            "取消",
                            None,
                            crate::ui_kit::ButtonVariant::Secondary,
                            crate::ui_kit::ButtonSize::Md,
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

        if self.title != before.0 {
            self.edited.mark(AiFormField::Title);
        }
        if self.client != before.1 {
            self.edited.mark(AiFormField::Client);
        }
        if self.content != before.2 {
            self.edited.mark(AiFormField::Content);
        }
        if self.notes != before.3 {
            self.edited.mark(AiFormField::Notes);
        }
        if self.due_date != before.4 {
            self.edited.mark(AiFormField::DueDate);
        }
        if self.due_time != before.5 {
            self.edited.mark(AiFormField::DueTime);
        }
        let text_changed = self.title != before.0
            || self.client != before.1
            || self.content != before.2
            || self.notes != before.3;
        if text_changed && !self.project_touched {
            self.suggest_deadline = Some(Instant::now() + Duration::from_millis(350));
        }
        if self.project_id != before_project {
            self.project_touched = true;
            self.project_suggestion = None;
            self.suggest_deadline = None;
        }

        if let Some(index) = remove_draft {
            if index < self.drafts.len() {
                self.drafts.remove(index);
                if self.drafts.is_empty() && self.ai_state == AiState::Done {
                    self.ai_state = AiState::Idle;
                    self.pending_ai = None;
                    self.skipped_fields.clear();
                    self.ai_error.clear();
                    self.ai_diagnostic = None;
                }
            }
        }
        if let Some(index) = remove_image {
            if index < self.images.len() {
                self.images.remove(index);
                self.images_changed(ctx, data_dir);
            }
        }
        if retry_ai {
            self.schedule_ai_now(ctx, data_dir);
        }
        if apply_override_flag {
            self.apply_override();
        }
        if let Some((name, color)) = project_create {
            return AddDialogAction::CreateProject { name, color };
        }
        if cancel {
            return AddDialogAction::Cancel;
        }
        if pick_files {
            return AddDialogAction::PickFiles;
        }
        if submit {
            return AddDialogAction::Submit;
        }
        if let Some(deadline) = self.debounce_until {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ctx.request_repaint_after(remaining.max(Duration::from_millis(10)));
        }
        if self.ai_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if let Some(deadline) = self.suggest_deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ctx.request_repaint_after(remaining.max(Duration::from_millis(10)));
        }
        AddDialogAction::None
    }

    pub fn tick_project_suggestion(
        &mut self,
        ctx: &Context,
        core: &Core,
        projects: &[Project],
    ) {
        if self.project_touched {
            self.suggest_deadline = None;
            self.project_suggestion = None;
            return;
        }
        let Some(deadline) = self.suggest_deadline else {
            return;
        };
        let now = Instant::now();
        if now < deadline {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
            return;
        }
        self.suggest_deadline = None;
        let nonempty = |value: &str| {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        let input = SuggestProjectInput {
            client: nonempty(&self.client),
            title: nonempty(&self.title),
            content: nonempty(&self.content),
            notes: nonempty(&self.notes),
        };
        let all_empty = input.client.is_none()
            && input.title.is_none()
            && input.content.is_none()
            && input.notes.is_none();
        let suggestion = if all_empty {
            None
        } else {
            core.suggest_project(&input)
                .ok()
                .flatten()
                .map(|suggestion| suggestion.project_id)
                .filter(|id| projects.iter().any(|project| &project.id == id))
        };
        match suggestion {
            Some(id) => {
                self.project_id = Some(id.clone());
                self.project_suggestion = Some(id);
            }
            None => {
                if let Some(previous) = self.project_suggestion.take() {
                    if self.project_id.as_deref() == Some(previous.as_str()) {
                        self.project_id = None;
                    }
                }
            }
        }
    }

    fn draw_image_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        dragging: bool,
        pick_files: &mut bool,
        remove_image: &mut Option<usize>,
    ) {
        let drop_bg = if dragging { theme::primary_soft() } else { theme::surface_soft() };
        let drop_stroke = if dragging { theme::primary() } else { theme::border_strong() };
        let (drop_rect, drop_resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 94.0), Sense::click());
        let hovered = drop_resp.hovered();
        let painter = ui.painter().clone();
        painter.rect_filled(drop_rect, 14.0, drop_bg);
        crate::ui_kit::paint_dashed_rounded_rect(
            &painter,
            drop_rect.shrink(0.5),
            14.0,
            Stroke::new(1.0, if hovered { theme::primary() } else { drop_stroke }),
        );
        let icon_rect = Rect::from_center_size(
            Pos2::new(drop_rect.center().x, drop_rect.top() + 27.0),
            Vec2::splat(22.0),
        );
        crate::ui_kit::paint_icon(&painter, Icon::Image, icon_rect, if dragging { theme::primary() } else { theme::muted() }, 1.5);
        painter.text(
            Pos2::new(drop_rect.center().x, drop_rect.top() + 51.0),
            Align2::CENTER_CENTER,
            "Ctrl+V 粘贴微信截图",
            crate::ui_kit::medium(12.5),
            theme::fg(),
        );
        painter.text(
            Pos2::new(drop_rect.center().x, drop_rect.top() + 70.0),
            Align2::CENTER_CENTER,
            "可一次粘贴多张，也可以拖入图片或点击选择文件",
            crate::ui_kit::font(11.5),
            theme::muted(),
        );
        if drop_resp.clicked() {
            *pick_files = true;
        }
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        drop_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::accesskit::Role::Button,
                true,
                "Ctrl+V 粘贴微信截图，也可拖入或选择文件",
            )
        });
        let _ = drop_resp.accessible_name("Ctrl+V 粘贴微信截图，也可拖入或选择文件".to_string());
        ui.add_space(8.0);

        if self.images.is_empty() {
            return;
        }
        let gap = 8.0;
        let cell_w = ((ui.available_width() - gap) / 2.0).max(100.0);
        let cell_h = (cell_w * 0.75).max(70.0);
        egui::Grid::new(ui.scope_id().with("tm_add_images"))
            .num_columns(2)
            .spacing([gap, gap])
            .show(ui, |ui| {
                for (index, item) in self.images.iter_mut().enumerate() {
                    if item.texture.is_none() {
                        let key = format!("{}-{}", item.uid, item.data_url.len());
                        item.texture = Some(texture_from_preview(ctx, &key, &item.preview));
                    }
                    let (rect, _response) =
                        ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click());
                    let painter = ui.painter();
                    painter.rect_filled(rect, 8.0, theme::surface_hover());
                    painter.rect_stroke(
                        rect,
                        8.0,
                        Stroke::new(1.0, theme::border()),
                        StrokeKind::Inside,
                    );
                    if let Some(texture) = &item.texture {
                        paint_cover_preview(painter, texture, rect.shrink(2.0));
                    }
                    let badge = Rect::from_min_size(
                        Pos2::new(rect.left() + 6.0, rect.top() + 6.0),
                        Vec2::new(22.0, 18.0),
                    );
                    painter.rect_filled(badge, 5.0, Color32::from_black_alpha(155));
                    painter.text(
                        badge.center(),
                        Align2::CENTER_CENTER,
                        format!("{}", index + 1),
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    let del_rect = Rect::from_min_size(
                        Pos2::new(rect.right() - 42.0, rect.top() + 5.0),
                        Vec2::new(36.0, 20.0),
                    );
                    let del_resp = ui
                        .interact(
                            del_rect,
                            ui.make_persistent_id(("tm_add_img_del", item.uid)),
                            Sense::click(),
                        )
                        .accessible_name(format!("移除截图 {}", index + 1));
                    del_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::accesskit::Role::Button,
                            true,
                            format!("移除截图 {}", index + 1),
                        )
                    });
                    ui.painter().rect_filled(
                        del_rect,
                        5.0,
                        Color32::from_black_alpha(if del_resp.hovered() { 205 } else { 135 }),
                    );
                    ui.painter().text(
                        del_rect.center(),
                        Align2::CENTER_CENTER,
                        "移除",
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    if del_resp.clicked() {
                        *remove_image = Some(index);
                    }
                    if (index + 1) % 2 == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn draw_ai_status(
        &self,
        ui: &mut Ui,
        retry_ai: &mut bool,
        apply_override_flag: &mut bool,
    ) {
        let n = self.images.len();
        if !self.has_api_key {
            Frame::new()
                .fill(theme::warning_soft())
                .stroke(Stroke::new(1.0, theme::warning_border()))
                .corner_radius(12.0)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        crate::ui_kit::paint_icon(ui.painter(), Icon::Sparkles, rect, theme::warning(), 1.3);
                        ui.label(
                            RichText::new("未配置 AI Key，仍可手动填写并保存，截图会随任务保存。")
                                .size(12.0)
                                .color(theme::warning()),
                        );
                    });
                });
            return;
        }
        if n == 0 {
            Frame::new()
                .fill(theme::surface_soft())
                .stroke(Stroke::new(1.0, theme::border()))
                .corner_radius(12.0)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(
                            "先粘贴一张或多张微信截图。AI 会综合所有截图识别任务名称、内容、时间，并写好备注；你手动修改过的字段不会被后续识别覆盖。",
                        )
                        .size(12.0)
                        .color(theme::muted()),
                    );
                });
            return;
        }
        match self.ai_state {
            AiState::Idle => {
                let text = if self.debounce_until.is_some() {
                    format!("已附加 {n} 张截图，正在准备自动识别…")
                } else {
                    format!("已附加 {n} 张截图，点击下方「重新识别全部」开始识别。")
                };
                ui.label(RichText::new(text).size(12.0).color(theme::muted()));
            }
            AiState::Loading => {
                Frame::new()
                    .fill(theme::surface_soft())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(12.0)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(format!(
                                "AI 正在综合分析 {n} 张截图，会合并同一任务的多条消息，也会拆分多个独立任务；你手动改过的字段会保留。"
                            ))
                            .size(12.0)
                            .color(theme::muted()),
                        );
                    });
            }
            AiState::Done => {
                Frame::new()
                    .fill(theme::success_bg())
                    .stroke(Stroke::new(1.0, theme::tone(theme::Tone::Success).border))
                    .corner_radius(12.0)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                        if !self.drafts.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "AI 已识别出 {} 个任务草稿，请逐条检查标题、项目和截止时间后再添加；不需要的草稿可以移除。",
                                    self.drafts.len()
                                ))
                                .size(12.0)
                                .color(theme::success()),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "AI 已结合 {n} 张截图填写，请检查后再添加。"
                                ))
                                .size(12.0)
                                .color(theme::success()),
                            );
                            if !self.skipped_fields.is_empty() && self.pending_ai.is_some() {
                                ui.add_space(2.0);
                                let names: Vec<&str> = self
                                    .skipped_fields
                                    .iter()
                                    .map(|field| field.label())
                                    .collect();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "已保留手改字段：{}",
                                            names.join("、")
                                        ))
                                        .size(11.5)
                                        .color(theme::success()),
                                    );
                                    if ui.small_button("覆盖手改字段").clicked() {
                                        *apply_override_flag = true;
                                    }
                                });
                            }
                        }
                    });
            }
            AiState::Error => {
                Frame::new()
                    .fill(theme::danger_soft())
                    .stroke(Stroke::new(1.0, theme::danger_border()))
                    .corner_radius(12.0)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                        ui.label(RichText::new(&self.ai_error).size(12.0).color(theme::danger()));
                        if let Some(path) = &self.ai_diagnostic {
                            ui.label(
                                RichText::new(format!("诊断信息已保存：{path}"))
                                    .size(11.5)
                                    .color(theme::muted()),
                            );
                        }
                    });
            }
        }
        if n > 0 && self.ai_state != AiState::Loading {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.small_button("重新识别全部").clicked() {
                    *retry_ai = true;
                }
            });
        }
    }
}

impl DraftForm {
    fn from_extraction(task: &AiTaskExtraction, project_id: Option<String>) -> Self {
        Self {
            title: task.title.clone(),
            content: task.content.clone(),
            client: task.client.clone().unwrap_or_default(),
            notes: task.notes.clone(),
            project_id,
            due_date: task.due_date.clone().unwrap_or_default(),
            due_time: task.due_time.clone().unwrap_or_default(),
            repeat: None,
        }
    }
}

fn ui_labels(ui: &mut Ui, count: usize) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("截图")
                .size(12.5)
                .family(crate::ui_kit::medium_family())
                .color(theme::fg()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{count} / {MAX_SCREENSHOTS_PER_TASK}"))
                    .font(crate::ui_kit::mono(11.0))
                    .color(theme::muted()),
            );
        });
    });
}

fn paint_cover_preview(painter: &egui::Painter, texture: &TextureHandle, rect: Rect) {
    let natural = texture.resolution_vec2();
    if natural.x <= 0.0 || natural.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let target_ratio = rect.width() / rect.height();
    let tex_ratio = natural.x / natural.y;
    let uv = if tex_ratio > target_ratio {
        let frac = target_ratio / tex_ratio;
        let offset = (1.0 - frac) * 0.5;
        Rect::from_min_max(Pos2::new(offset, 0.0), Pos2::new(offset + frac, 1.0))
    } else {
        let frac = tex_ratio / target_ratio;
        let offset = (1.0 - frac) * 0.5;
        Rect::from_min_max(Pos2::new(0.0, offset), Pos2::new(1.0, offset + frac))
    };
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

fn draw_fields(
    ui: &mut Ui,
    prefix: &str,
    fields: FormFields<'_>,
    projects: &[Project],
    repeat: Option<&mut Option<RepeatRule>>,
    focus_title: bool,
    compact: bool,
    today: &str,
    tomorrow: &str,
    new_project: Option<&mut InlineProjectState>,
) -> InlineProjectAction {
    let mut project_action = InlineProjectAction::None;
    let gap = if compact { 8.0 } else { 12.0 };
    let label_gap = if compact { 3.0 } else { 5.0 };
    let title_label = crate::ui_kit::field_label(ui, "任务名称");
    ui.add_space(label_gap);
    let title_resp = crate::ui_kit::text_input_limited(
        ui,
        Id::unique(format!("{prefix}_title")),
        fields.title,
        "例如：去金色家园 3 栋 502 安装窗帘",
        f32::INFINITY,
        MAX_TASK_TITLE_CHARS,
    )
    .labelled_by(title_label.id);
    if focus_title {
        title_resp.request_focus();
    }
    ui.add_space(gap);
    let content_label = crate::ui_kit::field_label(ui, "内容");
    ui.add_space(label_gap);
    crate::ui_kit::text_area_limited(
        ui,
        Id::unique(format!("{prefix}_content")),
        fields.content,
        "任务说明（可选）",
        f32::INFINITY,
        if compact { 2 } else { 3 },
        MAX_TASK_CONTENT_CHARS,
    )
    .labelled_by(content_label.id);
    ui.add_space(gap);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.vertical(|ui| {
            let client_label = crate::ui_kit::field_label(ui, "客户 / 来源");
            ui.add_space(label_gap);
            crate::ui_kit::text_input_limited(
                ui,
                Id::unique(format!("{prefix}_client")),
                fields.client,
                "客户名称（可选）",
                if compact { 148.0 } else { 200.0 },
                MAX_TASK_CLIENT_CHARS,
            )
            .labelled_by(client_label.id);
        });
        ui.vertical(|ui| {
            crate::ui_kit::field_label(ui, "项目");
            ui.add_space(label_gap);
            let mut options = vec!["未关联项目".to_string()];
            options.extend(
                projects
                    .iter()
                    .map(crate::ui::project_dropdown_label),
            );
            let selected_idx = fields.project_id.as_ref().and_then(|id| {
                projects
                    .iter()
                    .position(|project| &project.id == id)
                    .map(|index| index + 1)
            });
            if let Some(index) = crate::ui_kit::select(
                ui,
                format!("{prefix}_project"),
                selected_idx,
                "未关联项目",
                &options,
                if compact { 150.0 } else { 190.0 },
            ) {
                *fields.project_id = if index == 0 {
                    None
                } else {
                    Some(projects[index - 1].id.clone())
                };
            }
            if let Some(state) = new_project {
                if !state.open {
                    ui.add_space(4.0);
                    if crate::ui_kit::button(
                        ui,
                        "新建项目",
                        Some(Icon::Plus),
                        crate::ui_kit::ButtonVariant::Ghost,
                        crate::ui_kit::ButtonSize::Xs,
                    )
                    .clicked()
                    {
                        state.start();
                    }
                } else {
                    ui.add_space(6.0);
                    project_action = draw_inline_project_form(ui, prefix, state);
                }
            }
        });
    });
    ui.add_space(gap);
    let due_label = crate::ui_kit::field_label(ui, "截止时间");
    ui.add_space(label_gap);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
        let date_w = if compact { 134.0 } else { 142.0 };
        let time_w = if compact { 92.0 } else { 100.0 };
        let date_resp = crate::date_picker::date_input(
            ui,
            format!("{prefix}_date"),
            fields.due_date,
            date_w,
            today,
        );
        date_resp.labelled_by(due_label.id);
        let time_resp = crate::date_picker::time_input(
            ui,
            format!("{prefix}_time"),
            fields.due_date,
            fields.due_time,
            time_w,
            today,
        );
        time_resp.labelled_by(due_label.id);
        for (label, action) in [("今天", 0u8), ("明天", 1u8), ("清除", 2u8)] {
            if crate::ui_kit::pill_button(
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
                    0 => *fields.due_date = today.to_string(),
                    1 => *fields.due_date = tomorrow.to_string(),
                    _ => {
                        fields.due_date.clear();
                        fields.due_time.clear();
                    }
                }
            }
        }
    });
    if let Some(repeat) = repeat {
        ui.add_space(gap);
        crate::ui_kit::field_label(ui, "重复");
        ui.add_space(label_gap);
        let rules = [RepeatRule::Daily, RepeatRule::Weekly, RepeatRule::Monthly];
        let mut options = vec!["不重复".to_string()];
        options.extend(rules.iter().map(|rule| rule.label().to_string()));
        let selected_idx = repeat
            .as_ref()
            .and_then(|current| rules.iter().position(|rule| rule == current))
            .map(|index| index + 1);
        if let Some(index) = crate::ui_kit::select(
            ui,
            format!("{prefix}_repeat"),
            selected_idx,
            "不重复",
            &options,
            if compact { 150.0 } else { 170.0 },
        ) {
            *repeat = if index == 0 {
                None
            } else {
                Some(rules[index - 1])
            };
        }
    }
    ui.add_space(gap);
    crate::ui_kit::field_label(ui, "备注");
    ui.add_space(label_gap);
    crate::ui_kit::text_area_limited(
        ui,
        Id::unique(format!("{prefix}_notes")),
        fields.notes,
        "备注（可选）",
        f32::INFINITY,
        2,
        MAX_TASK_NOTES_CHARS,
    );
    ui.add_space(gap);
    project_action
}

fn build_create_input(
    title: &str,
    content: &str,
    client: &str,
    notes: &str,
    project_id: &Option<String>,
    due_date: &str,
    due_time: &str,
    repeat: Option<RepeatRule>,
    screenshots: &[ScreenshotInput],
) -> Result<CreateTaskInput, String> {
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("请先填写任务名称".to_string());
    }
    let due_date = due_date.trim().to_string();
    let due_time = due_time.trim().to_string();
    if !due_date.is_empty() && !is_valid_date_string(Some(&due_date)) {
        return Err("日期格式应为 YYYY-MM-DD".to_string());
    }
    if !due_time.is_empty() && !is_valid_time_string(Some(&due_time)) {
        return Err("时间格式应为 HH:MM".to_string());
    }
    if due_date.is_empty() && !due_time.is_empty() {
        return Err("填写截止时间前请先填写截止日期".to_string());
    }
    let client = Some(client.trim().to_string()).filter(|value| !value.is_empty());
    let notes = notes.trim().to_string();
    Ok(CreateTaskInput {
        title,
        content: Some(content.trim().to_string()),
        client,
        notes: Some(notes),
        project_id: project_id.clone(),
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
        repeat_rule: repeat,
        screenshots: screenshots.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskmind_core::models::{AiErrorCode, AiExtractionError};

    fn extraction(title: &str, client: Option<&str>, due: Option<&str>) -> AiTaskExtraction {
        AiTaskExtraction {
            title: title.to_string(),
            content: format!("{title} 内容"),
            client: client.map(str::to_string),
            due_date: due.map(str::to_string),
            due_time: None,
            notes: format!("{title} 备注"),
            confidence: Some(0.9),
        }
    }

    fn image_item(uid: u64) -> ImageItem {
        ImageItem {
            data_url: "data:image/png;base64,AA==".to_string(),
            file_name: Some(format!("shot{uid}.png")),
            preview: ColorImage::filled([1, 1], Color32::BLACK),
            texture: None,
            uid,
        }
    }

    fn pending_image() -> PendingImage {
        PendingImage {
            data_url: "data:image/png;base64,AA==".to_string(),
            file_name: None,
            preview: ColorImage::filled([1, 1], Color32::BLACK),
        }
    }

    #[test]
    fn single_ai_result_preserves_manual_fields_and_override_applies_all() {
        let mut dialog = AddDialog::new(None, true);
        dialog.title = "我手改的标题".to_string();
        dialog.client = "我手改的客户".to_string();
        dialog.edited.mark(AiFormField::Title);
        dialog.edited.mark(AiFormField::Client);
        dialog.images.push(image_item(1));

        dialog.apply_ai_result(
            AiExtractionResult::Ok {
                tasks: vec![extraction("AI 标题", Some("AI 客户"), Some("2026-12-20"))],
            },
            Path::new("."),
        );

        assert_eq!(dialog.title, "我手改的标题");
        assert_eq!(dialog.client, "我手改的客户");
        assert_eq!(dialog.content, "AI 标题 内容");
        assert_eq!(dialog.due_date, "2026-12-20");
        assert!(dialog.skipped_fields.contains(&AiFormField::Title));
        assert!(dialog.skipped_fields.contains(&AiFormField::Client));
        assert!(dialog.pending_ai.is_some());
        assert_eq!(dialog.ai_state, AiState::Done);

        dialog.apply_override();
        assert_eq!(dialog.title, "AI 标题");
        assert_eq!(dialog.client, "AI 客户");
        assert!(dialog.skipped_fields.is_empty());
        assert!(dialog.pending_ai.is_none());
        assert!(!dialog.edited.is_edited(AiFormField::Title));
        assert!(dialog.drafts.is_empty());
    }

    #[test]
    fn multi_ai_result_builds_drafts_and_shares_screenshots() {
        let mut dialog = AddDialog::new(Some("project-1".to_string()), true);
        dialog.images.push(image_item(1));
        dialog.images.push(image_item(2));

        dialog.apply_ai_result(
            AiExtractionResult::Ok {
                tasks: vec![
                    extraction("报价单发送", Some("华东客户"), Some("2026-12-19")),
                    extraction("提交消防说明", Some("南方物流"), Some("2026-12-23")),
                ],
            },
            Path::new("."),
        );

        assert_eq!(dialog.drafts.len(), 2);
        assert_eq!(dialog.drafts[0].project_id.as_deref(), Some("project-1"));
        assert_eq!(dialog.drafts[1].client, "南方物流");
        assert!(dialog.skipped_fields.is_empty());
        assert!(dialog.pending_ai.is_none());

        dialog.drafts[1].title.clear();
        let err = dialog.build_inputs().unwrap_err();
        assert_eq!(err, "请填写任务 2 的名称");

        dialog.drafts[1].title = "提交消防说明".to_string();
        let inputs = dialog.build_inputs().unwrap();
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].title, "报价单发送");
        assert_eq!(inputs[1].title, "提交消防说明");
        assert_eq!(inputs[0].screenshots.len(), 2);
        assert_eq!(inputs[1].screenshots.len(), 2);
        assert_eq!(inputs[0].project_id.as_deref(), Some("project-1"));
    }

    #[test]
    fn ai_error_sets_error_state_and_writes_diagnostic() {
        let dir = tempfile::tempdir().unwrap();
        let mut dialog = AddDialog::new(None, true);
        dialog.images.push(image_item(1));
        dialog.apply_ai_result(
            AiExtractionResult::Err {
                error: AiExtractionError {
                    code: AiErrorCode::Network,
                    message: "网络失败".to_string(),
                },
            },
            dir.path(),
        );
        assert_eq!(dialog.ai_state, AiState::Error);
        assert_eq!(dialog.ai_error, "网络失败");
        assert!(dialog.drafts.is_empty());
        let diagnostic_path = dialog.ai_diagnostic.clone().expect("diagnostic path");
        let path = Path::new(&diagnostic_path);
        assert!(path.is_file());
        let content = std::fs::read_to_string(path).unwrap();
        assert!(content.contains("网络失败"));
        assert!(content.contains("imageCount"));
        assert!(!content.contains("sk-"));
        let folder = path.parent().unwrap();
        assert!(std::fs::read_dir(folder).unwrap().count() >= 2);
    }

    #[test]
    fn image_limit_and_manual_validation() {
        let ctx = Context::default();
        let dir = std::env::temp_dir();
        let mut dialog = AddDialog::new(None, false);
        let images: Vec<PendingImage> = (0..13).map(|_| pending_image()).collect();
        dialog.push_images(&ctx, &dir, images);
        assert_eq!(dialog.images.len(), MAX_SCREENSHOTS_PER_TASK);
        assert!(dialog.error.contains("最多 12 张截图"));

        dialog.title.clear();
        assert_eq!(dialog.build_inputs().unwrap_err(), "请先填写任务名称");
        dialog.title = "手动任务".to_string();
        dialog.due_date = "2026/12/19".to_string();
        assert_eq!(
            dialog.build_inputs().unwrap_err(),
            "日期格式应为 YYYY-MM-DD"
        );
        dialog.due_date.clear();
        dialog.due_time = "09:00".to_string();
        assert_eq!(
            dialog.build_inputs().unwrap_err(),
            "填写截止时间前请先填写截止日期"
        );
        dialog.due_time.clear();
        let inputs = dialog.build_inputs().unwrap();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].screenshots.len(), MAX_SCREENSHOTS_PER_TASK);
        assert!(dialog.drafts.is_empty());
    }
}
