use base64::Engine as _;
use taskmind_core::ai_service;
use taskmind_core::media::MediaService;
use taskmind_core::models::AiExtractionResult;
use taskmind_core::settings::{AiConfigPatch, AiProvider, Settings, SettingsPatch};

fn image_data_url(value: &str) -> String {
    if value.starts_with("data:") {
        return value.to_string();
    }
    let bytes = std::fs::read(value).expect("read TASKMIND_AI_E2E_IMAGE");
    let ext = std::path::Path::new(value)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

#[test]
#[ignore = "真实 AI E2E：设置 TASKMIND_AI_KEY、TASKMIND_AI_E2E_IMAGE（图片路径或 data URL）后 cargo test -- --ignored 运行"]
fn ai_extract_live_e2e_with_diagnostics() {
    let key = std::env::var("TASKMIND_AI_KEY").expect("需要 TASKMIND_AI_KEY");
    let image = std::env::var("TASKMIND_AI_E2E_IMAGE").expect("需要 TASKMIND_AI_E2E_IMAGE");
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::load(dir.path()).unwrap();
    let (ok, message) = settings.set_api_key(&key);
    assert!(ok, "保存 API Key 失败：{message}");
    let base_url = std::env::var("TASKMIND_AI_BASE_URL")
        .unwrap_or_else(|_| "https://opencode.ai/inference/go/openai/v1".to_string());
    let model = std::env::var("TASKMIND_AI_MODEL")
        .unwrap_or_else(|_| "deepseek-v4.1-flash".to_string());
    settings
        .apply_patch(&SettingsPatch {
            ai: Some(AiConfigPatch {
                provider: Some(AiProvider::Custom),
                base_url: Some(base_url),
                model: Some(model),
            }),
            ..Default::default()
        })
        .unwrap();
    let media = MediaService::new(dir.path());
    let data_url = image_data_url(&image);
    let result = ai_service::extract_tasks(&settings, &media, &[data_url.clone()]);
    match result {
        AiExtractionResult::Ok { tasks } => {
            assert!(!tasks.is_empty());
            println!("AI E2E 识别到 {} 个任务：{}", tasks.len(), tasks[0].title);
        }
        AiExtractionResult::Err { error } => {
            let diagnostic = ai_service::write_ai_failure_diagnostic(
                dir.path(),
                &error,
                &[data_url],
                &[Some(image)],
            );
            panic!(
                "AI E2E 失败（{:?}）：{}；诊断信息：{:?}",
                error.code, error.message, diagnostic
            );
        }
    }
}
