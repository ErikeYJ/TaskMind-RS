use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use base64::Engine as _;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
use taskmind_core::constants::MAX_SCREENSHOT_BYTES;
use taskmind_core::media::MediaService;
use taskmind_core::models::ScreenshotMeta;

const COMPRESS_THRESHOLD: usize = 3 * 1024 * 1024;
const COMPRESS_MAX_EDGE: u32 = 1920;
const PREVIEW_MAX_EDGE: u32 = 480;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntakeTarget {
    AddDialog,
    Detail,
}

pub struct PendingImage {
    pub data_url: String,
    pub file_name: Option<String>,
    pub preview: ColorImage,
}

pub struct IntakeOutcome {
    pub target: IntakeTarget,
    pub images: Vec<PendingImage>,
    pub errors: Vec<String>,
}

/// 把本地路径（拖拽/文件选择）在后台线程读取、校验、压缩后回传。
pub fn spawn_file_job(
    ctx: Context,
    tx: Sender<IntakeOutcome>,
    target: IntakeTarget,
    paths: Vec<PathBuf>,
) {
    std::thread::spawn(move || {
        let mut images = Vec::new();
        let mut errors = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|value| value.to_str())
                .map(str::to_string);
            match std::fs::read(&path) {
                Ok(bytes) => match pending_from_bytes(name.clone(), bytes) {
                    Ok(image) => images.push(image),
                    Err(error) => errors.push(format!(
                        "{}：{}",
                        name.unwrap_or_else(|| "图片".to_string()),
                        error
                    )),
                },
                Err(error) => errors.push(format!("读取文件失败：{error}")),
            }
        }
        let _ = tx.send(IntakeOutcome {
            target,
            images,
            errors,
        });
        ctx.request_repaint();
    });
}

/// 把剪贴板位图在后台线程转为 PNG/JPEG data URL 并生成预览。
pub fn spawn_clipboard_job(
    ctx: Context,
    tx: Sender<IntakeOutcome>,
    target: IntakeTarget,
    bitmaps: Vec<ColorImage>,
) {
    std::thread::spawn(move || {
        let mut images = Vec::new();
        let mut errors = Vec::new();
        for bitmap in bitmaps {
            match pending_from_color_image(bitmap) {
                Ok(image) => images.push(image),
                Err(error) => errors.push(error),
            }
        }
        let _ = tx.send(IntakeOutcome {
            target,
            images,
            errors,
        });
        ctx.request_repaint();
    });
}

fn image_mime(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

fn bytes_to_data_url(bytes: &[u8], mime: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{mime};base64,{encoded}")
}

fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut buffer), ImageFormat::Png)
        .map_err(|error| format!("图片编码失败：{error}"))?;
    Ok(buffer)
}

fn encode_jpeg(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let rgb = image.to_rgb8();
    let mut buffer = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(Cursor::new(&mut buffer), quality);
    encoder
        .encode_image(&rgb)
        .map_err(|error| format!("图片压缩失败：{error}"))?;
    Ok(buffer)
}

fn resize_longest_edge(image: &DynamicImage, max_edge: u32) -> DynamicImage {
    let (width, height) = image.dimensions();
    let longest = width.max(height);
    if longest <= max_edge || longest == 0 {
        return image.clone();
    }
    let scale = max_edge as f32 / longest as f32;
    let new_w = ((width as f32 * scale).round() as u32).max(1);
    let new_h = ((height as f32 * scale).round() as u32).max(1);
    image.resize_exact(new_w, new_h, FilterType::Triangle)
}

fn build_preview(image: &DynamicImage) -> ColorImage {
    let preview = resize_longest_edge(image, PREVIEW_MAX_EDGE);
    let (width, height) = preview.dimensions();
    let rgba = preview.to_rgba8();
    ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba)
}

fn build_pending(
    file_name: Option<String>,
    image: DynamicImage,
    original: Option<(Vec<u8>, Option<&'static str>)>,
) -> Result<PendingImage, String> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err("图片尺寸无效".to_string());
    }
    let preview = build_preview(&image);

    let (data_url, _) = match original {
        Some((bytes, Some(mime))) if bytes.len() <= COMPRESS_THRESHOLD => {
            (bytes_to_data_url(&bytes, mime), bytes.len())
        }
        Some((bytes, _)) if bytes.len() > COMPRESS_THRESHOLD => {
            let resized = resize_longest_edge(&image, COMPRESS_MAX_EDGE);
            let mut jpeg = encode_jpeg(&resized, 86)?;
            if jpeg.len() > MAX_SCREENSHOT_BYTES {
                jpeg = encode_jpeg(&resized, 78)?;
            }
            if jpeg.len() > MAX_SCREENSHOT_BYTES {
                return Err("图片超过 20MB，请压缩后再试".to_string());
            }
            (bytes_to_data_url(&jpeg, "image/jpeg"), jpeg.len())
        }
        _ => {
            let bytes = encode_png(&image)?;
            if bytes.len() > MAX_SCREENSHOT_BYTES {
                return Err("图片超过 20MB，请压缩后再试".to_string());
            }
            (bytes_to_data_url(&bytes, "image/png"), bytes.len())
        }
    };

    Ok(PendingImage {
        data_url,
        file_name,
        preview,
    })
}

