use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui::{
    self, Context, Frame, Id, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Vec2,
};
use taskmind_core::ai_service;
use taskmind_core::backup::{stage_import, timestamp_for_file, write_pending_import};
use taskmind_core::constants::APP_VERSION;
use taskmind_core::core::Core;
use taskmind_core::date::is_valid_time_string;
use taskmind_core::models::{AiConnectionResult, UpdateCheckResult};
use taskmind_core::settings::{
    AiConfigPatch, AiProvider, AppSettings, BackupPatch, BallPatch, BallSettings,
    NotificationPatch, SettingsPatch, ThemeMode,
};
use taskmind_core::update_service;

use crate::theme;
use crate::ui_kit::{self, ButtonSize, ButtonVariant, Icon};
use crate::updater::{self, DownloadedUpdate, UpdateDownloadEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Ai,
    Notifications,
    Appearance,
    Backup,
    Update,
    About,
}

pub struct SettingsUi {
    pub open: bool,
    tab: SettingsTab,
    api_key_input: String,
    show_key: bool,
    provider: AiProvider,
    base_url: String,
    model: String,
    ai_test_rx: Option<Receiver<AiConnectionResult>>,
    ai_testing: bool,
    ai_test_message: String,
    notifications_enabled: bool,
    morning_time: String,
    daily_summary: bool,
    due_reminders: bool,
    theme_mode: ThemeMode,
    ball_visible: bool,
    ball_size: i64,
    import_confirm: Option<PendingImportConfirm>,
    autostart: bool,
    autostart_initial: bool,
    backup_auto: bool,
    backup_keep: i64,
    update_rx: Option<Receiver<UpdateCheckResult>>,
    update_checking: bool,
    update_result: Option<UpdateCheckResult>,
    update_download_rx: Option<Receiver<UpdateDownloadEvent>>,
    update_downloading: bool,
    update_download: Option<DownloadedUpdate>,
    update_progress: (u64, Option<u64>),
    update_download_message: Option<(String, bool)>,
    error: String,
}

pub struct SettingsOutcome {
    pub ball: Option<BallSettings>,
    pub reset_ball: bool,
    pub test_notification: bool,
    pub install_update: Option<DownloadedUpdate>,
    pub notice: Option<(String, bool)>,
}

struct PendingImportConfirm {
    staging_dir: PathBuf,
}

impl Default for SettingsUi {
    fn default() -> Self {
        Self {
            open: false,
            tab: SettingsTab::Ai,
            api_key_input: String::new(),
            show_key: false,
            provider: AiProvider::OpenCodeGo,
            base_url: String::new(),
            model: String::new(),
            ai_test_rx: None,
            ai_testing: false,
            ai_test_message: String::new(),
            notifications_enabled: true,
            morning_time: "09:00".to_string(),
            daily_summary: true,
            due_reminders: true,
            theme_mode: ThemeMode::System,
            ball_visible: true,
            ball_size: taskmind_core::constants::DEFAULT_BALL_SIZE as i64,
            import_confirm: None,
            autostart: false,
            autostart_initial: false,
            backup_auto: true,
            backup_keep: 7,
            update_rx: None,
            update_checking: false,
            update_result: None,
            update_download_rx: None,
            update_downloading: false,
            update_download: None,
            update_progress: (0, None),
            update_download_message: None,
            error: String::new(),
        }
    }
}

impl SettingsUi {
    pub fn open_from(&mut self, settings: &AppSettings) {
        self.cancel_pending_import();
        self.open = true;
        self.error.clear();
        self.api_key_input.clear();
        self.show_key = false;
        self.provider = settings.ai.provider;
        self.base_url = settings.ai.base_url.clone();
        self.model = settings.ai.model.clone();
        self.notifications_enabled = settings.notifications.enabled;
        self.morning_time = settings.notifications.morning_time.clone();
        self.daily_summary = settings.notifications.daily_summary;
        self.due_reminders = settings.notifications.due_time_reminders;
        self.theme_mode = settings.theme;
        self.ball_visible = settings.ball.visible;
        self.ball_size = settings.ball.size;
        self.autostart = settings.autostart;
        self.autostart_initial = settings.autostart;
        self.backup_auto = settings.backup.auto_enabled;
        self.backup_keep = settings.backup.keep_count;
        self.ai_test_message.clear();
        self.ai_testing = false;
        self.update_result = None;
        self.update_checking = false;
        self.update_rx = None;
        self.update_download_rx = None;
        self.update_downloading = false;
        self.update_download = None;
        self.update_progress = (0, None);
        self.update_download_message = None;
    }

    fn cancel_pending_import(&mut self) {
        if let Some(pending) = self.import_confirm.take() {
            let _ = std::fs::remove_dir_all(&pending.staging_dir);
        }
    }

    #[cfg(test)]
    pub(crate) fn has_pending_import_confirm(&self) -> bool {
        self.import_confirm.is_some()
    }

    #[cfg(test)]
    pub(crate) fn error_message(&self) -> &str {
        &self.error
    }

    #[cfg(test)]
    pub(crate) fn set_update_result_for_test(&mut self, result: UpdateCheckResult) {
        self.tab = SettingsTab::Update;
        self.update_checking = false;
        self.update_rx = None;
        self.update_result = Some(result);
        self.update_download_rx = None;
        self.update_downloading = false;
        self.update_download = None;
        self.update_progress = (0, None);
        self.update_download_message = None;
    }

