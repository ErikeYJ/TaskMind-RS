use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use taskmind_core::models::{UpdateAsset, UpdateCheckResult};
use taskmind_core::update_service;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAssetKind {
    Installer,
    Portable,
}

#[derive(Clone, Debug)]
pub struct UpdateDownloadPlan {
    pub asset: UpdateAsset,
    pub kind: UpdateAssetKind,
    pub destination: PathBuf,
}

#[derive(Clone, Debug)]
pub struct DownloadedUpdate {
    pub version: String,
    pub kind: UpdateAssetKind,
    pub path: PathBuf,
}

#[derive(Debug)]
pub enum UpdateDownloadEvent {
    Progress { downloaded: u64, total: Option<u64> },
    Finished(Result<DownloadedUpdate, String>),
}

fn valid_asset_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.to_ascii_lowercase().ends_with(".exe")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && !name.starts_with('.')
}

pub fn installed_exe_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey("Software\\TaskMind-RS").ok()?;
        let dir: String = key.get_value("InstallDir").ok()?;
        let dir = dir.trim();
        if dir.is_empty() {
            return None;
        }
        Some(PathBuf::from(dir).join("TaskMind.exe"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn running_from_install_dir() -> bool {
    let Some(installed) = installed_exe_path() else {
        return false;
    };
    let Ok(current) = std::env::current_exe() else {
        return false;
    };
    match (
        std::fs::canonicalize(&current),
        std::fs::canonicalize(&installed),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => current
            .to_string_lossy()
            .eq_ignore_ascii_case(&installed.to_string_lossy()),
    }
}

pub fn resolve_download_plan(
    result: &UpdateCheckResult,
    installed: bool,
) -> Result<UpdateDownloadPlan, String> {
    let version = result
        .latest_version
        .clone()
        .filter(|version| !version.trim().is_empty())
        .ok_or_else(|| "缺少版本信息，请重新检查更新".to_string())?;
    let (asset, kind) = if installed {
        (result.installer.clone(), UpdateAssetKind::Installer)
    } else if let Some(portable) = result.portable.clone() {
        (Some(portable), UpdateAssetKind::Portable)
    } else {
        (
            None,
            UpdateAssetKind::Portable,
        )
    };
    let asset = asset.ok_or_else(|| {
        if kind == UpdateAssetKind::Installer {
            "该版本未提供自动更新安装包，请打开发布页手动下载".to_string()
        } else {
            "该版本未提供绿色版自动更新包，请打开发布页手动下载".to_string()
        }
    })?;
    if !update_service::valid_download_url(&asset.url) {
        return Err("更新包下载地址无效，请打开发布页手动下载".into());
    }
    let Some(sha256) = asset.sha256.as_deref() else {
        return Err("该更新包缺少校验信息，请打开发布页手动下载".into());
    };
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("该更新包校验信息无效，请打开发布页手动下载".into());
    }
    let file_name = if valid_asset_file_name(&asset.name) {
        asset.name.clone()
    } else {
        format!("TaskMind-update-{version}.exe")
    };
    let destination = std::env::temp_dir()
        .join("TaskMind-update")
        .join(file_name);
    Ok(UpdateDownloadPlan {
        asset,
        kind,
        destination,
    })
}

pub fn start_download(
    ctx: egui::Context,
    plan: UpdateDownloadPlan,
    version: String,
) -> Receiver<UpdateDownloadEvent> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let progress_tx = tx.clone();
        let progress_ctx = ctx.clone();
        let expected = plan.asset.sha256.clone().unwrap_or_default();
        let result = update_service::download_update_asset(
            &plan.asset.url,
            &plan.destination,
            &expected,
            |downloaded, total| {
                let _ = progress_tx.send(UpdateDownloadEvent::Progress { downloaded, total });
                progress_ctx.request_repaint();
            },
        );
        let finished = result.map(|()| DownloadedUpdate {
            version,
            kind: plan.kind,
            path: plan.destination,
        });
        let _ = tx.send(UpdateDownloadEvent::Finished(finished));
        ctx.request_repaint();
    });
    rx
}

fn ps_quote(value: &Path) -> String {
    let text = value.to_string_lossy();
    format!("'{}'", text.replace('\'', "''"))
}

fn build_install_script(
    downloaded: &DownloadedUpdate,
    current_exe: &Path,
    relaunch_exe: &Path,
    pid: u32,
) -> String {
    match downloaded.kind {
        UpdateAssetKind::Installer => format!(
            "$ErrorActionPreference = 'SilentlyContinue'\r\n\
             try {{ Wait-Process -Id {pid} -Timeout 120 }} catch {{}}\r\n\
             Start-Process -FilePath {} -ArgumentList '/S' -Wait\r\n\
             Start-Process -FilePath {}\r\n\
             Remove-Item -LiteralPath {} -Force\r\n\
             Remove-Item -LiteralPath $PSCommandPath -Force\r\n",
            ps_quote(&downloaded.path),
            ps_quote(relaunch_exe),
            ps_quote(&downloaded.path),
        ),
        UpdateAssetKind::Portable => format!(
            "$ErrorActionPreference = 'SilentlyContinue'\r\n\
             try {{ Wait-Process -Id {pid} -Timeout 120 }} catch {{}}\r\n\
             Copy-Item -LiteralPath {} -Destination {} -Force\r\n\
             Start-Process -FilePath {}\r\n\
             Remove-Item -LiteralPath {} -Force\r\n\
             Remove-Item -LiteralPath $PSCommandPath -Force\r\n",
            ps_quote(&downloaded.path),
            ps_quote(current_exe),
            ps_quote(current_exe),
            ps_quote(&downloaded.path),
        ),
    }
}

