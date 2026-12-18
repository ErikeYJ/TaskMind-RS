use crate::constants::MAX_SCREENSHOT_BYTES;
use crate::error::{AppError, AppResult};
use crate::models::ScreenshotRow;
use base64::Engine;
use chrono::{Datelike, Local};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};
use regex::Regex;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct SavedImage {
    pub id: String,
    pub file_name: String,
    pub thumb_name: Option<String>,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

impl SavedImage {
    pub fn to_row(&self, task_id: &str, created_at: &str) -> ScreenshotRow {
        ScreenshotRow {
            id: self.id.clone(),
            task_id: task_id.to_string(),
            file_name: self.file_name.clone(),
            thumb_name: self.thumb_name.clone(),
            mime_type: self.mime_type.clone(),
            width: Some(self.width as i64),
            height: Some(self.height as i64),
            created_at: created_at.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AiImagePayload {
    pub base64: String,
    pub mime_type: String,
}

pub struct MediaService {
    pub images_dir: PathBuf,
}

fn data_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?is)^data:(image/(?:png|jpeg|jpg|webp));base64,(.+)$").unwrap()
    })
}

fn parse_data_url(data_url: &str) -> AppResult<(Vec<u8>, String)> {
    let trimmed = data_url.trim();
    let caps = data_url_regex()
        .captures(trimmed)
        .ok_or_else(|| AppError::new("只支持 PNG、JPEG、WebP 图片"))?;
    let raw_mime = caps.get(1).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
    let mime_type = if raw_mime == "image/jpg" {
        "image/jpeg".to_string()
    } else {
        raw_mime
    };
    let base64_text: String = caps
        .get(2)
        .map(|m| m.as_str().chars().filter(|c| !c.is_whitespace()).collect())
        .unwrap_or_default();
    let buffer = base64::engine::general_purpose::STANDARD
        .decode(base64_text.as_bytes())
        .map_err(|_| AppError::new("图片数据无效"))?;
    if buffer.is_empty() {
        return Err(AppError::new("图片内容为空"));
    }
    if buffer.len() > MAX_SCREENSHOT_BYTES {
        return Err(AppError::new("图片超过 20MB，请压缩后再试"));
    }
    Ok((buffer, mime_type))
}

fn decode_image(buffer: &[u8]) -> AppResult<DynamicImage> {
    image::load_from_memory(buffer).map_err(|_| AppError::new("无法识别这张图片，请换一张截图"))
}

fn validate_image(buffer: &[u8]) -> AppResult<(u32, u32)> {
    let img = decode_image(buffer)?;
    let (width, height) = img.dimensions();
    if width == 0 || height == 0 {
        return Err(AppError::new("图片尺寸无效"));
    }
    Ok((width, height))
}

fn extension_for(mime_type: &str) -> &'static str {
    match mime_type {
        "image/png" => "png",
        "image/webp" => "webp",
        _ => "jpg",
    }
}

fn resize_to_width(img: &DynamicImage, width: u32) -> DynamicImage {
    let (orig_w, orig_h) = img.dimensions();
    if width >= orig_w || orig_w == 0 {
        return img.clone();
    }
    let height = (((orig_h as f64) * (width as f64) / (orig_w as f64)).round() as u32).max(1);
    img.resize_exact(width, height, FilterType::Triangle)
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> AppResult<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut buffer = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(Cursor::new(&mut buffer), quality);
    encoder
        .encode_image(&rgb)
        .map_err(|e| AppError::new(format!("图片压缩失败：{e}")))?;
    Ok(buffer)
}

impl MediaService {
    pub fn new(user_data_dir: &Path) -> Self {
        let images_dir = user_data_dir.join("images");
        let _ = fs::create_dir_all(&images_dir);
        Self { images_dir }
    }