    #[cfg(test)]
    pub(crate) fn set_downloaded_update_for_test(&mut self, downloaded: DownloadedUpdate) {
        self.tab = SettingsTab::Update;
        self.update_downloading = false;
        self.update_download_rx = None;
        self.update_download_message = Some((
            format!("v{} 更新已下载，重启后完成安装", downloaded.version),
            false,
        ));
        self.update_download = Some(downloaded);
    }

    /// 选择备份文件后校验并暂存，成功后进入二次确认。
    pub(crate) fn begin_import(&mut self, data_dir: &Path, zip_path: &Path) {
        self.cancel_pending_import();
        match stage_import(data_dir, zip_path) {
            Ok(staging_dir) => {
                self.error.clear();
                self.import_confirm = Some(PendingImportConfirm { staging_dir });
            }
            Err(error) => {
                self.import_confirm = None;
                self.error = format!("导入备份失败：{}", error.0);
            }
        }
    }

    /// 返回 true 表示 Esc 已被导入确认弹窗消费。
    pub(crate) fn handle_escape(&mut self) -> bool {
        if self.import_confirm.is_some() {
            self.cancel_pending_import();
            self.error.clear();
            true
        } else {
            false
        }
    }

    fn spawn_ai_test(&mut self, ctx: &Context, data_dir: PathBuf) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let result = match taskmind_core::settings::Settings::load(&data_dir) {
                Ok(settings) => ai_service::test_connection(&settings),
                Err(error) => AiConnectionResult {
                    ok: false,
                    message: error.0,
                    latency_ms: None,
                },
            };
            let _ = tx.send(result);
            ctx_clone.request_repaint();
        });
        self.ai_test_rx = Some(rx);
        self.ai_testing = true;
        self.ai_test_message.clear();
    }

    fn spawn_update_check(&mut self, ctx: &Context) {
        self.update_download_rx = None;
        self.update_downloading = false;
        self.update_download = None;
        self.update_progress = (0, None);
        self.update_download_message = None;
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let result = update_service::check_updates(APP_VERSION);
            let _ = tx.send(result);
            ctx_clone.request_repaint();
        });
        self.update_rx = Some(rx);
        self.update_checking = true;
        self.update_result = None;
    }

    pub fn show(&mut self, ctx: &Context, core: &mut Core) -> SettingsOutcome {
        let mut outcome = SettingsOutcome {
            ball: None,
            reset_ball: false,
            test_notification: false,
            install_update: None,
            notice: None,
        };
        if !self.open {
            return outcome;
        }
        if let Some(rx) = self.ai_test_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                self.ai_test_rx = None;
                self.ai_testing = false;
                let latency = result
                    .latency_ms
                    .map(|ms| format!("（{} ms）", ms))
                    .unwrap_or_default();
                self.ai_test_message = format!("{}{}", result.message, latency);
            }
        }
        if let Some(rx) = self.update_rx.as_ref() {
            if let Ok(result) = rx.try_recv() {
                self.update_rx = None;
                self.update_checking = false;
                self.update_result = Some(result);
            }
        }
        let mut progress_update: Option<(u64, Option<u64>)> = None;
        let mut download_finished: Option<Result<DownloadedUpdate, String>> = None;
        if let Some(rx) = self.update_download_rx.as_ref() {
            while let Ok(event) = rx.try_recv() {
                match event {
                    UpdateDownloadEvent::Progress { downloaded, total } => {
                        progress_update = Some((downloaded, total));
                    }
                    UpdateDownloadEvent::Finished(result) => {
                        download_finished = Some(result);
                    }
                }
            }
        }
        if let Some(progress) = progress_update {
            self.update_progress = progress;
        }
        if let Some(result) = download_finished {
            self.update_download_rx = None;
            self.update_downloading = false;
            match result {
                Ok(downloaded) => {
                    self.update_download_message = Some((
                        format!("v{} 更新已下载，重启后完成安装", downloaded.version),
                        false,
                    ));
                    self.update_download = Some(downloaded);
                }
                Err(error) => {
                    self.update_download = None;
                    self.update_download_message = Some((error, true));
                }
            }
        }
        if self.ai_testing || self.update_checking || self.update_downloading {
            ctx.request_repaint_after(Duration::from_millis(150));
        }

        let public = core.settings.public();
        let data_dir = core.settings.data_dir().to_path_buf();
        let mut close = false;
        let mut save_ai_key = false;
        let mut clear_ai_key = false;
        let mut save_ai_config = false;
        let mut start_ai_test = false;
        let mut save_notifications = false;
        let mut test_notify = false;
        let mut save_appearance = false;
        let mut save_backup = false;
        let mut manual_backup = false;
        let mut open_backup_dir = false;
        let mut export_backup = false;
        let mut import_backup = false;
        let mut open_data_dir = false;
        let mut check_update = false;
        let mut download_update = false;
        let mut install_update = false;
        let mut open_release = false;

        let settings_modal = egui::Modal::new(Id::unique("tm_settings_dialog"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(20.0)
                    .shadow(ui_kit::shadow_strong())
                    .inner_margin(Margin::same(24))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(820.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("设置")
                            .font(ui_kit::display(24.0))
                            .color(theme::fg()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (tab, label) in [
                        (SettingsTab::Ai, "AI 识别"),
                        (SettingsTab::Notifications, "提醒"),
                        (SettingsTab::Appearance, "外观与启动"),
                        (SettingsTab::Backup, "数据与备份"),
                        (SettingsTab::Update, "更新"),
                        (SettingsTab::About, "关于"),
                    ] {
                        if ui_kit::button(
                            ui,
                            label,
                            None,
                            if self.tab == tab {
                                ButtonVariant::Soft
                            } else {
                                ButtonVariant::Ghost
                            },
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            self.tab = tab;
                        }
                    }
                });
                ui.add_space(8.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                if !self.error.is_empty() {
                    ui.colored_label(theme::danger(), &self.error);
                    ui.add_space(6.0);
                }

                let settings_body_h = (ctx.content_rect().height() * 0.60).clamp(260.0, 520.0);
                ScrollArea::vertical()
                    .max_height(settings_body_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let row_label = |ui: &mut egui::Ui, text: &str| {
                            ui.add_sized(
                                [86.0, 22.0],
                                egui::Label::new(
                                    RichText::new(text)
                                        .size(12.0)
                                        .family(ui_kit::medium_family())
                                        .color(theme::muted()),
                                ),
                            );
                        };
                        match self.tab {
                            SettingsTab::Ai => {
                                ui_kit::section_title(ui, "AI 识别");
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (dot_rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                    ui.painter().circle_filled(
                                        dot_rect.center(),
                                        3.5,
                                        if public.has_api_key {
                                            theme::success()
                                        } else {
                                            theme::warning()
                                        },
                                    );
                                    ui.label(
                                        RichText::new(if public.has_api_key {
                                            "API Key 已配置（本机加密保存）"
                                        } else {
                                            "未配置 API Key，可手动添加任务"
                                        })
                                        .size(12.5)
                                        .color(theme::muted()),
                                    );
                                });
                                ui.add_space(8.0);
                                ui_kit::field_label(ui, "API Key");
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    ui.add(
                                        TextEdit::singleline(&mut self.api_key_input)
                                            .id(Id::unique("tm_settings_api_key"))
                                            .password(!self.show_key)
                                            .hint_text(
                                                RichText::new(
                                                    "粘贴 OpenCode Go 或兼容接口的 API Key",
                                                )
                                                .color(theme::faint()),
                                            )
                                            .desired_width(440.0)
                                            .margin(Margin::symmetric(11, 9)),
                                    );
                                    ui.checkbox(&mut self.show_key, "显示");
                                });
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if ui_kit::button(
                                        ui,
                                        "保存 Key",
                                        None,
                                        ButtonVariant::Primary,
                                        ButtonSize::Sm,
                                    )
                                    .clicked()
                                    {
                                        save_ai_key = true;
                                    }
                                    if ui_kit::button_enabled(
                                        ui,
                                        "清除 Key",
                                        None,
                                        ButtonVariant::Secondary,
                                        ButtonSize::Sm,
                                        public.has_api_key,
                                    )
                                    .clicked()
                                    {
                                        clear_ai_key = true;
                                    }
                                    if ui_kit::button_enabled(
                                        ui,
                                        "测试连接",
                                        None,
                                        ButtonVariant::Secondary,
                                        ButtonSize::Sm,
                                        !self.ai_testing,
                                    )
                                    .clicked()
                                    {
                                        start_ai_test = true;
                                    }
                                });
                                if !self.ai_test_message.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(&self.ai_test_message)
                                            .size(12.0)
                                            .color(theme::muted()),
                                    );
                                }
                                ui.add_space(12.0);
                                ui_kit::section_title(ui, "模型配置");
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    row_label(ui, "服务");
                                    let options = vec![
                                        "OpenCode Go".to_string(),
                                        "自定义兼容接口".to_string(),
                                    ];
                                    let selected_idx = match self.provider {
                                        AiProvider::OpenCodeGo => 0,
                                        AiProvider::Custom => 1,
                                    };
                                    if let Some(index) = ui_kit::select(
                                        ui,
                                        "tm_settings_provider",
                                        Some(selected_idx),
                                        "OpenCode Go",
                                        &options,
                                        210.0,
                                    ) {
                                        self.provider = if index == 0 {
                                            AiProvider::OpenCodeGo
                                        } else {
                                            AiProvider::Custom
                                        };
                                    }
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    row_label(ui, "Base URL");
                                    ui_kit::text_input(
                                        ui,
                                        Id::unique("tm_settings_base_url"),
                                        &mut self.base_url,
                                        "https://…",
                                        440.0,
                                    );
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    row_label(ui, "模型");
                                    ui_kit::text_input(
                                        ui,
                                        Id::unique("tm_settings_model"),
                                        &mut self.model,
                                        "模型名称",
                                        300.0,
                                    );
                                });
                                ui.add_space(8.0);
                                if ui_kit::button(
                                    ui,
                                    "保存模型配置",
                                    None,
                                    ButtonVariant::Secondary,
                                    ButtonSize::Sm,
                                )
                                .clicked()
                                {
                                    save_ai_config = true;
                                }
                            }
                            SettingsTab::Notifications => {
                                ui_kit::section_title(ui, "提醒");
                                ui.label(
                                    RichText::new("挂起和已完成的任务不会触发提醒。")
                                        .size(12.5)
                                        .color(theme::muted()),
                                );
                                ui.add_space(6.0);
                                ui.checkbox(&mut self.notifications_enabled, "开启提醒");
                                ui.checkbox(&mut self.daily_summary, "每日早间汇总");
                                ui.horizontal(|ui| {
                                    row_label(ui, "早间汇总时间");
                                    ui_kit::text_input(
                                        ui,
                                        Id::unique("tm_settings_morning"),
                                        &mut self.morning_time,
                                        "HH:MM",
                                        80.0,
                                    );
                                });
                                ui.checkbox(
                                    &mut self.due_reminders,
                                    "到点提醒（设置了具体时间的任务在截止时间提醒）",
                                );
                                if !self.notifications_enabled {
                                    ui.label(
                                        RichText::new(
                                            "提醒已关闭，打开后到点提醒与稍后提醒才会生效",
                                        )
                                        .size(12.0)
                                        .color(theme::muted()),
                                    );
                                }
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if ui_kit::button(
                                        ui,
                                        "保存提醒设置",
                                        None,
                                        ButtonVariant::Primary,
                                        ButtonSize::Sm,
                                    )
                                    .clicked()
                                    {
                                        save_notifications = true;
                                    }
                                    if ui_kit::button(
                                        ui,
                                        "发送测试通知",
                                        None,
                                        ButtonVariant::Secondary,
                                        ButtonSize::Sm,
                                    )
                                    .clicked()
                                    {
                                        test_notify = true;
                                    }
                                });
                            }
                            SettingsTab::Appearance => {
                                ui_kit::section_title(ui, "外观");
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    row_label(ui, "主题");
                                    let options = vec![
                                        "跟随系统".to_string(),
                                        "浅色".to_string(),
                                        "深色".to_string(),
                                    ];
                                    let selected_idx = match self.theme_mode {
                                        ThemeMode::System => 0,
                                        ThemeMode::Light => 1,
                                        ThemeMode::Dark => 2,
                                    };
                                    if let Some(index) = ui_kit::select(
                                        ui,
                                        "tm_settings_theme",
                                        Some(selected_idx),
                                        "跟随系统",
                                        &options,
                                        170.0,
                                    ) {
                                        self.theme_mode = match index {
                                            1 => ThemeMode::Light,
                                            2 => ThemeMode::Dark,
                                            _ => ThemeMode::System,
                                        };
                                    }
                                });
                                ui.add_space(14.0);
                                ui_kit::section_title(ui, "浮球与启动");
                                ui.add_space(4.0);
                                ui.checkbox(&mut self.ball_visible, "显示桌面浮球");
                                ui.horizontal(|ui| {
                                    if ui_kit::button(
                                        ui,
                                        "重置浮球位置",
                                        None,
                                        ButtonVariant::Ghost,
                                        ButtonSize::Xs,
                                    )
                                    .clicked()
                                    {
                                        outcome.reset_ball = true;
                                    }
                                });
                                Frame::new()
                                    .fill(theme::surface_soft())
                                    .stroke(Stroke::new(1.0, theme::border()))
                                    .corner_radius(14.0)
                                    .inner_margin(Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new("浮球大小")
                                                        .size(12.5)
                                                        .family(ui_kit::medium_family())
                                                        .color(theme::fg()),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "当前 {}px。拖到屏幕边缘会自动缩小贴边，拖离后恢复大小。",
                                                        self.ball_size
                                                    ))
                                                    .size(11.5)
                                                    .color(theme::muted()),
                                                );
                                            });
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.allocate_ui_with_layout(
                                                        Vec2::new(52.0, 48.0),
                                                        egui::Layout::top_down(egui::Align::Center),
                                                        |ui| {
                                                            ui.spacing_mut().item_spacing.y = 3.0;
                                                            let (rect, _) = ui.allocate_exact_size(
                                                                Vec2::splat(36.0),
                                                                Sense::hover(),
                                                            );
                                                            let diameter = 12.0
                                                                + (self.ball_size - 56) as f32
                                                                    * 0.36;
                                                            crate::ball::paint_ball_preview(
                                                                ui.painter(),
                                                                rect.center(),
                                                                diameter,
                                                            );
                                                            ui.label(
                                                                RichText::new("预览")
                                                                    .size(11.0)
                                                                    .color(theme::faint()),
                                                            );
                                                        },
                                                    );
                                                    ui.add_space(12.0);
                                                    ui.spacing_mut().slider_width = 140.0;
                                                    ui.add(
                                                        egui::Slider::new(
                                                            &mut self.ball_size,
                                                            taskmind_core::constants::MIN_BALL_SIZE
                                                                as i64
                                                                ..=taskmind_core::constants::MAX_BALL_SIZE
                                                                    as i64,
                                                        )
                                                        .step_by(8.0)
                                                        .show_value(false)
                                                        .handle_shape(egui::style::HandleShape::Circle),
                                                    );
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(4.0);
                                ui.checkbox(
                                    &mut self.autostart,
                                    "开机自动启动（--hidden 到托盘与浮球）",
                                );
                                ui.add_space(8.0);
                                if ui_kit::button(
                                    ui,
                                    "保存外观与启动设置",
                                    None,
                                    ButtonVariant::Primary,
                                    ButtonSize::Sm,
                                )
                                .clicked()
                                {
                                    save_appearance = true;
                                }
                            }
                            SettingsTab::Backup => {
                                ui_kit::section_title(ui, "数据与备份");
                                ui.label(
                                    RichText::new(format!("数据目录：{}", data_dir.display()))
                                        .size(11.5)
                                        .color(theme::muted()),
                                );
                                ui.add_space(6.0);
                                ui.checkbox(&mut self.backup_auto, "自动备份");
                                ui.horizontal(|ui| {
                                    row_label(ui, "保留最近份数");
                                    ui.add(
                                        egui::DragValue::new(&mut self.backup_keep)
                                            .range(1..=30),
                                    );
                                    if ui_kit::button(
                                        ui,
                                        "保存备份设置",
                                        None,
                                        ButtonVariant::Secondary,
                                        ButtonSize::Sm,
                                    )
                                    .clicked()
                                    {
                                        save_backup = true;
                                    }
                                });
                                let last = public
                                    .backup
                                    .last_backup_at
                                    .as_deref()
                                    .map(|v| taskmind_core::date::format_timestamp(Some(v)))
                                    .unwrap_or_else(|| "尚未备份".to_string());
                                ui.label(
                                    RichText::new(format!("最近自动备份：{last}"))
                                        .size(11.5)
                                        .color(theme::muted()),
                                );
                                if let Some(error) = public.backup.last_backup_error.as_deref() {
                                    if !error.is_empty() {
                                        ui.colored_label(
                                            theme::danger(),
                                            format!("最近错误：{error}"),
                                        );
                                    }
                                }
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                    if ui_kit::button(
                                        ui,
                                        "立即备份",
                                        None,
                                        ButtonVariant::Primary,
                                        ButtonSize::Sm,
                                    )
                                    .clicked()
                                    {
                                        manual_backup = true;
                                    }
                                    for label in [
                                        "打开备份目录",
                                        "导出备份",
                                        "导入备份",
                                        "打开数据目录",
                                    ] {
                                        if ui_kit::button(
                                            ui,
                                            label,
                                            None,
                                            ButtonVariant::Secondary,
                                            ButtonSize::Sm,
                                        )
                                        .clicked()
                                        {
                                            match label {
                                                "打开备份目录" => open_backup_dir = true,
                                                "导出备份" => export_backup = true,
                                                "导入备份" => import_backup = true,
                                                _ => open_data_dir = true,
                                            }
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "备份包包含数据库、截图与设置，不包含 API Key；导入备份后需重启生效。",
                                    )
                                    .size(11.5)
                                    .color(theme::muted()),
                                );
                            }
                            SettingsTab::Update => {
                                ui_kit::section_title(ui, "更新");
                                ui.label(
                                    RichText::new(format!("当前版本：v{APP_VERSION}"))
                                        .size(12.5)
                                        .color(theme::muted()),
                                );
                                ui.label(
                                    RichText::new(
                                        "检查 GitHub 上公开的最新版本，不会发送本机任务或设置数据。",
                                    )
                                    .size(12.0)
                                    .color(theme::muted()),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if ui_kit::button_enabled(
                                        ui,
                                        "检查更新",
                                        None,
                                        ButtonVariant::Primary,
                                        ButtonSize::Sm,
                                        !self.update_checking && !self.update_downloading,
                                    )
                                    .clicked()
                                    {
                                        check_update = true;
                                    }
                                    if self.update_checking {
                                        ui.label(
                                            RichText::new("正在检查更新…")
                                                .size(12.0)
                                                .color(theme::muted()),
                                        );
                                    }
                                });
                                if let Some(result) = &self.update_result {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(&result.message)
                                            .size(13.0)
                                            .family(ui_kit::medium_family())
                                            .color(if result.ok {
                                                theme::fg()
                                            } else {
                                                theme::danger()
                                            }),
                                    );
                                    if result.update_available == Some(true) {
                                        if let Some(version) = &result.latest_version {
                                            ui.label(
                                                RichText::new(format!("最新版本：v{version}"))
                                                    .size(12.5)
                                                    .color(theme::fg()),
                                            );
                                        }
                                        if let Some(notes) = result
                                            .notes
                                            .as_deref()
                                            .filter(|n| !n.trim().is_empty())
                                        {
                                            ui.add_space(4.0);
                                            Frame::new()
                                                .fill(theme::surface_soft())
                                                .stroke(Stroke::new(1.0, theme::border()))
                                                .corner_radius(12.0)
                                                .inner_margin(Margin::same(12))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(notes)
                                                            .size(12.0)
                                                            .color(theme::muted()),
                                                    );
                                                });
                                        }
                                        ui.add_space(6.0);
                                        Frame::new()
                                            .fill(theme::warning_soft())
                                            .stroke(Stroke::new(1.0, theme::warning_border()))
                                            .corner_radius(10.0)
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(
                                                        "当前版本未做代码签名，Windows 安装时可能提示 SmartScreen；更新不会静默安装，下载完成后由你确认重启。",
                                                    )
                                                    .size(11.5)
                                                    .color(theme::warning()),
                                                );
                                            });
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                            if self.update_download.is_some() {
                                                if ui_kit::button(
                                                    ui,
                                                    "重启并安装更新",
                                                    Some(Icon::Download),
                                                    ButtonVariant::Primary,
                                                    ButtonSize::Sm,
                                                )
                                                .clicked()
                                                {
                                                    install_update = true;
                                                }
                                            } else if ui_kit::button_enabled(
                                                ui,
                                                if self.update_downloading {
                                                    "正在下载更新…"
                                                } else {
                                                    "下载并安装更新"
                                                },
                                                Some(Icon::Download),
                                                ButtonVariant::Primary,
                                                ButtonSize::Sm,
                                                !self.update_downloading,
                                            )
                                            .clicked()
                                            {
                                                download_update = true;
                                            }
                                            if ui_kit::button(
                                                ui,
                                                "打开发布页",
                                                Some(Icon::ExternalLink),
                                                ButtonVariant::Secondary,
                                                ButtonSize::Sm,
                                            )
                                            .clicked()
                                            {
                                                open_release = true;
                                            }
                                        });
                                        if self.update_downloading {
                                            ui.add_space(4.0);
                                            let (done, total) = self.update_progress;
                                            let text = match total {
                                                Some(total) if total > 0 => format!(
                                                    "正在下载更新… {:.1} / {:.1} MB",
                                                    done as f64 / 1_048_576.0,
                                                    total as f64 / 1_048_576.0
                                                ),
                                                _ => format!(
                                                    "正在下载更新… {:.1} MB",
                                                    done as f64 / 1_048_576.0
                                                ),
                                            };
                                            ui.label(
                                                RichText::new(text)
                                                    .size(12.0)
                                                    .color(theme::muted()),
                                            );
                                            if let Some(total) = total.filter(|total| *total > 0) {
                                                let fraction =
                                                    (done as f32 / total as f32).clamp(0.0, 1.0);
                                                ui.add(
                                                    egui::ProgressBar::new(fraction)
                                                        .desired_width(360.0)
                                                        .show_percentage(),
                                                );
                                            }
                                        }
                                        if let Some((message, is_error)) =
                                            &self.update_download_message
                                        {
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(message)
                                                    .size(12.0)
                                                    .color(if *is_error {
                                                        theme::danger()
                                                    } else {
                                                        theme::muted()
                                                    }),
                                            );
                                            if *is_error {
                                                ui.label(
                                                    RichText::new(
                                                        "可以点击「打开发布页」手动下载。",
                                                    )
                                                    .size(11.5)
                                                    .color(theme::muted()),
                                                );
                                            }
                                        } else if self.update_download.is_none()
                                            && !self.update_downloading
                                        {
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(
                                                    "可以尝试自动下载安装；如果自动更新失败，会自动提示并保留「打开发布页」手动下载入口。",
                                                )
                                                .size(11.5)
                                                .color(theme::muted()),
                                            );
                                        }
                                    }
                                }
                            }
                            SettingsTab::About => {
                                ui_kit::section_title(ui, "关于");
                                ui.label(
                                    RichText::new(format!("TaskMind v{APP_VERSION}"))
                                        .size(13.5)
                                        .family(ui_kit::medium_family())
                                        .color(theme::fg()),
                                );
                                ui.label(
                                    RichText::new(
                                        "把客户的活接住：微信截图 → AI 提取任务 → 确认 → 视图管理与桌面浮球。",
                                    )
                                    .size(12.5)
                                    .color(theme::muted()),
                                );
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(format!("数据目录：{}", data_dir.display()))
                                        .size(11.5)
                                        .color(theme::muted()),
                                );
                                ui.label(
                                    RichText::new(
                                        "数据全部保存在本机，不上传云端；API Key 使用 Windows DPAPI 加密。",
                                    )
                                    .size(11.5)
                                    .color(theme::muted()),
                                );
                            }
                        }
                    });
                ui.add_space(8.0);
                ui_kit::hairline(ui, theme::border());
            });
        if settings_modal.backdrop_response.clicked() {
            close = true;
        }

        let mut import_decision: Option<bool> = None;
        if self.import_confirm.is_some() {
            let import_modal = egui::Modal::new(Id::unique("tm_import_confirm"))
                .frame(
                    Frame::new()
                        .fill(theme::surface())
                        .corner_radius(20.0)
                        .shadow(ui_kit::shadow_strong())
                        .inner_margin(Margin::same(24))
                        .stroke(Stroke::new(1.0, theme::border())),
                )
                .show(ctx, |ui| {
                    ui.set_width(480.0);
                    ui.label(
                        RichText::new("导入备份")
                            .font(ui_kit::display(21.0))
                            .color(theme::fg()),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("导入会替换当前任务、项目和截图数据。")
                            .size(13.0)
                            .color(theme::fg()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "当前数据会先自动备份到数据目录下的 pre-import-* 文件夹。API Key 不会从备份恢复，本机已保存的 Key 会保留。",
                        )
                        .size(12.0)
                        .color(theme::muted()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "确认后将写入待导入标记，请退出并重新打开 TaskMind 完成导入。",
                        )
                        .size(12.0)
                        .color(theme::muted()),
                    );
                    ui.add_space(12.0);
                    ui_kit::hairline(ui, theme::border());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui_kit::button(
                            ui,
                            "取消",
                            None,
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                        )
                        .clicked()
                        {
                            import_decision = Some(false);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui_kit::button(
                                ui,
                                "确认导入",
                                None,
                                ButtonVariant::Primary,
                                ButtonSize::Sm,
                            )
                            .clicked()
                            {
                                import_decision = Some(true);
                            }
                        });
                    });
                });
            if import_modal.backdrop_response.clicked() {
                import_decision = Some(false);
            }
        }
        if let Some(confirm) = import_decision {
            if confirm {
                if let Some(pending) = self.import_confirm.as_ref() {
                    match write_pending_import(&data_dir, &pending.staging_dir) {
                        Ok(()) => {
                            self.import_confirm = None;
                            self.error.clear();
                            outcome.notice = Some((
                                "备份已校验并暂存；请退出并重新打开 TaskMind 完成导入".into(),
                                false,
                            ));
                        }
                        Err(error) => {
                            self.cancel_pending_import();
                            let message = format!("导入备份失败：{}", error.0);
                            self.error = message.clone();
                            outcome.notice = Some((message, true));
                        }
                    }
                }
            } else {
                self.cancel_pending_import();
                self.error.clear();
            }
        }
        if close {
            self.cancel_pending_import();
            self.open = false;
        }
        if save_ai_key {
            if self.api_key_input.trim().is_empty() {
                self.error = "请输入 API Key".to_string();
            } else {
                let (ok, message) = core.settings.set_api_key(self.api_key_input.trim());
                if ok {
                    self.api_key_input.clear();
                    self.error.clear();
                    outcome.notice = Some((message, false));
                } else {
                    self.error = message;
                }
            }
        }
        if clear_ai_key {
            let (ok, message) = core.settings.set_api_key("");
            if ok {
                self.error.clear();
                outcome.notice = Some((message, false));
            } else {
                self.error = message;
            }
        }
        if save_ai_config {
            let base = self.base_url.trim();
            if !(base.starts_with("http://") || base.starts_with("https://")) {
                self.error = "Base URL 应以 http:// 或 https:// 开头".to_string();
            } else if self.model.trim().is_empty() {
                self.error = "模型名称不能为空".to_string();
            } else {
                let patch = SettingsPatch {
                    ai: Some(AiConfigPatch {
                        provider: Some(self.provider),
                        base_url: Some(base.to_string()),
                        model: Some(self.model.trim().to_string()),
                    }),
                    ..Default::default()
                };
                match core.settings.apply_patch(&patch) {
                    Ok(_) => {
                        self.error.clear();
                        outcome.notice = Some(("模型配置已保存".into(), false));
                    }
                    Err(error) => self.error = error.0,
                }
            }
        }
        if start_ai_test {
            self.spawn_ai_test(ctx, data_dir.clone());
        }
        if test_notify {
            outcome.test_notification = true;
        }
        if save_notifications {
            if !is_valid_time_string(Some(self.morning_time.trim())) {
                self.error = "早间汇总时间格式应为 HH:MM".to_string();
            } else {
                let patch = SettingsPatch {
                    notifications: Some(NotificationPatch {
                        enabled: Some(self.notifications_enabled),
                        morning_time: Some(self.morning_time.trim().to_string()),
                        daily_summary: Some(self.daily_summary),
                        due_time_reminders: Some(self.due_reminders),
                    }),
                    ..Default::default()
                };
                match core.settings.apply_patch(&patch) {
                    Ok(_) => {
                        self.error.clear();
                        outcome.notice = Some(("提醒设置已保存".into(), false));
                    }
                    Err(error) => self.error = error.0,
                }
            }
        }
        if save_appearance {
            // 每次保存都同步一次注册表，修复从旧版迁移/更新路径后 Run 项缺失或指向旧 exe 的情况。
            let mut registry_error = None;
            if let Err(error) = crate::autostart::set_enabled(self.autostart) {
                registry_error = Some(error);
            }
            if let Some(error) = registry_error {
                self.error = error;
            } else {
                let patch = SettingsPatch {
                    theme: Some(self.theme_mode),
                    autostart: Some(self.autostart),
                    ball: Some(BallPatch {
                        visible: Some(self.ball_visible),
                        size: Some(self.ball_size),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                match core.settings.apply_patch(&patch) {
                    Ok(settings) => {
                        self.autostart_initial = self.autostart;
                        self.error.clear();
                        outcome.ball = Some(settings.ball);
                        outcome.notice = Some(("外观与启动设置已保存".into(), false));
                    }
                    Err(error) => self.error = error.0,
                }
            }
        }
        if save_backup {
            let patch = SettingsPatch {
                backup: Some(BackupPatch {
                    auto_enabled: Some(self.backup_auto),
                    keep_count: Some(self.backup_keep),
                }),
                ..Default::default()
            };
            match core.settings.apply_patch(&patch) {
                Ok(_) => {
                    self.error.clear();
                    outcome.notice = Some(("备份设置已保存".into(), false));
                }
                Err(error) => self.error = error.0,
            }
        }
        if manual_backup {
            let result = core.run_auto_backup("manual");
            if result.ok {
                self.error.clear();
                outcome.notice = Some((result.message, false));
            } else {
                self.error = result.message;
            }
        }
        if open_backup_dir {
            let dir = data_dir.join("backups");
            let _ = std::fs::create_dir_all(&dir);
            open_in_explorer(&dir);
        }
        if open_data_dir {
            open_in_explorer(&data_dir);
        }
        if export_backup {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("备份文件", &["zip"])
                .set_file_name(format!("TaskMind-backup-{}.zip", timestamp_for_file()))
                .save_file()
            {
                let result = core.export_backup_to(&path);
                if result.ok {
                    self.error.clear();
                    outcome.notice = Some((result.message, false));
                } else {
                    self.error = result.message;
                }
            }
        }
        if import_backup {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("备份文件", &["zip"])
                .pick_file()
            {
                self.begin_import(&data_dir, &path);
                ctx.request_repaint();
            }
        }
        if check_update {
            self.spawn_update_check(ctx);
        }
        if download_update {
            let result = self.update_result.clone();
            let installed = updater::running_from_install_dir();
            match result.map(|result| updater::resolve_download_plan(&result, installed)) {
                Some(Ok(plan)) => {
                    let version = self
                        .update_result
                        .as_ref()
                        .and_then(|result| result.latest_version.clone())
                        .unwrap_or_default();
                    self.update_download = None;
                    self.update_download_message = None;
                    self.update_progress = (0, None);
                    self.update_downloading = true;
                    self.update_download_rx = Some(updater::start_download(
                        ctx.clone(),
                        plan,
                        version,
                    ));
                }
                Some(Err(error)) => {
                    self.update_download = None;
                    self.update_download_message = Some((error, true));
                }
                None => {
                    self.update_download_message =
                        Some(("请先检查更新后再下载".into(), true));
                }
            }
        }
        if install_update {
            if let Some(downloaded) = self.update_download.clone() {
                outcome.install_update = Some(downloaded);
            } else {
                self.update_download_message =
                    Some(("请先下载更新包再安装".into(), true));
            }
        }
        if open_release {
            let url = self
                .update_result
                .as_ref()
                .and_then(|result| result.release_url.clone())
                .unwrap_or_else(|| update_service::default_release_url().to_string());
            open_url(&url);
        }
        outcome
    }
}

fn open_in_explorer(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = url;
    }
}

