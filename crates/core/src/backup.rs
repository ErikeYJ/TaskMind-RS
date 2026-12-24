use crate::db::SCHEMA_VERSION;
use crate::error::{AppError, AppResult};
use crate::settings::Settings;
use chrono::{DateTime, Datelike, Local, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MAX_IMPORT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PendingImportResult {
    pub applied: bool,
    pub error: Option<String>,
}

pub fn timestamp_for_file() -> String {
    Utc::now().format("%Y-%m-%d-%H-%M-%S").to_string()
}

fn add_directory_to_zip(
    writer: &mut ZipWriter<File>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
) -> AppResult<()> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for entry in entries {
        let name = entry.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let zip_name = format!("{prefix}/{name}");
        if entry.is_dir() {
            add_directory_to_zip(writer, &entry, &zip_name, options)?;
        } else if entry.is_file() {
            writer.start_file(zip_name, options)?;
            let mut file = File::open(&entry)?;
            io::copy(&mut file, writer)?;
        }
    }
    Ok(())
}

pub fn write_backup_zip(
    destination: &Path,
    temp_db_path: &Path,
    images_dir: &Path,
    settings_json: &Value,
) -> AppResult<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(destination)?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    writer.start_file("taskmind.db", options)?;
    let mut db_file = File::open(temp_db_path)?;
    io::copy(&mut db_file, &mut writer)?;

    add_directory_to_zip(&mut writer, images_dir, "images", options)?;

    writer.start_file("settings.json", options)?;
    let settings_text = serde_json::to_string_pretty(settings_json)?;
    writer.write_all(settings_text.as_bytes())?;

    writer.finish()?;
    Ok(())
}

fn validate_zip_path(entry_path: &str) -> AppResult<String> {
    let normalized = entry_path
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string();
    if normalized.is_empty() || normalized.starts_with('/') {
        return Err(AppError::new("备份包包含非法路径"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(AppError::new("备份包包含非法路径"));
    }
    if normalized.split('/').any(|part| part == "..") {
        return Err(AppError::new("备份包包含非法路径"));
    }
    let allowed = normalized == "taskmind.db"
        || normalized == "settings.json"
        || normalized == "images"
        || normalized == "images/"
        || normalized.starts_with("images/");
    if !allowed {
        return Err(AppError::new(format!(
            "备份包包含不支持的文件：{normalized}"
        )));
    }
    Ok(normalized)
}

pub fn extract_backup_zip(zip_path: &Path, destination: &Path) -> AppResult<()> {
    let file = File::open(zip_path).map_err(|e| AppError::new(format!("无法读取备份包：{e}")))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| AppError::new(format!("备份包格式不正确：{e}")))?;
    fs::create_dir_all(destination)?;
    let root = fs::canonicalize(destination)?;
    let mut total_bytes: u64 = 0;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| AppError::new(format!("读取备份包失败：{e}")))?;
        let normalized = validate_zip_path(entry.name())?;
        if entry.is_dir() {
            continue;
        }
        total_bytes = total_bytes.saturating_add(entry.size());
        if total_bytes > MAX_IMPORT_BYTES {
            return Err(AppError::new("备份包过大，无法导入"));
        }
        let target = root.join(&normalized);
        if !target.starts_with(&root) {
            return Err(AppError::new("备份包包含非法路径"));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&target)?;
        io::copy(&mut entry, &mut output)?;
    }
    Ok(())
}

pub fn validate_backup_database(db_path: &Path) -> AppResult<()> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| AppError::new("备份数据库无法读取"))?;
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|_| AppError::new("备份数据库无法读取"))?;
    if version < 1 {
        return Err(AppError::new("备份数据库版本不受支持"));
    }
    let table: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'tasks'",
            [],
            |row| row.get(0),
        )
        .ok();
    if table.is_none() {
        return Err(AppError::new("备份数据库缺少任务表"));
    }
    Ok(())
}

pub fn sqlite_snapshot(conn: &Connection, dest_db: &Path) -> AppResult<()> {
    if dest_db.exists() {
        fs::remove_file(dest_db)?;
    }
    if let Some(parent) = dest_db.parent() {
        fs::create_dir_all(parent)?;
    }
    let dest = dest_db.to_string_lossy().to_string();
    conn.execute("VACUUM INTO ?1", rusqlite::params![dest])
        .map_err(|e| AppError::new(format!("数据库快照失败：{e}")))?;
    Ok(())
}

pub fn local_day_key(date: DateTime<Local>) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

