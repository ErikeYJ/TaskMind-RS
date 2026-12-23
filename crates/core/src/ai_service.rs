use crate::ai_extraction::{parse_ai_task_response, AiTaskParseResult};
use crate::constants::{AI_TIMEOUT_SECS, APP_VERSION, MAX_SCREENSHOTS_PER_TASK};
use crate::date::{get_local_time_zone, get_today_string, now_local, to_time_string};
use crate::media::MediaService;
use crate::models::{
    AiConnectionResult, AiErrorCode, AiExtractionError, AiExtractionResult,
};
use crate::settings::{AiProvider, Settings};
use base64::Engine as _;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct AiRequestError {
    code: AiErrorCode,
    message: String,
}

fn build_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

fn headers(settings: &Settings) -> Result<reqwest::header::HeaderMap, AiRequestError> {
    use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
    let key = settings.get_api_key().ok_or_else(|| AiRequestError {
        code: AiErrorCode::NoKey,
        message: "请先在设置中配置 AI Key".into(),
    })?;
    let config = settings.public().ai;
    let mut map = HeaderMap::new();
    map.insert(
        reqwest::header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| AiRequestError {
            code: AiErrorCode::Unknown,
            message: "AI Key 格式不正确".into(),
        })?,
    );
    map.insert(
        reqwest::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    map.insert(
        reqwest::header::USER_AGENT,
        HeaderValue::from_str(&format!("TaskMind/{APP_VERSION}")).unwrap(),
    );
    if config.provider == AiProvider::OpenCodeGo {
        if let Ok(name) = HeaderName::from_bytes(b"x-opencode-session") {
            if let Ok(value) = HeaderValue::from_str(settings.session_id()) {
                map.insert(name, value);
            }
        }
    }
    Ok(map)
}

fn request(
    settings: &Settings,
    body: &Value,
    timeout_secs: u64,
) -> Result<Value, AiRequestError> {
    let start_headers = headers(settings)?;
    let config = settings.public().ai;
    let endpoint = build_endpoint(&config.base_url);
    let client = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| AiRequestError {
            code: AiErrorCode::Network,
            message: format!("AI 请求失败：{e}"),
        })?;
    let response = client
        .post(&endpoint)
        .headers(start_headers)
        .body(serde_json::to_string(body).unwrap_or_default())
        .send();
    let response = match response {
        Ok(resp) => resp,
        Err(error) => {
            if error.is_timeout() {
                return Err(AiRequestError {
                    code: AiErrorCode::Network,
                    message: "AI 请求超时，请检查网络后重试".into(),
                });
            }
            return Err(AiRequestError {
                code: AiErrorCode::Network,
                message: format!("AI 请求失败：{error}"),
            });
        }
    };
    let status = response.status();
    let text = response.text().unwrap_or_default();
    let data: Value = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or_else(|_| Value::Null)
    };
    if !status.is_success() {
        let upstream = data
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .or_else(|| {
                let trimmed: String = text.chars().take(500).collect();
                if trimmed.trim().is_empty() {
                    None
                } else {
                    Some(trimmed)
                }
            });
        let message = match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                "AI Key 无效或没有权限，请在设置中检查".to_string()
            }
            StatusCode::TOO_MANY_REQUESTS => "AI 请求太频繁，请稍后再试".to_string(),
            s if s.is_server_error() => {
                format!("AI 服务暂时不可用（HTTP {}）", s.as_u16())
            }
            s => format!(
                "AI 请求失败（HTTP {}）{}",
                s.as_u16(),
                upstream.map(|u| format!("：{u}")).unwrap_or_default()
            ),
        };
        return Err(AiRequestError {
            code: AiErrorCode::Http,
            message,
        });
    }
    Ok(data)
}

fn message_content(data: &Value) -> String {
    data.get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string()
}

