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
    error: String,
}

pub struct SettingsOutcome {
    pub ball: Option<BallSettings>,
    pub reset_ball: bool,
    pub test_notification: bool,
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
        if self.ai_testing || self.update_checking {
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
        let mut open_release = false;

        egui::Modal::new(Id::unique("tm_settings_dialog"))
            .frame(
                Frame::new()
                    .fill(theme::surface())
                    .corner_radius(16.0)
                    .shadow(crate::ui_kit::shadow_strong())
                    .inner_margin(Margin::same(18))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(820.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("设置")
                            .size(17.0)
                            .strong().family(crate::ui_kit::bold_family())
                            .color(theme::fg()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("关闭").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (tab, label) in [
                        (SettingsTab::Ai, "AI 识别"),
                        (SettingsTab::Notifications, "提醒"),
                        (SettingsTab::Appearance, "外观与启动"),
                        (SettingsTab::Backup, "数据与备份"),
                        (SettingsTab::Update, "更新"),
                        (SettingsTab::About, "关于"),
                    ] {
                        if ui.selectable_label(self.tab == tab, label).clicked() {
                            self.tab = tab;
                        }
                    }
                });
                ui.separator();
                if !self.error.is_empty() {
                    ui.colored_label(theme::danger(), &self.error);
                    ui.add_space(4.0);
                }

                ScrollArea::vertical()
                    .max_height(480.0)
                    .auto_shrink([false; 2])
                    .show(ui, |ui| match self.tab {
                        SettingsTab::Ai => {
                            ui.label(section_title("AI 识别"));
                            ui.label(
                                RichText::new(format!(
                                    "API Key 状态：{}",
                                    if public.has_api_key {
                                        "已配置（本机加密保存）"
                                    } else {
                                        "未配置，可手动添加任务"
                                    }
                                ))
                                .size(12.0)
                                .color(theme::muted()),
                            );
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.api_key_input)
                                        .password(!self.show_key)
                                        .hint_text("粘贴 OpenCode Go 或兼容接口的 API Key")
                                        .desired_width(420.0),
                                );
                                ui.checkbox(&mut self.show_key, "显示");
                            });
                            ui.horizontal(|ui| {
                                if ui
                                    .add(egui::Button::new("保存 Key").fill(theme::primary()))
                                    .clicked()
                                {
                                    save_ai_key = true;
                                }
                                if ui.button("清除 Key").clicked() {
                                    clear_ai_key = true;
                                }
                                if ui
                                    .add_enabled(!self.ai_testing, egui::Button::new("测试连接"))
                                    .clicked()
                                {
                                    start_ai_test = true;
                                }
                            });
                            if !self.ai_test_message.is_empty() {
                                ui.label(
                                    RichText::new(&self.ai_test_message)
                                        .size(12.0)
                                        .color(theme::muted()),
                                );
                            }
                            ui.add_space(8.0);
                            ui.label(section_title("模型配置"));
                            ui.horizontal(|ui| {
                                ui.label("服务");
                                let provider_text = match self.provider {
                                    AiProvider::OpenCodeGo => "OpenCode Go",
                                    AiProvider::Custom => "自定义兼容接口",
                                };
                                egui::ComboBox::from_id_salt("tm_settings_provider")
                                    .selected_text(provider_text)
                                    .width(190.0)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.provider,
                                            AiProvider::OpenCodeGo,
                                            "OpenCode Go",
                                        );
                                        ui.selectable_value(
                                            &mut self.provider,
                                            AiProvider::Custom,
                                            "自定义兼容接口",
                                        );
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.label("Base URL");
                                ui.add(
                                    TextEdit::singleline(&mut self.base_url)
                                        .desired_width(420.0),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("模型");
                                ui.add(
                                    TextEdit::singleline(&mut self.model).desired_width(280.0),
                                );
                            });
                            if ui
                                .add(
                                    egui::Button::new("保存模型配置")
                                        .fill(theme::primary_soft()),
                                )
                                .clicked()
                            {
                                save_ai_config = true;
                            }
                        }
                        SettingsTab::Notifications => {
                            ui.label(section_title("提醒"));
                            ui.label(
                                RichText::new("挂起和已完成的任务不会触发提醒。")
                                    .size(11.5)
                                    .color(theme::muted()),
                            );
                            ui.checkbox(&mut self.notifications_enabled, "开启提醒");
                            ui.checkbox(&mut self.daily_summary, "每日早间汇总");
                            ui.horizontal(|ui| {
                                ui.label("早间汇总时间");
                                ui.add(
                                    TextEdit::singleline(&mut self.morning_time)
                                        .desired_width(70.0)
                                        .hint_text("HH:MM"),
                                );
                            });
                            ui.checkbox(
                                &mut self.due_reminders,
                                "到点提醒（设置了具体时间的任务在截止时间提醒）",
                            );
                            if !self.notifications_enabled {
                                ui.label(
                                    RichText::new("提醒已关闭，打开后到点提醒与稍后提醒才会生效")
                                        .size(11.0)
                                        .color(theme::muted()),
                                );
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(egui::Button::new("保存提醒设置").fill(theme::primary()))
                                    .clicked()
                                {
                                    save_notifications = true;
                                }
                                if ui.button("发送测试通知").clicked() {
                                    test_notify = true;
                                }
                            });
                        }
                        SettingsTab::Appearance => {
                            ui.label(section_title("外观"));
                            ui.horizontal(|ui| {
                                ui.label("主题");
                                egui::ComboBox::from_id_salt("tm_settings_theme")
                                    .selected_text(match self.theme_mode {
                                        ThemeMode::System => "跟随系统",
                                        ThemeMode::Light => "浅色",
                                        ThemeMode::Dark => "深色",
                                    })
                                    .width(150.0)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.theme_mode,
                                            ThemeMode::System,
                                            "跟随系统",
                                        );
                                        ui.selectable_value(
                                            &mut self.theme_mode,
                                            ThemeMode::Light,
                                            "浅色",
                                        );
                                        ui.selectable_value(
                                            &mut self.theme_mode,
                                            ThemeMode::Dark,
                                            "深色",
                                        );
                                    });
                            });
                            ui.add_space(8.0);
                            ui.label(section_title("浮球与启动"));
                            ui.checkbox(&mut self.ball_visible, "显示桌面浮球");
                            ui.horizontal(|ui| {
                                if ui.small_button("重置浮球位置").clicked() {
                                    outcome.reset_ball = true;
                                }
                            });
                            Frame::new()
                                .fill(theme::surface_soft())
                                .stroke(Stroke::new(1.0, theme::border()))
                                .corner_radius(10.0)
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new("浮球大小")
                                                    .size(12.5)
                                                    .strong().family(crate::ui_kit::bold_family())
                                                    .color(theme::fg()),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "当前 {}px。拖到屏幕边缘会自动缩小贴边，拖离后恢复大小。",
                                                    self.ball_size
                                                ))
                                                .size(11.0)
                                                .color(theme::muted()),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().slider_width = 128.0;
                                                ui.add(
                                                    egui::Slider::new(
                                                        &mut self.ball_size,
                                                        taskmind_core::constants::MIN_BALL_SIZE as i64
                                                            ..=taskmind_core::constants::MAX_BALL_SIZE
                                                                as i64,
                                                    )
                                                    .step_by(8.0)
                                                    .show_value(false),
                                                );
                                                let (rect, _) = ui.allocate_exact_size(
                                                    Vec2::splat(44.0),
                                                    Sense::hover(),
                                                );
                                                let diameter =
                                                    16.0 + (self.ball_size - 56) as f32 * 0.4;
                                                crate::ball::paint_ball_preview(
                                                    ui.painter(),
                                                    rect.center(),
                                                    diameter,
                                                );
                                            },
                                        );
                                    });
                                });
                            ui.checkbox(
                                &mut self.autostart,
                                "开机自动启动（--hidden 到托盘与浮球）",
                            );
                            ui.add_space(6.0);
                            if ui
                                .add(
                                    egui::Button::new("保存外观与启动设置")
                                        .fill(theme::primary()),
                                )
                                .clicked()
                            {
                                save_appearance = true;
                            }
                        }
                        SettingsTab::Backup => {
                            ui.label(section_title("数据与备份"));
                            ui.label(
                                RichText::new(format!("数据目录：{}", data_dir.display()))
                                    .size(11.5)
                                    .color(theme::muted()),
                            );
                            ui.checkbox(&mut self.backup_auto, "自动备份");
                            ui.horizontal(|ui| {
                                ui.label("保留最近份数");
                                ui.add(
                                    egui::DragValue::new(&mut self.backup_keep)
                                        .range(1..=30),
                                );
                            });
                            if ui.button("保存备份设置").clicked() {
                                save_backup = true;
                            }
                            ui.add_space(4.0);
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
                                    ui.colored_label(theme::danger(), format!("最近错误：{error}"));
                                }
                            }
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("立即备份").clicked() {
                                    manual_backup = true;
                                }
                                if ui.button("打开备份目录").clicked() {
                                    open_backup_dir = true;
                                }
                                if ui.button("导出备份").clicked() {
                                    export_backup = true;
                                }
                                if ui.button("导入备份").clicked() {
                                    import_backup = true;
                                }
                                if ui.button("打开数据目录").clicked() {
                                    open_data_dir = true;
                                }
                            });
                            ui.label(
                                RichText::new("备份包包含数据库、截图与设置，不包含 API Key；导入备份后需重启生效。")
                                    .size(11.0)
                                    .color(theme::muted()),
                            );
                        }
                        SettingsTab::Update => {
                            ui.label(section_title("更新"));
                            ui.label(
                                RichText::new(format!(
                                    "当前版本：v{APP_VERSION}（只检查 GitHub Release 并打开发布页，不静默安装）"
                                ))
                                .size(12.0)
                                .color(theme::muted()),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.update_checking,
                                        egui::Button::new("检查更新").fill(theme::primary()),
                                    )
                                    .clicked()
                                {
                                    check_update = true;
                                }
                                if self.update_checking {
                                    ui.label("正在检查更新…");
                                }
                            });
                            if let Some(result) = &self.update_result {
                                ui.add_space(4.0);
                                ui.label(RichText::new(&result.message).strong().family(crate::ui_kit::bold_family()));
                                if result.update_available == Some(true) {
                                    if let Some(version) = &result.latest_version {
                                        ui.label(format!("最新版本：v{version}"));
                                    }
                                    if let Some(notes) = result.notes.as_deref().filter(|n| !n.trim().is_empty()) {
                                        Frame::new()
                                            .fill(theme::surface_soft())
                                            .stroke(Stroke::new(1.0, theme::border()))
                                            .corner_radius(8.0)
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(notes).size(12.0));
                                            });
                                    }
                                    if ui.button("打开发布页").clicked() {
                                        open_release = true;
                                    }
                                } else if !result.ok {
                                    // message already shown
                                } else {
                                    ui.label(
                                        RichText::new("当前已是最新版本")
                                            .size(11.5)
                                            .color(theme::muted()),
                                    );
                                }
                            }
                        }
                        SettingsTab::About => {
                            ui.label(section_title("关于"));
                            ui.label(format!("TaskMind v{APP_VERSION}"));
                            ui.label(
                                RichText::new("把客户的活接住：微信截图 → AI 提取任务 → 确认 → 视图管理与桌面浮球。")
                                    .size(12.0)
                                    .color(theme::muted()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("数据目录：{}", data_dir.display()))
                                    .size(11.5)
                                    .color(theme::muted()),
                            );
                            ui.label(
                                RichText::new("数据全部保存在本机，不上传云端；API Key 使用 Windows DPAPI 加密。")
                                    .size(11.5)
                                    .color(theme::muted()),
                            );
                        }
                    });
                ui.separator();
                if !self.error.is_empty() {
                    ui.colored_label(theme::danger(), &self.error);
                }
            });

        let mut import_decision: Option<bool> = None;
        if self.import_confirm.is_some() {
            egui::Modal::new(Id::unique("tm_import_confirm"))
                .frame(
                    Frame::new()
                        .fill(theme::surface())
                        .corner_radius(16.0)
                    .shadow(crate::ui_kit::shadow_strong())
                        .inner_margin(Margin::same(18))
                        .stroke(Stroke::new(1.0, theme::border())),
                )
                .show(ctx, |ui| {
                    ui.set_width(480.0);
                    ui.label(
                        RichText::new("导入备份")
                            .size(17.0)
                            .strong().family(crate::ui_kit::bold_family())
                            .color(theme::fg()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("导入会替换当前任务、项目和截图数据。")
                            .size(12.5)
                            .color(theme::fg()),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "当前数据会先自动备份到数据目录下的 pre-import-* 文件夹。API Key 不会从备份恢复，本机已保存的 Key 会保留。",
                        )
                        .size(11.5)
                        .color(theme::muted()),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "确认后将写入待导入标记，请退出并重新打开 TaskMind 完成导入。",
                        )
                        .size(11.5)
                        .color(theme::muted()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            import_decision = Some(false);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("确认导入").fill(theme::primary()))
                                .clicked()
                            {
                                import_decision = Some(true);
                            }
                        });
                    });
                });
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
            let autostart_changed = self.autostart != self.autostart_initial;
            let mut registry_error = None;
            if autostart_changed {
                if let Err(error) = crate::autostart::set_enabled(self.autostart) {
                    registry_error = Some(error);
                }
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

fn section_title(text: &str) -> RichText {
    RichText::new(text).size(13.0).strong().family(crate::ui_kit::bold_family()).color(theme::fg())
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
                    .corner_radius(16.0)
                    .shadow(crate::ui_kit::shadow_strong())
                    .inner_margin(Margin::same(22))
                    .stroke(Stroke::new(1.0, theme::border())),
            )
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.label(
                    RichText::new("欢迎使用 TaskMind")
                        .size(21.0)
                        .strong().family(crate::ui_kit::bold_family())
                        .color(theme::fg()),
                );
                ui.label(
                    RichText::new("把微信里的客户任务接住，按紧急程度排好，还能在桌面浮球上随手看。")
                        .size(12.0)
                        .color(theme::muted()),
                );
                ui.add_space(8.0);
                ui.columns(3, |cols| {
                    for (col, (title, desc)) in cols.iter_mut().zip([
                        ("Ctrl+V 识图", "粘贴微信截图，AI 自动提取"),
                        ("桌面浮球", "最紧急的 3 件随时可见"),
                        ("本地保存", "任务和截图存在本机"),
                    ]) {
                        Frame::new()
                            .fill(theme::surface_soft())
                            .stroke(Stroke::new(1.0, theme::border()))
                            .corner_radius(8.0)
                            .inner_margin(Margin::same(8))
                            .show(col, |ui| {
                                ui.label(RichText::new(title).size(11.5).strong().family(crate::ui_kit::bold_family()));
                                ui.label(
                                    RichText::new(desc)
                                        .size(10.5)
                                        .color(theme::muted()),
                                );
                            });
                    }
                });
                ui.add_space(10.0);
                Frame::new()
                    .fill(theme::surface_soft())
                    .stroke(Stroke::new(1.0, theme::border()))
                    .corner_radius(10.0)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("AI Key").size(12.0).strong().family(crate::ui_kit::bold_family()));
                            ui.label(
                                RichText::new(if public.has_api_key {
                                    "已配置"
                                } else {
                                    "可稍后填写"
                                })
                                .size(11.0)
                                .color(theme::muted()),
                            );
                        });
                        if !public.has_api_key {
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.api_key_input)
                                        .password(!self.show_key)
                                        .hint_text("粘贴 OpenCode Go 或兼容接口的 API Key")
                                        .desired_width(380.0),
                                );
                                ui.checkbox(&mut self.show_key, "显示");
                            });
                            ui.label(
                                RichText::new("Key 会使用 Windows DPAPI 加密保存在本机；不填也能手动添加任务。")
                                    .size(10.5)
                                    .color(theme::muted()),
                            );
                        } else {
                            ui.label(
                                RichText::new("本机已经检测到 API Key，可以直接开始；之后可在设置里修改。")
                                    .size(11.0)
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
                    ui.colored_label(theme::danger(), &self.error);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("稍后配置").clicked() {
                        finish_without_key = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("保存并开始").fill(theme::primary()))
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