pub fn launch_install(downloaded: &DownloadedUpdate) -> Result<(), String> {
    let metadata = std::fs::metadata(&downloaded.path)
        .map_err(|_| "找不到已下载的更新包，请重新下载".to_string())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("更新包无效，请重新下载".into());
    }
    let current_exe =
        std::env::current_exe().map_err(|e| format!("无法获取当前程序路径：{e}"))?;
    let relaunch_exe = match downloaded.kind {
        UpdateAssetKind::Installer => installed_exe_path().unwrap_or_else(|| current_exe.clone()),
        UpdateAssetKind::Portable => {
            let parent = current_exe
                .parent()
                .ok_or_else(|| "无法获取当前程序目录".to_string())?;
            let probe = parent.join(format!(".taskmind-update-write-{}.tmp", std::process::id()));
            let writable = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&probe)
                .is_ok();
            let _ = std::fs::remove_file(&probe);
            if !writable {
                return Err("当前程序目录不可写，请打开发布页手动下载".into());
            }
            current_exe.clone()
        }
    };
    let script = build_install_script(
        downloaded,
        &current_exe,
        &relaunch_exe,
        std::process::id(),
    );
    let script_path = std::env::temp_dir().join(format!(
        "TaskMind-update-{}.ps1",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&script_path);
    let mut content = String::with_capacity(script.len() + 1);
    content.push('\u{feff}');
    content.push_str(&script);
    std::fs::write(&script_path, content.as_bytes())
        .map_err(|e| format!("创建更新脚本失败：{e}"))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("启动更新安装程序失败：{e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = script_path;
        Err("自动安装更新仅支持 Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, url_suffix: &str) -> UpdateAsset {
        UpdateAsset {
            name: name.to_string(),
            url: format!(
                "https://github.com/ErikeYJ/TaskMind-RS/releases/download/v0.3.3/{url_suffix}"
            ),
            size: Some(1234),
            sha256: Some("a".repeat(64)),
        }
    }

    fn check_result() -> UpdateCheckResult {
        UpdateCheckResult {
            ok: true,
            message: "发现新版本 v0.3.3".into(),
            current_version: "0.3.2".into(),
            latest_version: Some("0.3.3".into()),
            update_available: Some(true),
            installer: Some(asset("TaskMind-0.3.3-x64.exe", "TaskMind-0.3.3-x64.exe")),
            portable: Some(asset(
                "TaskMind-0.3.3-portable.exe",
                "TaskMind-0.3.3-portable.exe",
            )),
            ..Default::default()
        }
    }

    #[test]
    fn download_plan_chooses_installer_or_portable_by_install_mode() {
        let result = check_result();
        let installed = resolve_download_plan(&result, true).unwrap();
        assert_eq!(installed.kind, UpdateAssetKind::Installer);
        assert_eq!(installed.asset.name, "TaskMind-0.3.3-x64.exe");
        let portable = resolve_download_plan(&result, false).unwrap();
        assert_eq!(portable.kind, UpdateAssetKind::Portable);
        assert_eq!(portable.asset.name, "TaskMind-0.3.3-portable.exe");
    }

    #[test]
    fn download_plan_requires_checksum_and_valid_url() {
        let mut result = check_result();
        result.installer.as_mut().unwrap().sha256 = None;
        assert!(resolve_download_plan(&result, true)
            .unwrap_err()
            .contains("校验信息"));
        let mut result = check_result();
        result.portable.as_mut().unwrap().url =
            "https://example.com/TaskMind-0.3.3-portable.exe".into();
        assert!(resolve_download_plan(&result, false)
            .unwrap_err()
            .contains("下载地址无效"));
    }

    #[test]
    fn download_plan_sanitizes_unexpected_asset_names() {
        let mut result = check_result();
        result.installer.as_mut().unwrap().name = "../evil.exe".into();
        let plan = resolve_download_plan(&result, true).unwrap();
        assert_eq!(
            plan.destination.file_name().and_then(|n| n.to_str()),
            Some("TaskMind-update-0.3.3.exe")
        );
    }

    #[test]
    fn install_scripts_wait_for_exit_and_apply_update() {
        let downloaded = DownloadedUpdate {
            version: "0.3.3".into(),
            kind: UpdateAssetKind::Installer,
            path: PathBuf::from(r"C:\Temp\TaskMind-update\TaskMind-0.3.3-x64.exe"),
        };
        let script = build_install_script(
            &downloaded,
            Path::new(r"C:\Apps\TaskMind-RS\TaskMind.exe"),
            Path::new(r"C:\Apps\TaskMind-RS\TaskMind.exe"),
            4321,
        );
        assert!(script.contains("Wait-Process -Id 4321 -Timeout 120"));
        assert!(script.contains("-ArgumentList '/S' -Wait"));
        assert!(script.contains(r"Start-Process -FilePath 'C:\Apps\TaskMind-RS\TaskMind.exe'"));

        let portable = DownloadedUpdate {
            kind: UpdateAssetKind::Portable,
            ..downloaded
        };
        let script = build_install_script(
            &portable,
            Path::new(r"C:\Tools\TaskMind.exe"),
            Path::new(r"C:\Tools\TaskMind.exe"),
            4321,
        );
        assert!(script.contains("Copy-Item -LiteralPath"));
        assert!(script.contains(r"-Destination 'C:\Tools\TaskMind.exe' -Force"));
        assert!(!script.contains("-ArgumentList '/S'"));
    }
}
