use std::path::Path;
use std::sync::mpsc::{ Receiver, TryRecvError};
use std::time::{Duration, Instant};

use chrono::Duration as ChronoDuration;
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, ComboBox, Context, FontId, Frame, Id, Layout, Margin,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, Vec2,
};
use taskmind_core::ai_draft::{
    apply_ai_override, merge_ai_into_form, AiDraftForm, AiEditedFields, AiFormField,
};
use taskmind_core::constants::MAX_SCREENSHOTS_PER_TASK;
use taskmind_core::core::Core;
use taskmind_core::date::{
    get_today_string, is_valid_date_string, is_valid_time_string, now_local,
};
use taskmind_core::models::{
    AiExtractionResult, AiTaskExtraction, CreateTaskInput, Project, RepeatRule, ScreenshotInput,
    SuggestProjectInput,
};

use crate::theme;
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
    has_api_key: bool,
    generation: u64,
    debounce_until: Option<Instant>,
    ai_rx: Option<Receiver<AiJobResult>>,
    pub error: String,
    focus_title: bool,
    project_touched: bool,
    project_suggestion: Option<String>,
    suggest_deadline: Option<Instant>,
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
            has_api_key,
            generation: 0,
            debounce_until: None,
            ai_rx: None,
            error: String::new(),
            focus_title: true,
            project_touched,
            project_suggestion: None,
            suggest_deadline: None,
        }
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
        self.pending_ai = None;
        self.skipped_fields.clear();
    }

    fn poll_ai(&mut self, ctx: &Context) {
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
                self.apply_ai_result(job.result);
            }
            Some(Err(())) => {
                self.ai_rx = None;
                if self.ai_state == AiState::Loading {
                    self.ai_state = AiState::Error;
                    self.ai_error = "AI 识别线程已中断，请重试或手动填写".to_string();
                }
            }
            None => {
                let _ = ctx;
            }
        }
    }

    fn apply_ai_result(&mut self, result: AiExtractionResult) {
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
                    if !self.project_touched {
                        self.suggest_deadline =
                            Some(Instant::now() + Duration::from_millis(350));
                    }
                } else {
                    self.ai_state = AiState::Error;
                    self.ai_error = "没有识别到明确的任务，请手动填写或换一张截图".to_string();
                }
            }
            AiExtractionResult::Err { error } => {
                self.ai_state = AiState::Error;
                self.ai_error = error.message;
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
                    None,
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
        self.poll_ai(ctx);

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

        egui::Modal::new(Id::unique("tm_add_dialog"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(16.0)
                    .shadow(crate::ui_kit::shadow_strong())
                    .inner_margin(Margin::same(18))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(880.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("添加任务").size(17.0).strong().family(crate::ui_kit::bold_family()).color(theme::fg()));
                        ui.label(
                            RichText::new("粘贴一张或多张微信截图让 AI 帮你填，也可以直接手动写。")
                                .size(11.5)
                                .color(theme::muted()),
                        );
                    });
                });
                ui.add_space(6.0);

                let max_h = (ctx.content_rect().height() * 0.72).max(360.0);
                ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
                    ui.columns(2, |columns| {
                        let left = &mut columns[0];
                        if self.drafts.is_empty() {
                            draw_fields(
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
                            );
                        } else {
                            left.label(
                                RichText::new(format!(
                                    "AI 已识别出 {} 个任务草稿，请逐条检查并编辑",
                                    self.drafts.len()
                                ))
                                .size(12.0)
                                .strong().family(crate::ui_kit::bold_family())
                                .color(theme::success()),
                            );
                            left.add_space(4.0);
                            for (index, draft) in self.drafts.iter_mut().enumerate() {
                                Frame::new()
                                    .fill(theme::surface_soft())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(10.0)
                                    .inner_margin(Margin::same(12))
                                    .show(left, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("任务 {}", index + 1))
                                                    .size(12.0)
                                                    .strong().family(crate::ui_kit::bold_family())
                                                    .color(theme::fg()),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("移除")
                                                                    .size(11.0)
                                                                    .color(theme::danger()),
                                                            )
                                                            .fill(theme::danger_soft())
                                                            .small(),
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
                                            None,
                                            false,
                                            true,
                                            &today,
                                            &tomorrow,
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
                    ui.add_space(4.0);
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.add_space(4.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let hint = if self.has_api_key {
                        "AI 会综合所有截图，结果只作为草稿，保存前请检查。"
                    } else {
                        "还没有配置 AI Key，依然可以手动填写并保存。"
                    };
                    ui.label(RichText::new(hint).size(11.0).color(theme::muted()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.drafts.len() > 1 {
                            format!("添加 {} 个任务", self.drafts.len())
                        } else {
                            "添加任务".to_string()
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).color(Color32::WHITE))
                                    .fill(theme::primary()),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
            });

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
        let drop_stroke = if dragging { theme::primary() } else { theme::border() };
        Frame::new()
            .fill(drop_bg)
            .stroke(Stroke::new(1.0, drop_stroke))
            .corner_radius(12.0)
            .inner_margin(Margin::symmetric(12, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    if ui
                        .add_sized(
                            [ui.available_width(), 70.0],
                            egui::Button::new(
                                RichText::new(
                                    "Ctrl+V 粘贴微信截图\n可一次粘贴多张，也可以拖入图片或点击选择文件",
                                )
                                .size(12.0),
                            )
                            .fill(theme::surface()),
                        )
                        .clicked()
                    {
                        *pick_files = true;
                    }
                });
            });
        ui.add_space(6.0);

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
                .fill(theme::surface_soft())
                .stroke(Stroke::new(1.0, theme::border()))
                .corner_radius(8.0)
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "还没有配置 AI Key（设置页将在 M4 提供；测试可用 TASKMIND_AI_KEY）：依然可以手动填写并保存，截图会随任务保存。",
                        )
                        .size(11.5)
                        .color(theme::muted()),
                    );
                });
            return;
        }
        if n == 0 {
            Frame::new()
                .fill(theme::surface_soft())
                .stroke(Stroke::new(1.0, theme::border()))
                .corner_radius(8.0)
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "先粘贴一张或多张微信截图。AI 会综合所有截图识别任务名称、内容、时间，并写好备注；你手动修改过的字段不会被后续识别覆盖。",
                        )
                        .size(11.5)
                        .color(theme::muted()),
                    );
                });
            return;
        }
        match self.ai_state {
            AiState::Idle => {
                ui.label(
                    RichText::new(format!("已附加 {n} 张截图，正在准备自动识别…"))
                        .size(11.5)
                        .color(theme::muted()),
                );
            }
            AiState::Loading => {
                Frame::new()
                    .fill(theme::surface_soft())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(8.0)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "AI 正在综合分析 {n} 张截图，会合并同一任务的多条消息，也会拆分多个独立任务；你手动改过的字段会保留。"
                            ))
                            .size(11.5)
                            .color(theme::muted()),
                        );
                    });
            }
            AiState::Done => {
                Frame::new()
                    .fill(theme::success_bg())
                    .stroke(Stroke::new(1.0, Color32::from_rgb(0xa7, 0xf3, 0xd0)))
                    .corner_radius(8.0)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        if !self.drafts.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "AI 已识别出 {} 个任务草稿，请逐条检查标题、项目和截止时间后再添加；不需要的草稿可以移除。",
                                    self.drafts.len()
                                ))
                                .size(11.5)
                                .color(theme::success()),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "AI 已结合 {n} 张截图填写，请检查后再添加。"
                                ))
                                .size(11.5)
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
                                        .size(11.0)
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
                    .stroke(Stroke::new(1.0, Color32::from_rgb(0xfc, 0xa5, 0xa5)))
                    .corner_radius(8.0)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&self.ai_error).size(11.5).color(theme::danger()));
                        ui.horizontal(|ui| {
                            if ui.small_button("重试识别全部").clicked() {
                                *retry_ai = true;
                            }
                        });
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
        }
    }
}