pub fn pending_from_bytes(file_name: Option<String>, bytes: Vec<u8>) -> Result<PendingImage, String> {
    if bytes.is_empty() {
        return Err("图片内容为空".to_string());
    }
    if bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err("图片超过 20MB，请压缩后再试".to_string());
    }
    let format = image::guess_format(&bytes).map_err(|_| "无法识别这张图片，请换一张截图".to_string())?;
    let image = image::load_from_memory_with_format(&bytes, format)
        .map_err(|_| "无法识别这张图片，请换一张截图".to_string())?;
    let mime = image_mime(format);
    build_pending(file_name, image, Some((bytes, mime)))
}

pub fn pending_from_color_image(bitmap: ColorImage) -> Result<PendingImage, String> {
    let width = bitmap.width();
    let height = bitmap.height();
    if width == 0 || height == 0 {
        return Err("剪贴板图片尺寸无效".to_string());
    }
    let mut raw = Vec::with_capacity(width * height * 4);
    for pixel in bitmap.pixels() {
        raw.extend_from_slice(&pixel.to_array());
    }
    let rgba = RgbaImage::from_raw(width as u32, height as u32, raw)
        .ok_or_else(|| "剪贴板图片数据异常".to_string())?;
    let image = DynamicImage::ImageRgba8(rgba);
    build_pending(None, image, None)
}

// ---------------- 截图纹理缓存 ----------------

#[derive(Default)]
struct CacheEntry {
    thumb: Option<TextureHandle>,
    thumb_tried: bool,
    full: Option<TextureHandle>,
    full_tried: bool,
}

#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<String, CacheEntry>,
}

impl ImageCache {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }

    fn load_texture(
        ctx: &Context,
        media: &MediaService,
        shot: &ScreenshotMeta,
        kind: &str,
        names: &[&Option<String>],
        texture_name: &str,
    ) -> Option<TextureHandle> {
        for candidate in names {
            let Some(name) = candidate.as_deref() else {
                continue;
            };
            let Some(path) = media.resolve_image_path(name) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let Ok(image) = image::load_from_memory(&bytes) else {
                continue;
            };
            let (width, height) = image.dimensions();
            if width == 0 || height == 0 {
                continue;
            }
            let rgba = image.to_rgba8();
            let color = ColorImage::from_rgba_unmultiplied(
                [width as usize, height as usize],
                &rgba,
            );
            let _ = kind;
            return Some(ctx.load_texture(
                format!("tm-shot-{}-{}", shot.id, texture_name),
                color,
                TextureOptions::LINEAR,
            ));
        }
        None
    }

    pub fn thumb(
        &mut self,
        ctx: &Context,
        media: &MediaService,
        shot: &ScreenshotMeta,
    ) -> Option<TextureHandle> {
        let entry = self.entries.entry(shot.id.clone()).or_default();
        if !entry.thumb_tried {
            entry.thumb_tried = true;
            entry.thumb = Self::load_texture(
                ctx,
                media,
                shot,
                "thumb",
                &[&shot.thumb_name, &Some(shot.file_name.clone())],
                "thumb",
            );
        }
        entry.thumb.clone()
    }

    pub fn full(
        &mut self,
        ctx: &Context,
        media: &MediaService,
        shot: &ScreenshotMeta,
    ) -> Option<TextureHandle> {
        let entry = self.entries.entry(shot.id.clone()).or_default();
        if !entry.full_tried {
            entry.full_tried = true;
            entry.full = Self::load_texture(
                ctx,
                media,
                shot,
                "full",
                &[&Some(shot.file_name.clone()), &shot.thumb_name],
                "full",
            );
        }
        entry.full.clone()
    }
}

/// 背景预览纹理：用于添加任务对话框中的待保存截图。
pub fn texture_from_preview(ctx: &Context, key: &str, preview: &ColorImage) -> TextureHandle {
    ctx.load_texture(
        format!("tm-pending-{key}"),
        preview.clone(),
        TextureOptions::LINEAR,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_small_image_and_builds_data_url() {
        let mut bitmap = ColorImage::filled([2, 2], eframe::egui::Color32::from_rgb(10, 20, 30));
        bitmap.pixels_mut()[0] = eframe::egui::Color32::from_rgb(200, 100, 50);
        let pending = pending_from_color_image(bitmap).expect("pending");
        assert!(pending.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(pending.preview.resolution(), [2, 2]);
        assert_eq!(pending.preview.pixels()[0].to_array(), [200, 100, 50, 255]);
    }

    #[test]
    fn rejects_oversize_and_garbage_bytes() {
        assert!(pending_from_bytes(None, vec![0; MAX_SCREENSHOT_BYTES + 1]).is_err());
        assert!(pending_from_bytes(None, b"not an image".to_vec()).is_err());
    }

    #[test]
    fn file_bytes_roundtrip_png() {
        let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            4,
            4,
            image::Rgba([12, 34, 56, 255]),
        ));
        let bytes = encode_png(&image).expect("png");
        let pending = pending_from_bytes(Some("a.png".into()), bytes).expect("pending");
        assert!(pending.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(pending.preview.resolution(), [4, 4]);
    }
}
