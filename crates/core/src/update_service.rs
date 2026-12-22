use crate::constants::{RELEASES_API, RELEASES_PAGE};
use crate::models::UpdateCheckResult;
use crate::version::{compare_versions, normalize_version};
use reqwest::blocking::Client;
use serde_json::Value;
use std::time::Duration;
use url::Url;

fn release_notes(value: Option<&Value>) -> String {
    let Some(text) = value.and_then(|v| v.as_str()) else {
        return String::new();
    };
    let trimmed = text.trim();
    if trimmed.chars().count() > 1800 {
        let mut out: String = trimmed.chars().take(1800).collect();
        out.push('…');
        out
    } else {
        trimmed.to_string()
    }
}

pub fn valid_release_url(value: &str) -> bool {
    match Url::parse(value) {
        Ok(url) => {
            url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url.path().starts_with("/ErikeYJ/TaskMind-RS/releases/")
        }
        Err(_) => false,
    }
}

pub fn parse_update_response(status: u16, text: &str, current_version: &str) -> UpdateCheckResult {
    let mut result = UpdateCheckResult {
        ok: false,
        message: String::new(),
        current_version: current_version.to_string(),
        ..Default::default()
    };
    if status == 404 {
        result.message = "暂时没有可用的版本信息，请稍后再试".into();
        return result;
    }
    if status == 403 || status == 429 {
        result.message = "GitHub 请求受限，请稍后再试".into();
        return result;
    }
    if !(200..300).contains(&status) {
        result.message = format!("检查更新失败（HTTP {status}）");
        return result;
    }
    let data: Value = serde_json::from_str(text).unwrap_or_else(|_| Value::Null);
    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let Some(latest_version) = normalize_version(tag) else {
        result.message = "最新版本信息格式不正确，请稍后再试".into();
        return result;
    };
    let update_available = compare_versions(&latest_version, current_version) > 0;
    let release_url = data
        .get("html_url")
        .and_then(|v| v.as_str())
        .filter(|u| valid_release_url(u))
        .map(str::to_string)
        .unwrap_or_else(|| RELEASES_PAGE.to_string());
    let release_name = data
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("v{latest_version}"));
    result.ok = true;
    result.message = if update_available {
        format!("发现新版本 v{latest_version}")
    } else {
        "当前已是最新版本".into()
    };
    result.latest_version = Some(latest_version);
    result.update_available = Some(update_available);
    result.release_name = Some(release_name);
    result.release_url = Some(release_url);
    result.notes = Some(release_notes(data.get("body")));
    result.published_at = data
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    result
}

pub fn check_updates(current_version: &str) -> UpdateCheckResult {
    let client = match Client::builder().timeout(Duration::from_secs(10)).build() {
        Ok(client) => client,
        Err(_) => {
            return UpdateCheckResult {
                ok: false,
                message: "检查更新失败，请检查网络后重试".into(),
                current_version: current_version.to_string(),
                ..Default::default()
            }
        }
    };
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("TaskMind/{current_version}"))
        .send();
    let response = match response {
        Ok(resp) => resp,
        Err(error) => {
            return UpdateCheckResult {
                ok: false,
                message: if error.is_timeout() {
                    "检查更新超时，请检查网络后重试".into()
                } else {
                    "检查更新失败，请检查网络后重试".into()
                },
                current_version: current_version.to_string(),
                ..Default::default()
            };
        }
    };
    let status = response.status().as_u16();
    let text = response.text().unwrap_or_default();
    parse_update_response(status, &text, current_version)
}

pub fn default_release_url() -> &'static str {
    RELEASES_PAGE
}