    pub fn save_image(&self, data_url: &str) -> AppResult<SavedImage> {
        let (buffer, mime_type) = parse_data_url(data_url)?;
        let (width, height) = validate_image(&buffer)?;
        let id = Uuid::new_v4().to_string();
        let now = Local::now();
        let year = now.year().to_string();
        let month = format!("{:02}", now.month());
        let ext = extension_for(&mime_type);
        let file_name = format!("{year}/{month}/{id}.{ext}");
        let dir = self.images_dir.join(&year).join(&month);
        fs::create_dir_all(&dir)?;
        let full_path = self.images_dir.join(&file_name);
        fs::write(&full_path, &buffer)?;

        let mut thumb_name = None;
        if let Ok(img) = decode_image(&buffer) {
            let target_width = width.min(480);
            let resized = if target_width < width {
                resize_to_width(&img, target_width)
            } else {
                img
            };
            if let Ok(thumb_buffer) = encode_jpeg(&resized, 82) {
                if !thumb_buffer.is_empty() {
                    let thumb_rel = format!("{year}/{month}/{id}.thumb.jpg");
                    let thumb_path = self.images_dir.join(&thumb_rel);
                    if fs::write(&thumb_path, thumb_buffer).is_ok() {
                        thumb_name = Some(thumb_rel);
                    }
                }
            }
        }

        Ok(SavedImage {
            id,
            file_name,
            thumb_name,
            mime_type,
            width,
            height,
        })
    }

    pub fn prepare_for_ai(&self, data_url: &str) -> AppResult<AiImagePayload> {
        let (buffer, mime_type) = parse_data_url(data_url)?;
        let (width, _height) = validate_image(&buffer)?;
        let img = decode_image(&buffer)?;

        let mut target_width = width.min(1600);
        let mut quality = 88u8;
        let mut resized = resize_to_width(&img, target_width);
        let mut compressed = encode_jpeg(&resized, quality)?;
        if compressed.len() > (4.5 * 1024.0 * 1024.0) as usize {
            target_width = width.min(1200);
            quality = 82;
            resized = resize_to_width(&img, target_width);
            compressed = encode_jpeg(&resized, quality)?;
        }
        if compressed.is_empty() {
            return Ok(AiImagePayload {
                base64: base64::engine::general_purpose::STANDARD.encode(&buffer),
                mime_type,
            });
        }
        Ok(AiImagePayload {
            base64: base64::engine::general_purpose::STANDARD.encode(&compressed),
            mime_type: "image/jpeg".to_string(),
        })
    }

    pub fn resolve_image_path(&self, file_name: &str) -> Option<PathBuf> {
        if file_name.is_empty() {
            return None;
        }
        let file_path = Path::new(file_name);
        if file_path.is_absolute() {
            return None;
        }
        let full_path = self.images_dir.join(file_path);
        let canonical_images = fs::canonicalize(&self.images_dir).ok()?;
        let canonical_full = fs::canonicalize(&full_path).ok()?;
        if !canonical_full.starts_with(&canonical_images) {
            return None;
        }
        if canonical_full.is_file() {
            Some(full_path)
        } else {
            None
        }
    }

    pub fn delete_files(&self, file_name: &str, thumb_name: Option<&str>) {
        let mut targets = vec![file_name.to_string()];
        if let Some(thumb) = thumb_name {
            targets.push(thumb.to_string());
        }
        for name in targets {
            if let Some(path) = self.resolve_image_path(&name) {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub fn data_url_to_bytes(data_url: &str) -> AppResult<(Vec<u8>, String)> {
        parse_data_url(data_url)
    }

    pub fn bytes_to_data_url(bytes: &[u8], mime: &str) -> String {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        format!("data:{mime};base64,{encoded}")
    }

    pub fn detect_image_mime(bytes: &[u8]) -> &'static str {
        match image::guess_format(bytes) {
            Ok(ImageFormat::Png) => "image/png",
            Ok(ImageFormat::WebP) => "image/webp",
            _ => "image/jpeg",
        }
    }
}
