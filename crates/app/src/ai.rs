use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::Context;
use taskmind_core::ai_service;
use taskmind_core::media::MediaService;
use taskmind_core::models::{AiErrorCode, AiExtractionError, AiExtractionResult};
use taskmind_core::settings::Settings;

pub struct AiJobResult {
    pub generation: u64,
    pub result: AiExtractionResult,
}

/// 在后台线程调用 core 的 AI 提取（阻塞 reqwest），完成后通过 channel 回传并唤醒 UI。
pub fn spawn_extract(
    ctx: Context,
    data_dir: PathBuf,
    data_urls: Vec<String>,
    generation: u64,
) -> Receiver<AiJobResult> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = match Settings::load(&data_dir) {
            Ok(settings) => {
                let media = MediaService::new(&data_dir);
                ai_service::extract_tasks(&settings, &media, &data_urls)
            }
            Err(error) => AiExtractionResult::Err {
                error: AiExtractionError {
                    code: AiErrorCode::Unknown,
                    message: format!("读取设置失败：{}", error.0),
                },
            },
        };
        let _ = tx.send(AiJobResult {
            generation,
            result,
        });
        ctx.request_repaint();
    });
    rx
}
