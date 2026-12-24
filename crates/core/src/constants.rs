pub const APP_NAME: &str = "TaskMind";
pub const APP_VERSION: &str = "0.3.4";

pub const DEFAULT_BALL_SIZE: i32 = 88;
pub const MIN_BALL_SIZE: i32 = 56;
pub const MAX_BALL_SIZE: i32 = 120;
pub const DOCKED_BALL_SCALE: f32 = 0.62;
pub const BALL_SNAP_DISTANCE: i32 = 28;
pub const BALL_PANEL_WIDTH: f32 = 276.0;
pub const BALL_PANEL_GAP: f32 = 12.0;
pub const EXPANDED_BALL_WIDTH: f32 = 380.0;
pub const EXPANDED_BALL_HEIGHT: f32 = 320.0;
pub const MAX_SCREENSHOTS_PER_TASK: usize = 12;
pub const MAX_SCREENSHOT_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_TASK_TITLE_CHARS: usize = 200;
pub const MAX_TASK_CLIENT_CHARS: usize = 160;
pub const MAX_TASK_CONTENT_CHARS: usize = 20_000;
pub const MAX_TASK_NOTES_CHARS: usize = 10_000;
pub const MAX_SEARCH_QUERY_CHARS: usize = 100;
pub const AI_TIMEOUT_SECS: u64 = 45;
pub const AI_MAX_TASKS: usize = 8;
pub const UNASSIGNED_PROJECT_FILTER: &str = "__unassigned__";
pub const DEFAULT_PROJECT_COLOR: &str = "#0d9488";
pub const PROJECT_COLORS: [&str; 8] = [
    "#0d9488", "#2563eb", "#7c3aed", "#db2777", "#d97706", "#16a34a", "#dc2626", "#64748b",
];
pub const OPENCODE_GO_BASE_URL: &str = "https://opencode.ai/inference/go/openai/v1";
pub const OPENCODE_GO_MODEL: &str = "deepseek-v4.1-flash";
pub const RELEASES_API: &str =
    "https://api.github.com/repos/ErikeYJ/TaskMind-RS/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/ErikeYJ/TaskMind-RS/releases/latest";
pub const UNDO_TIMEOUT_MS: u64 = 10_000;
