use crate::constants::{RELEASES_API, RELEASES_PAGE};
use crate::models::{UpdateAsset, UpdateCheckResult};
use crate::version::{compare_versions, normalize_version};
use reqwest::blocking::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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

pub fn valid_download_url(value: &str) -> bool {
    match Url::parse(value) {
        Ok(url) => {
            url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url
                    .path()
                    .starts_with("/ErikeYJ/TaskMind-RS/releases/download/")
        }
        Err(_) => false,
    }
}

fn normalize_sha256(value: Option<&Value>) -> Option<String> {
    let digest = value.and_then(Value::as_str)?.trim();
    let hex = digest
        .strip_prefix("sha256:")
        .unwrap_or(digest)
        .to_ascii_lowercase();
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

fn parse_asset(value: &Value) -> Option<UpdateAsset> {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && !name.contains('/')
                && !name.contains('\\')
                && name.to_ascii_lowercase().ends_with(".exe")
        })?
        .to_string();
    let url = value
        .get("browser_download_url")
        .and_then(Value::as_str)
        .filter(|url| valid_download_url(url))?
        .to_string();
    let size = value.get("size").and_then(Value::as_u64);
    let sha256 = normalize_sha256(value.get("digest"));
    Some(UpdateAsset {
        name,
        url,
        size,
        sha256,
    })
}

fn parse_update_assets(data: &Value, version: &str) -> (Option<UpdateAsset>, Option<UpdateAsset>) {
    let Some(assets) = data.get("assets").and_then(Value::as_array) else {
        return (None, None);
    };
    let mut installer: Option<(bool, UpdateAsset)> = None;
    let mut portable: Option<(bool, UpdateAsset)> = None;
    for item in assets {
        let Some(asset) = parse_asset(item) else {
            continue;
        };
        let lower = asset.name.to_ascii_lowercase();
        let is_installer = lower.ends_with("-x64.exe");
        let is_portable = lower.ends_with("-portable.exe");
        if !is_installer && !is_portable {
            continue;
        }
        let exact = asset.name.contains(version);
        let slot = if is_installer {
            &mut installer
        } else {
            &mut portable
        };
        let replace = match slot {
            None => true,
            Some((current_exact, _)) => exact && !*current_exact,
        };
        if replace {
            *slot = Some((exact, asset));
        }
    }
    (installer.map(|(_, a)| a), portable.map(|(_, a)| a))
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
    let (installer, portable) = parse_update_assets(&data, &latest_version);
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
    result.installer = installer;
    result.portable = portable;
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
            }
        }
    };
    let status = response.status().as_u16();
    let text = response.text().unwrap_or_default();
    parse_update_response(status, &text, current_version)
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("读取更新包失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("读取更新包失败：{e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn verify_sha256_file(path: &Path, expected: &str) -> Result<(), String> {
    let expected = expected.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("更新包校验信息无效，请打开发布页手动下载".into());
    }
    let actual = sha256_file(path)?;
    if actual != expected {
        return Err("更新包校验失败（SHA256 不匹配），请打开发布页手动下载".into());
    }
    Ok(())
}

pub fn download_update_asset<F>(
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, Option<u64>),
{
    if !valid_download_url(url) {
        return Err("更新包下载地址无效，请打开发布页手动下载".into());
    }
    if expected_sha256.len() != 64
        || !expected_sha256.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err("该更新包缺少有效校验信息，请打开发布页手动下载".into());
    }
    download_to_destination(url, destination, expected_sha256, on_progress)
}

fn download_to_destination<F>(
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, Option<u64>),
{
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|_| "下载更新失败，请检查网络后重试".to_string())?;
    let mut response = client
        .get(url)
        .header("Accept", "application/octet-stream")
        .header("User-Agent", "TaskMind-Updater")
        .send()
        .map_err(|error| {
            if error.is_timeout() {
                "下载更新超时，请检查网络后重试".to_string()
            } else {
                "下载更新失败，请检查网络后重试".to_string()
            }
        })?;
    let status = response.status().as_u16();
    if status == 404 {
        return Err("更新包不存在，请打开发布页手动下载".into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("下载更新失败（HTTP {status}）"));
    }
    let total = response.content_length();
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建更新目录失败：{e}"))?;
    }
    let mut part_os = destination.as_os_str().to_os_string();
    part_os.push(".part");
    let part_path = PathBuf::from(part_os);
    let _ = fs::remove_file(&part_path);
    let result = (|| -> Result<(), String> {
        let mut file = File::create(&part_path).map_err(|e| format!("写入更新包失败：{e}"))?;
        let mut hasher = Sha256::new();
        let mut downloaded = 0u64;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = response
                .read(&mut buffer)
                .map_err(|e| format!("下载更新失败：{e}"))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])
                .map_err(|e| format!("写入更新包失败：{e}"))?;
            hasher.update(&buffer[..read]);
            downloaded += read as u64;
            on_progress(downloaded, total);
        }
        file.flush()
            .map_err(|e| format!("写入更新包失败：{e}"))?;
        let actual = format!("{:x}", hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err("更新包校验失败（SHA256 不匹配），请打开发布页手动下载".into());
        }
        if destination.exists() {
            fs::remove_file(destination).map_err(|e| format!("覆盖旧更新包失败：{e}"))?;
        }
        fs::rename(&part_path, destination).map_err(|e| format!("保存更新包失败：{e}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    result
}

pub fn default_release_url() -> &'static str {
    RELEASES_PAGE
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        format!("http://{addr}/update.exe")
    }

    #[test]
    fn downloads_and_verifies_update_payload() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("update.exe");
        let expected_path = dir.path().join("expected.bin");
        std::fs::write(&expected_path, b"taskmind-update-payload").unwrap();
        let expected = sha256_file(&expected_path).unwrap();
        let url = serve_once(b"taskmind-update-payload");
        let mut last = (0u64, None);
        download_to_destination(&url, &dest, &expected, |downloaded, total| {
            last = (downloaded, total);
        })
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"taskmind-update-payload");
        assert_eq!(last.0, 23);
        assert_eq!(last.1, Some(23));
        verify_sha256_file(&dest, &expected).unwrap();
    }

    #[test]
    fn rejects_checksum_mismatch_and_cleans_partial_download() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("update.exe");
        let url = serve_once(b"tampered-payload");
        let err = download_to_destination(&url, &dest, &"0".repeat(64), |_, _| {}).unwrap_err();
        assert!(err.contains("校验失败"));
        assert!(!dest.exists());
        let part = dir.path().join("update.exe.part");
        assert!(!part.exists());
    }

    #[test]
    fn public_downloader_requires_trusted_github_release_url() {
        let dir = tempfile::tempdir().unwrap();
        let err = download_update_asset(
            "https://example.com/TaskMind-0.3.3-x64.exe",
            &dir.path().join("update.exe"),
            &"a".repeat(64),
            |_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("下载地址无效"));
    }
}