// ---------------- 首次引导 ----------------

pub struct OnboardingUi {
    api_key_input: String,
    show_key: bool,
    autostart: bool,
    error: String,
}

impl Default for OnboardingUi {
    fn default() -> Self {
        Self {
            api_key_input: String::new(),
            show_key: false,
            autostart: false,
            error: String::new(),
        }
    }
}

pub enum OnboardingOutcome {
    None,
    Completed,
}

impl OnboardingUi {
    pub fn show(&mut self, ctx: &Context, core: &mut Core) -> OnboardingOutcome {
        let public = core.settings.public();
        if public.onboarding_completed {
            return OnboardingOutcome::None;
        }
        let mut finish_without_key = false;
        let mut finish_with_key = false;

        egui::Modal::new(Id::unique("tm_onboarding"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(22.0)
                    .shadow(ui_kit::shadow_strong())
                    .inner_margin(Margin::same(26))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(580.0);
                ui.label(
                    RichText::new("欢迎使用 TaskMind")
                        .font(ui_kit::display(26.0))
                        .color(theme::fg()),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("把微信里的客户任务接住，按紧急程度排好，还能在桌面浮球上随手看。")
                        .size(13.0)
                        .color(theme::muted()),
                );
                ui.add_space(12.0);
                ui.columns(3, |cols| {
                    for (col, (title, desc, icon)) in cols.iter_mut().zip([
                        ("Ctrl+V 识图", "粘贴微信截图，AI 自动提取", Icon::Sparkles),
                        ("桌面浮球", "最紧急的 3 件随时可见", Icon::Bell),
                        ("本地保存", "任务和截图存在本机", Icon::Archive),
                    ]) {
                        Frame::new()
                            .fill(theme::surface_soft())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(14.0)
                            .inner_margin(Margin::same(12))
                            .show(col, |ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                ui_kit::paint_icon(ui.painter(), icon, rect, theme::primary(), 1.4);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(title)
                                        .size(12.5)
                                        .family(ui_kit::medium_family())
                                        .color(theme::fg()),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(desc).size(11.5).color(theme::muted()),
                                );
                            });
                    }
                });
                ui.add_space(12.0);
                Frame::new()
                    .fill(theme::surface_soft())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(14.0)
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("AI Key")
                                    .size(12.5)
                                    .family(ui_kit::medium_family())
                                    .color(theme::fg()),
                            );
                            ui.label(
                                RichText::new(if public.has_api_key {
                                    "已配置"
                                } else {
                                    "可稍后填写"
                                })
                                .size(11.5)
                                .color(theme::muted()),
                            );
                        });
                        if !public.has_api_key {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.api_key_input)
                                        .id(Id::unique("tm_onboarding_api_key"))
                                        .password(!self.show_key)
                                        .hint_text(
                                            RichText::new(
                                                "粘贴 OpenCode Go 或兼容接口的 API Key",
                                            )
                                            .color(theme::faint()),
                                        )
                                        .desired_width(390.0)
                                        .margin(Margin::symmetric(11, 9)),
                                );
                                ui.checkbox(&mut self.show_key, "显示");
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Key 会使用 Windows DPAPI 加密保存在本机；不填也能手动添加任务。",
                                )
                                .size(11.5)
                                .color(theme::muted()),
                            );
                        } else {
                            ui.label(
                                RichText::new("本机已经检测到 API Key，可以直接开始；之后可在设置里修改。")
                                    .size(12.0)
                                    .color(theme::muted()),
                            );
                        }
                    });
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.autostart,
                    "开机自动启动（登录后只显示托盘与浮球，不弹主窗口）",
                );
                if !self.error.is_empty() {
                    ui.add_space(4.0);
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.add_space(12.0);
                ui_kit::hairline(ui, theme::border());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui_kit::button(
                        ui,
                        "稍后配置",
                        None,
                        ButtonVariant::Secondary,
                        ButtonSize::Md,
                    )
                    .clicked()
                    {
                        finish_without_key = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::button(
                            ui,
                            "保存并开始",
                            None,
                            ButtonVariant::Primary,
                            ButtonSize::Md,
                        )
                        .clicked()
                        {
                            finish_with_key = true;
                        }
                    });
                });
            });

        if finish_without_key || finish_with_key {
            if finish_with_key && !self.api_key_input.trim().is_empty() {
                let (ok, message) = core.settings.set_api_key(self.api_key_input.trim());
                if !ok {
                    self.error = message;
                    return OnboardingOutcome::None;
                }
            }
            if self.autostart {
                if let Err(error) = crate::autostart::set_enabled(true) {
                    self.error = error;
                    return OnboardingOutcome::None;
                }
            }
            let patch = SettingsPatch {
                onboarding_completed: Some(true),
                autostart: Some(self.autostart),
                ..Default::default()
            };
            match core.settings.apply_patch(&patch) {
                Ok(_) => {
                    self.error.clear();
                    self.api_key_input.clear();
                    OnboardingOutcome::Completed
                }
                Err(error) => {
                    self.error = error.0;
                    OnboardingOutcome::None
                }
            }
        } else {
            OnboardingOutcome::None
        }
    }
}