pub fn is_auto_backup_due(last_backup_at: Option<&str>, now: DateTime<Local>) -> bool {
    let Some(last) = last_backup_at else {
        return true;
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(last) else {
        return true;
    };
    local_day_key(parsed.with_timezone(&Local)) != local_day_key(now)
}

pub fn prune_backup_files(directory: &Path, prefix: &str, keep_count: i64) -> Vec<String> {
    let keep = keep_count.clamp(1, 100) as usize;
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<(String, PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !entry.path().is_file() || !name.starts_with(prefix) || !name.ends_with(".zip") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                files.push((name, entry.path(), mtime));
            }
        }
    }
    files.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.0.cmp(&a.0)));
    let mut deleted = Vec::new();
    for (name, path, _) in files.into_iter().skip(keep) {
        if fs::remove_file(&path).is_ok() {
            deleted.push(name);
        }
    }
    deleted
}

pub fn create_pre_migration_backup_if_needed(
    settings: &Settings,
    db_path: &Path,
) -> AppResult<Option<PathBuf>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let probe = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let version: i64 = probe.pragma_query_value(None, "user_version", |row| row.get(0))?;
    drop(probe);
    if version >= SCHEMA_VERSION {
        return Ok(None);
    }
    let backup_dir = settings.data_dir().join("backups");
    fs::create_dir_all(&backup_dir)?;
    let rand4 = &Uuid::new_v4().to_string()[..4];
    let destination = backup_dir.join(format!(
        "TaskMind-pre-migration-v{version}-{}-{rand4}.zip",
        timestamp_for_file()
    ));
    let temp_db = settings
        .data_dir()
        .join(format!("pre-migration-{}.db", Uuid::new_v4()));
    let source = Connection::open(db_path)?;
    let result = (|| -> AppResult<()> {
        sqlite_snapshot(&source, &temp_db)?;
        write_backup_zip(
            &destination,
            &temp_db,
            &settings.images_dir(),
            &settings.stored_for_backup(),
        )
    })();
    drop(source);
    let _ = fs::remove_file(&temp_db);
    let _ = fs::remove_file(format!("{}-wal", temp_db.to_string_lossy()));
    let _ = fs::remove_file(format!("{}-shm", temp_db.to_string_lossy()));
    result?;
    prune_backup_files(&backup_dir, "TaskMind-pre-migration-", 3);
    Ok(Some(destination))
}