fn system_prompt() -> &'static str {
    "你是 TaskMind 的任务提取助手。用户会给你一张或多张微信聊天截图。\n\
一个聊天窗口里可能同时包含几件互相独立的工作，也可能只是同一件事的多条消息或多张截图。\n\
请把同一件事的多条消息、多张截图合并成一个任务；把真正独立、需要分别跟进的不同工作拆成多个任务。\n\
不要因为同一任务有多条消息或多张截图而生成重复任务，也不要漏掉真正独立的任务。\n\
只输出一个 JSON 对象，不要 Markdown 代码块，不要解释。\n\
输出格式：{\"tasks\":[{\"title\":\"任务标题\",\"content\":\"任务详情\",\"client\":\"客户或来源或 null\",\"dueDate\":\"YYYY-MM-DD或null\",\"dueTime\":\"HH:mm或null\",\"notes\":\"提醒或备注\",\"confidence\":0.9}]}\n\
每个任务字段要求：title 不超过 30 字；content 写清地址、要求和要带的东西；client 无法判断填 null；\n\
dueDate 无法确定填 null，不要编造；dueTime 无法确定填 null；notes 写提醒或备注；confidence 是 0 到 1 之间的小数。\n\
所有截图里的有用细节都要合并进对应任务，不要遗漏，也不要重复。\n\
最多提取 8 个任务；如果截图不是任务或没有明确任务，返回 {\"tasks\":[]}。"
}

pub fn build_extract_body(settings: &Settings, image_payloads: &[crate::media::AiImagePayload], now: chrono::DateTime<chrono::Local>) -> Value {
    let today = get_today_string(now);
    let now_time = to_time_string(now);
    let timezone = get_local_time_zone();
    let user_prompt = format!(
        "当前本地日期：{today}，当前时间：{now_time}，时区：{timezone}。\n共有 {} 张截图，请综合全部截图按上面的要求提取任务，可能是同一任务的多条消息，也可能是多个独立任务。只输出 JSON。",
        image_payloads.len()
    );
    let mut content_parts: Vec<Value> = image_payloads
        .iter()
        .map(|image| {
            json!({
                "type": "image_url",
                "image_url": { "url": format!("data:{};base64,{}", image.mime_type, image.base64) }
            })
        })
        .collect();
    content_parts.push(json!({ "type": "text", "text": user_prompt }));
    json!({
        "model": settings.public().ai.model,
        "temperature": 0,
        "max_tokens": 3000,
        "messages": [
            { "role": "system", "content": system_prompt() },
            { "role": "user", "content": content_parts }
        ]
    })
}

pub fn extract_tasks(
    settings: &Settings,
    media: &MediaService,
    image_data_urls: &[String],
) -> AiExtractionResult {
    let urls: Vec<&String> = image_data_urls
        .iter()
        .filter(|v| !v.trim().is_empty())
        .take(MAX_SCREENSHOTS_PER_TASK)
        .collect();
    if urls.is_empty() {
        return AiExtractionResult::Err {
            error: AiExtractionError {
                code: AiErrorCode::BadResponse,
                message: "请先添加至少一张截图".into(),
            },
        };
    }
    let mut payloads = Vec::new();
    for url in urls {
        match media.prepare_for_ai(url) {
            Ok(payload) => payloads.push(payload),
            Err(error) => {
                return AiExtractionResult::Err {
                    error: AiExtractionError {
                        code: AiErrorCode::BadResponse,
                        message: error.0,
                    },
                }
            }
        }
    }
    let body = build_extract_body(settings, &payloads, now_local());
    let mut last_error = AiExtractionError {
        code: AiErrorCode::Unknown,
        message: "AI 识别失败，请重试或手动填写".into(),
    };

    for _attempt in 0..2 {
        match request(settings, &body, AI_TIMEOUT_SECS) {
            Ok(data) => {
                let content = message_content(&data);
                if content.trim().is_empty() {
                    last_error = AiExtractionError {
                        code: AiErrorCode::BadResponse,
                        message: "AI 没有返回内容，请重试或手动填写".into(),
                    };
                    continue;
                }
                match parse_ai_task_response(&content) {
                    AiTaskParseResult::InvalidJson => {
                        last_error = AiExtractionError {
                            code: AiErrorCode::BadResponse,
                            message: "AI 返回的内容不是有效 JSON，请重试".into(),
                        };
                        continue;
                    }
                    AiTaskParseResult::Ok(tasks) => {
                        if tasks.is_empty() {
                            last_error = AiExtractionError {
                                code: AiErrorCode::NoTask,
                                message: "没有识别到明确的任务，请手动填写或换一张截图".into(),
                            };
                            continue;
                        }
                        return AiExtractionResult::Ok { tasks };
                    }
                }
            }
            Err(error) => {
                let should_break = error.code == AiErrorCode::NoKey
                    || (error.code == AiErrorCode::Http && !error.message.contains('5'));
                last_error = AiExtractionError {
                    code: error.code,
                    message: error.message,
                };
                if should_break {
                    break;
                }
            }
        }
    }

    AiExtractionResult::Err { error: last_error }
}