fn ui_labels(ui: &mut Ui, count: usize) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("截图").size(12.0).strong().family(crate::ui_kit::bold_family()).color(theme::muted()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{count} / {MAX_SCREENSHOTS_PER_TASK}"))
                    .size(11.0)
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
) {
    let gap = if compact { 4.0 } else { 6.0 };
    let title_label = ui.label(RichText::new("任务名称").size(12.0).color(theme::muted()));
    let title_resp = ui
        .add(
            TextEdit::singleline(fields.title)
                .id(Id::unique(format!("{prefix}_title")))
                .hint_text("例如：去金色家园 3 栋 502 安装窗帘")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(title_label.id);
    if focus_title {
        title_resp.request_focus();
    }
    ui.add_space(gap);
    let content_label = ui.label(RichText::new("内容").size(12.0).color(theme::muted()));
    ui.add(
        TextEdit::multiline(fields.content)
            .id(Id::unique(format!("{prefix}_content")))
            .desired_rows(if compact { 2 } else { 3 })
            .desired_width(f32::INFINITY)
            .hint_text("任务说明（可选）"),
    )
    .labelled_by(content_label.id);
    ui.add_space(gap);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            let client_label = ui.label(RichText::new("客户 / 来源").size(12.0).color(theme::muted()));
            ui.add(
                TextEdit::singleline(fields.client)
                    .id(Id::unique(format!("{prefix}_client")))
                    .desired_width(if compact { 150.0 } else { 190.0 })
                    .hint_text("客户名称（可选）"),
            )
            .labelled_by(client_label.id);
        });
        ui.vertical(|ui| {
            ui.label(RichText::new("项目").size(12.0).color(theme::muted()));
            let selected_text = fields
                .project_id
                .as_ref()
                .and_then(|id| projects.iter().find(|project| &project.id == id))
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "未关联项目".to_string());
            ComboBox::from_id_salt(format!("{prefix}_project"))
                .selected_text(selected_text)
                .width(if compact { 160.0 } else { 190.0 })
                .show_ui(ui, |ui| {
                    ui.selectable_value(fields.project_id, None, "未关联项目");
                    for project in projects {
                        ui.selectable_value(
                            fields.project_id,
                            Some(project.id.clone()),
                            &project.name,
                        );
                    }
                });
        });
    });
    ui.add_space(gap);
    let due_label = ui.label(RichText::new("截止时间").size(12.0).color(theme::muted()));
    ui.horizontal(|ui| {
        let date_w = if compact { 104.0 } else { 120.0 };
        ui.add(
            TextEdit::singleline(fields.due_date)
                .id(Id::unique(format!("{prefix}_date")))
                .desired_width(date_w)
                .hint_text("YYYY-MM-DD"),
        )
        .labelled_by(due_label.id);
        ui.add(
            TextEdit::singleline(fields.due_time)
                .id(Id::unique(format!("{prefix}_time")))
                .desired_width(64.0)
                .hint_text("HH:MM"),
        )
        .labelled_by(due_label.id);
        if ui.small_button("今天").clicked() {
            *fields.due_date = today.to_string();
        }
        if ui.small_button("明天").clicked() {
            *fields.due_date = tomorrow.to_string();
        }
        if ui.small_button("清除").clicked() {
            fields.due_date.clear();
            fields.due_time.clear();
        }
    });
    if let Some(repeat) = repeat {
        ui.add_space(gap);
        ui.label(RichText::new("重复").size(12.0).color(theme::muted()));
        let repeat_text = repeat
            .as_ref()
            .map(|rule| rule.label().to_string())
            .unwrap_or_else(|| "不重复".to_string());
        ComboBox::from_id_salt(format!("{prefix}_repeat"))
            .selected_text(repeat_text)
            .width(140.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(repeat, None, "不重复");
                for rule in [RepeatRule::Daily, RepeatRule::Weekly, RepeatRule::Monthly] {
                    ui.selectable_value(repeat, Some(rule), rule.label());
                }
            });
    }
    ui.add_space(gap);
    let notes_label = ui.label(RichText::new("备注").size(12.0).color(theme::muted()));
    ui.add(
        TextEdit::multiline(fields.notes)
            .id(Id::unique(format!("{prefix}_notes")))
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("备注（可选）"),
    )
    .labelled_by(notes_label.id);
    ui.add_space(gap);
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

        dialog.apply_ai_result(AiExtractionResult::Ok {
            tasks: vec![extraction("AI 标题", Some("AI 客户"), Some("2026-12-20"))],
        });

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

        dialog.apply_ai_result(AiExtractionResult::Ok {
            tasks: vec![
                extraction("报价单发送", Some("华东客户"), Some("2026-12-19")),
                extraction("提交消防说明", Some("南方物流"), Some("2026-12-23")),
            ],
        });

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
    fn ai_error_sets_error_state() {
        let mut dialog = AddDialog::new(None, true);
        dialog.images.push(image_item(1));
        dialog.apply_ai_result(AiExtractionResult::Err {
            error: AiExtractionError {
                code: AiErrorCode::Network,
                message: "网络失败".to_string(),
            },
        });
        assert_eq!(dialog.ai_state, AiState::Error);
        assert_eq!(dialog.ai_error, "网络失败");
        assert!(dialog.drafts.is_empty());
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