pub fn stage_import(data_dir: &Path, zip_path: &Path) -> AppResult<PathBuf> {
    let staging = data_dir.join("imports").join(Uuid::new_v4().to_string());
    fs::create_dir_all(&staging)?;
    let result = (|| -> AppResult<()> {
        extract_backup_zip(zip_path, &staging)?;
        let db_path = staging.join("taskmind.db");
        let settings_path = staging.join("settings.json");
        if !db_path.exists() || !settings_path.exists() {
            return Err(AppError::new("备份包缺少 taskmind.db 或 settings.json"));
        }
        validate_backup_database(&db_path)?;
        let text = fs::read_to_string(&settings_path)?;
        let value: Value =
            serde_json::from_str(&text).map_err(|_| AppError::new("备份设置文件无效"))?;
        if !value.is_object() {
            return Err(AppError::new("备份设置文件无效"));
        }
        let images_dir = staging.join("images");
        if images_dir.exists() && !images_dir.is_dir() {
            return Err(AppError::new("备份图片目录无效"));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result?;
    Ok(staging)
}

pub fn write_pending_import(data_dir: &Path, source_dir: &Path) -> AppResult<()> {
    let marker = json!({
        "sourceDir": source_dir.to_string_lossy(),
        "requestedAt": crate::date::now_iso(),
    });
    fs::write(
        data_dir.join("pending-import.json"),
        serde_json::to_string_pretty(&marker)?,
    )?;
    Ok(())
}

fn move_if_exists(source: &Path, destination: &Path) -> io::Result<()> {
    if !source.exists() {
        return Ok(());
    }
    if fs::rename(source, destination).is_ok() {
        return Ok(());
    }
    // 回退：复制后删除（极少见，例如跨卷）
    if source.is_dir() {
        copy_dir_recursive(source, destination)?;
        fs::remove_dir_all(source)?;
    } else {
        fs::copy(source, destination)?;
        fs::remove_file(source)?;
    }
    Ok(())
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let src = entry.path();
        let dst = destination.join(entry.file_name());
        if src.is_dir() {
            copy_dir_recursive(&src, &dst)?;
        } else {
            fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

pub fn apply_pending_import(data_dir: &Path) -> PendingImportResult {
    let marker_path = data_dir.join("pending-import.json");
    if !marker_path.exists() {
        return PendingImportResult {
            applied: false,
            error: None,
        };
    }
    let marker: Value = match fs::read_to_string(&marker_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
    {
        Some(value) => value,
        None => {
            let _ = fs::remove_file(&marker_path);
            return PendingImportResult {
                applied: false,
                error: Some("导入标记损坏，已忽略".into()),
            };
        }
    };
    let imports_root = data_dir.join("imports");
    let source_str = marker
        .get("sourceDir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let source_dir = PathBuf::from(&source_str);
    let imports_root_abs = fs::canonicalize(&imports_root).unwrap_or_else(|_| imports_root.clone());
    let source_abs = fs::canonicalize(&source_dir).unwrap_or(source_dir.clone());
    if !source_abs.starts_with(&imports_root_abs) || source_abs == imports_root_abs {
        let _ = fs::remove_file(&marker_path);
        return PendingImportResult {
            applied: false,
            error: Some("导入目录无效，已取消".into()),
        };
    }
    let source_db = source_abs.join("taskmind.db");
    let source_settings = source_abs.join("settings.json");
    if !source_db.exists() || !source_settings.exists() {
        let _ = fs::remove_file(&marker_path);
        return PendingImportResult {
            applied: false,
            error: Some("导入包缺少数据库或设置文件".into()),
        };
    }

    let old_settings: Value = fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));

    let stamp = Utc::now()
        .format("%Y-%m-%dT%H-%M-%S-%3fZ")
        .to_string();
    let backup_dir = data_dir.join(format!("pre-import-{stamp}"));
    if fs::create_dir_all(&backup_dir).is_err() {
        let _ = fs::remove_file(&marker_path);
        return PendingImportResult {
            applied: false,
            error: Some("无法创建导入备份目录".into()),
        };
    }

    let items = [
        "taskmind.db",
        "taskmind.db-wal",
        "taskmind.db-shm",
        "settings.json",
        "images",
    ];
    let result = (|| -> AppResult<()> {
        for item in items {
            move_if_exists(&data_dir.join(item), &backup_dir.join(item))?;
        }
        fs::copy(&source_db, data_dir.join("taskmind.db"))?;
        fs::copy(&source_settings, data_dir.join("settings.json"))?;
        let source_images = source_abs.join("images");
        let dest_images = data_dir.join("images");
        if source_images.exists() {
            copy_dir_recursive(&source_images, &dest_images)?;
        } else {
            fs::create_dir_all(&dest_images)?;
        }
        // 恢复本机 API Key 与开机自启偏好
        let settings_file = data_dir.join("settings.json");
        if let Ok(text) = fs::read_to_string(&settings_file) {
            if let Ok(mut imported) = serde_json::from_str::<Value>(&text) {
                if let Some(obj) = imported.as_object_mut() {
                    let old_key = old_settings.get("encryptedApiKey").and_then(|v| v.as_str());
                    let imported_has_key = obj
                        .get("encryptedApiKey")
                        .map(|v| v.is_string())
                        .unwrap_or(false);
                    if let Some(key) = old_key.filter(|k| !k.is_empty()) {
                        if !imported_has_key {
                            obj.insert("encryptedApiKey".into(), Value::String(key.to_string()));
                        }
                    }
                    if let Some(auto) = old_settings.get("autostart").and_then(|v| v.as_bool()) {
                        obj.insert("autostart".into(), Value::Bool(auto));
                    }
                    let _ = fs::write(&settings_file, serde_json::to_string_pretty(&imported).unwrap_or_default());
                }
            }
        }
        let _ = fs::remove_file(&marker_path);
        let _ = fs::remove_dir_all(&source_abs);
        Ok(())
    })();

    match result {
        Ok(()) => PendingImportResult {
            applied: true,
            error: None,
        },
        Err(error) => {
            // 尝试回滚
            let _ = fs::remove_file(data_dir.join("taskmind.db"));
            let _ = fs::remove_file(data_dir.join("settings.json"));
            let _ = fs::remove_dir_all(data_dir.join("images"));
            for item in items {
                let _ = move_if_exists(&backup_dir.join(item), &data_dir.join(item));
            }
            let _ = fs::remove_file(&marker_path);
            PendingImportResult {
                applied: false,
                error: Some(error.0),
            }
        }
    }
}

/// 清理 `imports/` 下没有被 `pending-import.json` 引用的孤儿暂存目录。
/// 用于应用启动时回收“停在导入确认后用任务管理器强杀”等场景遗留的暂存数据。
pub fn cleanup_orphan_imports(data_dir: &Path) {
    let imports_root = data_dir.join("imports");
    let Ok(entries) = fs::read_dir(&imports_root) else {
        return;
    };
    let active = fs::read_to_string(data_dir.join("pending-import.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|marker| {
            marker
                .get("sourceDir")
                .and_then(|value| value.as_str())
                .map(PathBuf::from)
        })
        .and_then(|source| fs::canonicalize(source).ok());
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let absolute = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if active.as_ref().is_some_and(|active| active == &absolute) {
            continue;
        }
        let _ = fs::remove_dir_all(&path);
    }
}