/// 保存 AI 识别失败的本地诊断包（不含 API Key）：
/// diagnostic.json（错误/模型/配置摘要）+ 当时提交的截图副本。
pub fn write_ai_failure_diagnostic(
    data_dir: &Path,
    error: &AiExtractionError,
    image_urls: &[String],
    image_names: &[Option<String>],
) -> Option<PathBuf> {
    let settings = Settings::load(data_dir).ok();
    let public = settings.as_ref().map(|settings| settings.public());
    let folder = data_dir
        .join("diagnostics")
        .join(format!(
            "ai-error-{}-{}",
            now_local().format("%Y%m%d-%H%M%S"),
            &uuid::Uuid::new_v4().to_string()[..8]
        ));
    fs::create_dir_all(&folder).ok()?;
    let mut saved_images = Vec::new();
    for (index, (url, name)) in image_urls.iter().zip(image_names.iter()).enumerate() {
        let Some((header, payload)) = url.split_once(',') else {
            continue;
        };
        let ext = if header.contains("image/jpeg") {
            "jpg"
        } else if header.contains("image/webp") {
            "webp"
        } else {
            "png"
        };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload) else {
            continue;
        };
        let file_name = format!("screenshot-{}.{}", index + 1, ext);
        if fs::write(folder.join(&file_name), bytes).is_ok() {
            saved_images.push(json!({
                "file": file_name,
                "originalName": name,
            }));
        }
    }
    let ai = public.as_ref().map(|public| &public.ai);
    let diagnostic = json!({
        "timestamp": now_local().to_rfc3339(),
        "appVersion": APP_VERSION,
        "errorCode": error.code,
        "errorMessage": error.message,
        "hasApiKey": settings
            .as_ref()
            .map(|settings| settings.has_api_key())
            .unwrap_or(false),
        "provider": ai.map(|ai| format!("{:?}", ai.provider)),
        "baseUrl": ai.map(|ai| ai.base_url.clone()),
        "model": ai.map(|ai| ai.model.clone()),
        "imageCount": image_urls.len(),
        "images": saved_images,
    });
    let path = folder.join("diagnostic.json");
    fs::write(&path, serde_json::to_string_pretty(&diagnostic).ok()?).ok()?;
    Some(path)
}

pub fn test_connection(settings: &Settings) -> AiConnectionResult {
    let start = Instant::now();
    let config = settings.public().ai;
    let body = json!({
        "model": config.model,
        "temperature": 0,
        "max_tokens": 32,
        "messages": [{ "role": "user", "content": "只回复两个字：可用" }]
    });
    match request(settings, &body, 20) {
        Ok(data) => {
            let content = message_content(&data);
            let latency = start.elapsed().as_millis() as i64;
            if content.trim().is_empty() {
                AiConnectionResult {
                    ok: false,
                    message: "连接成功但没有返回内容".into(),
                    latency_ms: Some(latency),
                }
            } else {
                AiConnectionResult {
                    ok: true,
                    message: format!("连接成功，模型 {}", config.model),
                    latency_ms: Some(latency),
                }
            }
        }
        Err(error) => AiConnectionResult {
            ok: false,
            message: error.message,
            latency_ms: Some(start.elapsed().as_millis() as i64),
        },
    }
}
