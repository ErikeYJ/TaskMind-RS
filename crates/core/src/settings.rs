use crate::constants::{
    OPENCODE_GO_BASE_URL, OPENCODE_GO_MODEL, DEFAULT_BALL_SIZE, MAX_BALL_SIZE, MIN_BALL_SIZE,
};
use crate::error::{AppError, AppResult};
use crate::secret::{decrypt_secret, encrypt_secret, secret_storage_available};
use base64::Engine;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProvider {
    #[serde(rename = "opencode-go")]
    OpenCodeGo,
    #[serde(rename = "custom")]
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BallDockEdge {
    None,
    Left,
    Right,
    Top,
    Bottom,
}

impl BallDockEdge {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettings {
    pub enabled: bool,
    pub morning_time: String,
    pub daily_summary: bool,
    pub due_time_reminders: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BallSettings {
    pub visible: bool,
    pub x: Option<i64>,
    pub y: Option<i64>,
    pub size: i64,
    pub dock: BallDockEdge,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowSettings {
    pub width: i64,
    pub height: i64,
    pub x: Option<i64>,
    pub y: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub auto_enabled: bool,
    pub keep_count: i64,
    pub last_backup_at: Option<String>,
    pub last_backup_path: Option<String>,
    pub last_backup_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiPublicConfig {
    pub provider: AiProvider,
    pub base_url: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSettings {
    pub theme: ThemeMode,
    pub autostart: bool,
    pub notifications: NotificationSettings,
    pub ball: BallSettings,
    pub window: WindowSettings,
    pub backup: BackupSettings,
    pub ai: StoredAiConfig,
    pub onboarding_completed: bool,
    pub encrypted_api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAiConfig {
    pub provider: AiProvider,
    pub base_url: String,
    pub model: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub autostart: bool,
    pub notifications: NotificationSettings,
    pub ball: BallSettings,
    pub window: WindowSettings,
    pub backup: BackupSettings,
    pub ai: AiPublicConfig,
    pub onboarding_completed: bool,
    pub has_api_key: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NotificationPatch {
    pub enabled: Option<bool>,
    pub morning_time: Option<String>,
    pub daily_summary: Option<bool>,
    pub due_time_reminders: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct BallPatch {
    pub visible: Option<bool>,
    pub x: Option<Option<i64>>,
    pub y: Option<Option<i64>>,
    pub size: Option<i64>,
    pub dock: Option<BallDockEdge>,
}

#[derive(Debug, Clone, Default)]
pub struct WindowPatch {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub x: Option<Option<i64>>,
    pub y: Option<Option<i64>>,
}

#[derive(Debug, Clone, Default)]
pub struct BackupPatch {
    pub auto_enabled: Option<bool>,
    pub keep_count: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct AiConfigPatch {
    pub provider: Option<AiProvider>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsPatch {
    pub theme: Option<ThemeMode>,
    pub autostart: Option<bool>,
    pub notifications: Option<NotificationPatch>,
    pub ball: Option<BallPatch>,
    pub window: Option<WindowPatch>,
    pub backup: Option<BackupPatch>,
    pub ai: Option<AiConfigPatch>,
    pub onboarding_completed: Option<bool>,
}

fn default_stored_settings() -> StoredSettings {
    StoredSettings {
        theme: ThemeMode::System,
        autostart: false,
        notifications: NotificationSettings {
            enabled: true,
            morning_time: "09:00".into(),
            daily_summary: true,
            due_time_reminders: true,
        },
        ball: BallSettings {
            visible: true,
            x: None,
            y: None,
            size: DEFAULT_BALL_SIZE as i64,
            dock: BallDockEdge::None,
        },
        window: WindowSettings {
            width: 1200,
            height: 800,
            x: None,
            y: None,
        },
        backup: BackupSettings {
            auto_enabled: true,
            keep_count: 7,
            last_backup_at: None,
            last_backup_path: None,
            last_backup_error: None,
        },
        ai: StoredAiConfig {
            provider: AiProvider::OpenCodeGo,
            base_url: OPENCODE_GO_BASE_URL.into(),
            model: OPENCODE_GO_MODEL.into(),
            session_id: Uuid::new_v4().to_string(),
        },
        onboarding_completed: false,
        encrypted_api_key: None,
    }
}

fn time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([01]\d|2[0-3]):[0-5]\d$").unwrap())
}

fn merge_settings(base: StoredSettings, raw: &Value) -> StoredSettings {
    let Some(data) = raw.as_object() else {
        return base;
    };
    let get_obj = |key: &str| data.get(key).and_then(|v| v.as_object());
    let notifications = get_obj("notifications");
    let ball = get_obj("ball");
    let window = get_obj("window");
    let backup = get_obj("backup");
    let ai = get_obj("ai");

    let bool_at = |obj: Option<&serde_json::Map<String, Value>>, key: &str, fallback: bool| {
        obj.and_then(|o| o.get(key))
            .and_then(|v| v.as_bool())
            .unwrap_or(fallback)
    };
    let int_at = |obj: Option<&serde_json::Map<String, Value>>, key: &str| -> Option<i64> {
        obj.and_then(|o| o.get(key))
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
            .map(|v| v.round() as i64)
    };
    let nullable_int_at = |obj: Option<&serde_json::Map<String, Value>>, key: &str| -> Option<i64> {
        obj.and_then(|o| o.get(key)).and_then(|v| v.as_f64()).filter(|v| v.is_finite()).map(|v| v.round() as i64)
    };

    let theme = match data.get("theme").and_then(|v| v.as_str()) {
        Some("system") => ThemeMode::System,
        Some("light") => ThemeMode::Light,
        Some("dark") => ThemeMode::Dark,
        _ => base.theme,
    };
    let morning_time = notifications
        .and_then(|o| o.get("morningTime"))
        .and_then(|v| v.as_str())
        .filter(|v| time_regex().is_match(v))
        .map(str::to_string)
        .unwrap_or_else(|| base.notifications.morning_time.clone());
    let dock = match ball.and_then(|o| o.get("dock")).and_then(|v| v.as_str()) {
        Some("left") => BallDockEdge::Left,
        Some("right") => BallDockEdge::Right,
        Some("top") => BallDockEdge::Top,
        Some("bottom") => BallDockEdge::Bottom,
        Some("none") => BallDockEdge::None,
        _ => base.ball.dock,
    };
    let provider = match ai.and_then(|o| o.get("provider")).and_then(|v| v.as_str()) {
        Some("opencode-go") => AiProvider::OpenCodeGo,
        Some("custom") => AiProvider::Custom,
        _ => base.ai.provider,
    };
    let session_id = ai
        .and_then(|o| o.get("sessionId"))
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let encrypted_api_key = data
        .get("encryptedApiKey")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    StoredSettings {
        theme,
        autostart: bool_at(data_obj(data), "autostart", base.autostart),
        notifications: NotificationSettings {
            enabled: bool_at(notifications, "enabled", base.notifications.enabled),
            morning_time,
            daily_summary: bool_at(notifications, "dailySummary", base.notifications.daily_summary),
            due_time_reminders: bool_at(
                notifications,
                "dueTimeReminders",
                base.notifications.due_time_reminders,
            ),
        },
        ball: BallSettings {
            visible: bool_at(ball, "visible", base.ball.visible),
            x: nullable_int_at(ball, "x").or(base.ball.x),
            y: nullable_int_at(ball, "y").or(base.ball.y),
            size: int_at(ball, "size")
                .map(|v| v.clamp(MIN_BALL_SIZE as i64, MAX_BALL_SIZE as i64))
                .unwrap_or(base.ball.size),
            dock,
        },
        window: WindowSettings {
            width: int_at(window, "width")
                .filter(|v| *v >= 800)
                .unwrap_or(base.window.width),
            height: int_at(window, "height")
                .filter(|v| *v >= 600)
                .unwrap_or(base.window.height),
            x: nullable_int_at(window, "x").or(base.window.x),
            y: nullable_int_at(window, "y").or(base.window.y),
        },
        backup: BackupSettings {
            auto_enabled: bool_at(backup, "autoEnabled", base.backup.auto_enabled),
            keep_count: int_at(backup, "keepCount")
                .map(|v| v.clamp(1, 30))
                .unwrap_or(base.backup.keep_count),
            last_backup_at: backup
                .and_then(|o| o.get("lastBackupAt"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            last_backup_path: backup
                .and_then(|o| o.get("lastBackupPath"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            last_backup_error: backup
                .and_then(|o| o.get("lastBackupError"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
        },
        ai: StoredAiConfig {
            provider,
            base_url: ai
                .and_then(|o| o.get("baseUrl"))
                .and_then(|v| v.as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| base.ai.base_url.clone()),
            model: ai
                .and_then(|o| o.get("model"))
                .and_then(|v| v.as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| base.ai.model.clone()),
            session_id,
        },
        onboarding_completed: bool_at(data_obj(data), "onboardingCompleted", base.onboarding_completed),
        encrypted_api_key,
    }
}

fn data_obj(map: &serde_json::Map<String, Value>) -> Option<&serde_json::Map<String, Value>> {
    Some(map)
}

pub struct Settings {
    file_path: PathBuf,
    data_dir: PathBuf,
    data: StoredSettings,
}

impl Settings {
    pub fn load(user_data_dir: &Path) -> AppResult<Self> {
        fs::create_dir_all(user_data_dir)?;
        let file_path = user_data_dir.join("settings.json");
        let mut service = Self {
            file_path,
            data_dir: user_data_dir.to_path_buf(),
            data: default_stored_settings(),
        };
        service.data = service.read_or_default();
        Ok(service)
    }

    fn read_or_default(&self) -> StoredSettings {
        let defaults = default_stored_settings();
        if !self.file_path.exists() {
            let _ = self.write_store(&defaults);
            return defaults;
        }
        let Ok(raw_text) = fs::read_to_string(&self.file_path) else {
            return defaults;
        };
        let parsed: Value = match serde_json::from_str(&raw_text) {
            Ok(value) => value,
            Err(_) => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let corrupt = self.file_path.with_file_name(format!(
                    "settings.json.corrupt-{stamp}.json"
                ));
                let _ = fs::rename(&self.file_path, corrupt);
                let _ = self.write_store(&defaults);
                return defaults;
            }
        };
        let merged = merge_settings(defaults, &parsed);
        let _ = self.write_store(&merged);
        merged
    }

    fn write_store(&self, data: &StoredSettings) -> AppResult<()> {
        let temp_path = self.file_path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(data)?;
        fs::write(&temp_path, serialized)?;
        fs::rename(&temp_path, &self.file_path)?;
        Ok(())
    }

    pub fn save(&self) -> AppResult<()> {
        self.write_store(&self.data)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    pub fn images_dir(&self) -> PathBuf {
        self.data_dir.join("images")
    }

    pub fn session_id(&self) -> &str {
        &self.data.ai.session_id
    }

    pub fn stored(&self) -> &StoredSettings {
        &self.data
    }

    pub fn stored_mut(&mut self) -> &mut StoredSettings {
        &mut self.data
    }

    pub fn public(&self) -> AppSettings {
        AppSettings {
            theme: self.data.theme,
            autostart: self.data.autostart,
            notifications: self.data.notifications.clone(),
            ball: self.data.ball.clone(),
            window: self.data.window.clone(),
            backup: self.data.backup.clone(),
            ai: AiPublicConfig {
                provider: self.data.ai.provider,
                base_url: self.data.ai.base_url.clone(),
                model: self.data.ai.model.clone(),
            },
            onboarding_completed: self.data.onboarding_completed,
            has_api_key: self.has_api_key(),
        }
    }

    pub fn get_api_key(&self) -> Option<String> {
        if let Some(encrypted) = self.data.encrypted_api_key.as_deref() {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encrypted) {
                if let Ok(plain) = decrypt_secret(&bytes) {
                    let trimmed = plain.trim().to_string();
                    if !trimmed.is_empty() {
                        return Some(trimmed);
                    }
                }
            }
        }
        let dev_key = std::env::var("TASKMIND_AI_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        dev_key
    }

    pub fn has_api_key(&self) -> bool {
        self.get_api_key().is_some()
    }

    pub fn set_api_key(&mut self, key: &str) -> (bool, String) {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            self.data.encrypted_api_key = None;
            let _ = self.save();
            return (true, "API Key 已清除".into());
        }
        if !secret_storage_available() {
            return (false, "当前系统安全存储不可用，无法保存 API Key".into());
        }
        match encrypt_secret(trimmed) {
            Ok(bytes) => {
                self.data.encrypted_api_key =
                    Some(base64::engine::general_purpose::STANDARD.encode(bytes));
                let _ = self.save();
                (true, "API Key 已加密保存".into())
            }
            Err(_) => (false, "保存 API Key 失败".into()),
        }
    }

    pub fn apply_patch(&mut self, patch: &SettingsPatch) -> AppResult<AppSettings> {
        if let Some(theme) = patch.theme {
            self.data.theme = theme;
        }
        if let Some(autostart) = patch.autostart {
            self.data.autostart = autostart;
        }
        if let Some(notifications) = &patch.notifications {
            if let Some(v) = notifications.enabled {
                self.data.notifications.enabled = v;
            }
            if let Some(v) = &notifications.morning_time {
                if time_regex().is_match(v) {
                    self.data.notifications.morning_time = v.clone();
                }
            }
            if let Some(v) = notifications.daily_summary {
                self.data.notifications.daily_summary = v;
            }
            if let Some(v) = notifications.due_time_reminders {
                self.data.notifications.due_time_reminders = v;
            }
        }
        if let Some(ball) = &patch.ball {
            if let Some(v) = ball.visible {
                self.data.ball.visible = v;
            }
            if let Some(x) = ball.x {
                self.data.ball.x = x;
            }
            if let Some(y) = ball.y {
                self.data.ball.y = y;
            }
            if let Some(size) = ball.size {
                self.data.ball.size = size.clamp(MIN_BALL_SIZE as i64, MAX_BALL_SIZE as i64);
            }
            if let Some(dock) = ball.dock {
                self.data.ball.dock = dock;
            }
        }
        if let Some(window) = &patch.window {
            if let Some(width) = window.width {
                self.data.window.width = width.clamp(800, 4000);
            }
            if let Some(height) = window.height {
                self.data.window.height = height.clamp(600, 3000);
            }
            if let Some(x) = window.x {
                self.data.window.x = x;
            }
            if let Some(y) = window.y {
                self.data.window.y = y;
            }
        }
        if let Some(backup) = &patch.backup {
            if let Some(v) = backup.auto_enabled {
                self.data.backup.auto_enabled = v;
            }
            if let Some(v) = backup.keep_count {
                self.data.backup.keep_count = v.clamp(1, 30);
            }
        }
        if let Some(ai) = &patch.ai {
            if let Some(provider) = ai.provider {
                self.data.ai.provider = provider;
            }
            if let Some(base_url) = &ai.base_url {
                let trimmed = base_url.trim();
                if !trimmed.is_empty() && url::Url::parse(trimmed).is_ok() {
                    self.data.ai.base_url = trimmed.to_string();
                }
            }
            if let Some(model) = &ai.model {
                let trimmed = model.trim();
                if !trimmed.is_empty() {
                    self.data.ai.model = trimmed.to_string();
                }
            }
        }
        if let Some(v) = patch.onboarding_completed {
            self.data.onboarding_completed = v;
        }
        self.save()?;
        Ok(self.public())
    }

    pub fn update_window_state(&mut self, width: i64, height: i64, x: i64, y: i64) -> AppResult<()> {
        self.data.window.width = width.max(800);
        self.data.window.height = height.max(600);
        self.data.window.x = Some(x);
        self.data.window.y = Some(y);
        self.save()
    }

    pub fn update_ball_state(&mut self, x: i64, y: i64, dock: BallDockEdge) -> AppResult<()> {
        self.data.ball.x = Some(x);
        self.data.ball.y = Some(y);
        self.data.ball.dock = dock;
        self.save()
    }

    pub fn set_ball_visible(&mut self, visible: bool) -> AppResult<AppSettings> {
        self.data.ball.visible = visible;
        self.save()?;
        Ok(self.public())
    }

    pub fn update_backup_status(
        &mut self,
        last_backup_at: Option<Option<String>>,
        last_backup_path: Option<Option<String>>,
        last_backup_error: Option<Option<String>>,
    ) -> AppResult<()> {
        if let Some(v) = last_backup_at {
            self.data.backup.last_backup_at = v;
        }
        if let Some(v) = last_backup_path {
            self.data.backup.last_backup_path = v;
        }
        if let Some(v) = last_backup_error {
            self.data.backup.last_backup_error = v;
        }
        self.save()
    }

    pub fn stored_for_backup(&self) -> Value {
        json!({
            "theme": self.data.theme,
            "autostart": false,
            "notifications": self.data.notifications,
            "ball": { "visible": self.data.ball.visible, "size": self.data.ball.size },
            "window": { "width": self.data.window.width, "height": self.data.window.height },
            "backup": { "autoEnabled": self.data.backup.auto_enabled, "keepCount": self.data.backup.keep_count },
            "ai": { "provider": self.data.ai.provider, "baseUrl": self.data.ai.base_url, "model": self.data.ai.model },
            "onboardingCompleted": self.data.onboarding_completed
        })
    }

    pub fn apply_backup_settings(&mut self, raw: &Value) -> AppResult<AppSettings> {
        let merged = merge_settings(default_stored_settings(), raw);
        let preserved_key = self.data.encrypted_api_key.clone();
        self.data = merged;
        self.data.encrypted_api_key = preserved_key;
        self.data.ai.session_id = Uuid::new_v4().to_string();
        self.save()?;
        Ok(self.public())
    }

    pub fn validate(&self) -> AppResult<()> {
        if self.data.ai.base_url.trim().is_empty() {
            return Err(AppError::new("Base URL 不能为空"));
        }
        Ok(())
    }
}
