#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod add_task;
mod ai;
mod autostart;
mod ball;
mod date_picker;
mod export_ui;
mod media;
mod screenshots;
mod settings_ui;
mod theme;
mod ui;
mod updater;
pub(crate) mod ui_kit;
mod weekly_ui;

use std::sync::{Arc, Mutex};

use eframe::egui::{self, ViewportBuilder, ViewportCommand};
use tauri_winrt_notification::{Duration as ToastDuration, Toast};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub(crate) use ball::BallState;
use ui::MainUi;

pub(crate) fn app_icon() -> egui::IconData {
    const ICON_BYTES: &[u8] = include_bytes!("../../../resources/icon.png");
    match image::load_from_memory(ICON_BYTES) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = (rgba.width(), rgba.height());
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: Vec::new(),
            width: 0,
            height: 0,
        },
    }
}

// ---------------- 托盘 / 通知 → 主线程的指令 ----------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    OpenMain,
    OpenTask(String),
    OpenAddTask,
    OpenSettings,
    ToggleBall,
    HideBall,
    ToggleAutostart,
    Quit,
}

#[derive(Default)]
pub(crate) struct Shared {
    actions: Mutex<Vec<Action>>,
}

impl Shared {
    pub(crate) fn push(&self, action: Action) {
        if let Ok(mut queue) = self.actions.lock() {
            queue.push(action);
        }
    }
}

fn main() -> Result<(), eframe::Error> {
    #[cfg(all(windows, not(test)))]
    let single_instance = acquire_single_instance();
    #[cfg(all(windows, not(test)))]
    if single_instance.is_none() {
        return Ok(());
    }
    let start_hidden = std::env::args().any(|arg| arg == "--hidden");
    let data_dir = ui::resolve_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let loaded_settings = taskmind_core::settings::Settings::load(&data_dir).ok();
    let window_settings = loaded_settings
        .as_ref()
        .map(|settings| settings.public().window);
    let mut viewport = ViewportBuilder::default()
        .with_inner_size([1200.0, 800.0])
        .with_min_inner_size([980.0, 640.0])
        .with_title("TaskMind")
        .with_drag_and_drop(true)
        .with_visible(!start_hidden)
        // glow 渲染器以 root viewport 的 transparent 作为透明能力开关；
        // 不开的话浮球 viewport 无法透明合成。
        .with_transparent(true)
        .with_icon(app_icon());
    if let Some(window) = window_settings {
        if window.width >= 800 && window.height >= 600 {
            viewport = viewport.with_inner_size([window.width as f32, window.height as f32]);
        }
        if let (Some(x), Some(y)) = (window.x, window.y) {
            viewport = viewport.with_position([x as f32, y as f32]);
        }
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native(
        "TaskMind",
        options,
        Box::new(move |cc| Ok(Box::new(TaskMindApp::new(cc, start_hidden)))),
    );
    #[cfg(all(windows, not(test)))]
    {
        let _ = single_instance;
    }
    result
}

#[cfg(all(windows, not(test)))]
fn acquire_single_instance() -> Option<isize> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };
    let name: Vec<u16> = "Local\\TaskMind.SingleInstance\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Some(0);
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = "TaskMind\0".encode_utf16().collect();
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
        }
        return None;
    }
    Some(handle as isize)
}

struct TaskMindApp {
    main_ui: MainUi,
    ball: Arc<Mutex<BallState>>,
    #[allow(dead_code)]
    tray: Option<TrayIcon>,
    shared: Arc<Shared>,
    allow_close: bool,
    main_hidden: bool,
    hide_grace_frames: u8,
    main_dark_applied: Option<bool>,
    ball_window_styled: bool,
    window_icons_applied: bool,
}

impl TaskMindApp {
    fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool) -> Self {
        ui::install_style(&cc.egui_ctx);

        let shared = Arc::new(Shared::default());
        let ball = Arc::new(Mutex::new(BallState::default()));
        let tray = match build_tray() {
            Ok(tray) => {
                spawn_tray_listeners(cc.egui_ctx.clone(), shared.clone());
                Some(tray)
            }
            Err(error) => {
                eprintln!("托盘创建失败：{error}");
                None
            }
        };

        let main_ui = MainUi::new(shared.clone(), ball.clone());
        if start_hidden {
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        Self {
            main_ui,
            ball,
            tray,
            shared,
            allow_close: false,
            main_hidden: start_hidden,
            hide_grace_frames: if start_hidden { 4 } else { 0 },
            main_dark_applied: None,
            ball_window_styled: false,
            window_icons_applied: false,
        }
    }

    fn show_main(&mut self, ctx: &egui::Context) {
        self.main_hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_main(&mut self, ctx: &egui::Context) {
        self.main_hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
    }
}

/// 注册内置的「温润纸感」字体系统：
/// - Noto Sans SC Regular / Medium / SemiBold：正文与控件
/// - Noto Serif SC SemiBold：页面标题、弹窗标题与品牌字标
/// - IBM Plex Mono：日期、时间与计数等数字信息
/// - Phosphor Regular / Fill：全应用统一线性图标
/// - 系统微软雅黑仅作为缺字的最后兜底，不再作为主字体
pub(crate) fn setup_cjk_fonts(ctx: &egui::Context) {
    const SANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Regular.ttf");
    const SANS_MEDIUM: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Medium.ttf");
    const SANS_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-SemiBold.ttf");
    const SERIF_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/NotoSerifSC-SemiBold.ttf");
    const PLEX_MONO: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");

    fn load_system_fallback() -> Option<egui::FontData> {
        const CANDIDATES: [(&str, u32); 3] = [
            ("C:/Windows/Fonts/msyh.ttc", 1),
            ("C:/Windows/Fonts/Deng.ttf", 0),
            ("C:/Windows/Fonts/simhei.ttf", 0),
        ];
        CANDIDATES.iter().find_map(|(path, index)| {
            let bytes = std::fs::read(path).ok()?;
            let mut font = egui::FontData::from_owned(bytes);
            font.index = *index;
            Some(font)
        })
    }
    static SYSTEM_FALLBACK: std::sync::OnceLock<Option<egui::FontData>> =
        std::sync::OnceLock::new();
    let fallback = SYSTEM_FALLBACK.get_or_init(load_system_fallback).clone();

    let mut fonts = egui::FontDefinitions::default();
    let default_prop = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let default_mono = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    fonts.font_data.insert(
        "tm_sans_regular".to_owned(),
        egui::FontData::from_static(SANS_REGULAR).into(),
    );
    fonts.font_data.insert(
        "tm_sans_medium".to_owned(),
        egui::FontData::from_static(SANS_MEDIUM).into(),
    );
    fonts.font_data.insert(
        "tm_sans_semibold".to_owned(),
        egui::FontData::from_static(SANS_SEMIBOLD).into(),
    );
    fonts.font_data.insert(
        "tm_serif_semibold".to_owned(),
        egui::FontData::from_static(SERIF_SEMIBOLD).into(),
    );
    fonts.font_data.insert(
        "tm_mono".to_owned(),
        egui::FontData::from_static(PLEX_MONO).into(),
    );
    fonts.font_data.insert(
        "tm_icons".to_owned(),
        egui_phosphor::Variant::Regular.font_data().into(),
    );
    fonts.font_data.insert(
        "tm_icons_fill".to_owned(),
        egui_phosphor::Variant::Fill.font_data().into(),
    );
    let fb = fallback.as_ref().map(|_| "tm_sys_fallback");
    if let Some(fallback) = fallback {
        fonts.font_data.insert("tm_sys_fallback".to_owned(), fallback.into());
    }

    fn make_family(leading: &[&str], fallback: Option<&str>, tail: &[String]) -> Vec<String> {
        let mut keys: Vec<String> = leading.iter().map(|name| (*name).to_owned()).collect();
        if let Some(fallback) = fallback {
            keys.push(fallback.to_owned());
        }
        keys.extend(tail.iter().cloned());
        keys
    }

    fonts.families.insert(
        egui::FontFamily::Proportional,
        make_family(&["tm_sans_regular"], fb, &default_prop),
    );
    fonts.families.insert(
        egui::FontFamily::Name("medium".into()),
        make_family(
            &["tm_sans_medium", "tm_sans_regular"],
            fb,
            &default_prop,
        ),
    );
    fonts.families.insert(
        egui::FontFamily::Name("bold".into()),
        make_family(
            &["tm_sans_semibold", "tm_sans_medium", "tm_sans_regular"],
            fb,
            &default_prop,
        ),
    );
    fonts.families.insert(
        egui::FontFamily::Name("display".into()),
        make_family(
            &[
                "tm_serif_semibold",
                "tm_sans_semibold",
                "tm_sans_regular",
            ],
            fb,
            &default_prop,
        ),
    );
    fonts.families.insert(
        egui::FontFamily::Monospace,
        make_family(&["tm_mono", "tm_sans_regular"], fb, &default_mono),
    );
    fonts
        .families
        .insert(egui::FontFamily::Name("icons".into()), vec!["tm_icons".into()]);
    fonts.families.insert(
        egui::FontFamily::Name("icons_fill".into()),
        vec!["tm_icons_fill".into()],
    );
    ctx.set_fonts(fonts);
}

// ---------------- 托盘 ----------------

fn build_tray() -> Result<TrayIcon, String> {
    fn icon_from_png() -> Result<tray_icon::Icon, String> {
        let bytes = include_bytes!("../../../resources/tray.png");
        let image = image::load_from_memory(bytes)
            .map_err(|e| format!("托盘图标解码失败：{e}"))?
            .to_rgba8();
        let (width, height) = image.dimensions();
        tray_icon::Icon::from_rgba(image.into_raw(), width, height)
            .map_err(|e| format!("托盘图标创建失败：{e}"))
    }
    #[cfg(windows)]
    let icon = tray_icon::Icon::from_resource(1, None).or_else(|_| icon_from_png())?;
    #[cfg(not(windows))]
    let icon = icon_from_png()?;

    let menu = Menu::new();
    let open = MenuItem::with_id("open", "打开 TaskMind", true, None);
    let add = MenuItem::with_id("add", "添加任务", true, None);
    let settings = MenuItem::with_id("settings", "设置", true, None);
    let toggle_ball = MenuItem::with_id("toggle_ball", "显示/隐藏浮球", true, None);
    let toggle_autostart = MenuItem::with_id("toggle_autostart", "切换开机自启", true, None);
    let quit = MenuItem::with_id("quit", "退出 TaskMind", true, None);
    menu.append_items(&[
        &open,
        &add,
        &settings,
        &toggle_ball,
        &toggle_autostart,
        &quit,
    ])
    .map_err(|e| format!("托盘菜单创建失败：{e}"))?;

    TrayIconBuilder::new()
        .with_id("taskmind-tray")
        .with_menu(Box::new(menu))
        .with_tooltip("TaskMind")
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| format!("托盘图标创建失败：{e}"))
}

fn spawn_tray_listeners(ctx: egui::Context, shared: Arc<Shared>) {
    let click_ctx = ctx.clone();
    let click_shared = shared.clone();
    std::thread::spawn(move || {
        while let Ok(event) = TrayIconEvent::receiver().recv() {
            let opened = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if opened {
                click_shared.push(Action::OpenMain);
                click_ctx.request_repaint();
            }
        }
    });

    let menu_ctx = ctx;
    let menu_shared = shared;
    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            let action = match event.id.0.as_str() {
                "open" => Some(Action::OpenMain),
                "add" => Some(Action::OpenAddTask),
                "settings" => Some(Action::OpenSettings),
                "toggle_ball" => Some(Action::ToggleBall),
                "toggle_autostart" => Some(Action::ToggleAutostart),
                "quit" => Some(Action::Quit),
                _ => None,
            };
            if let Some(action) = action {
                menu_shared.push(action);
                menu_ctx.request_repaint();
            }
        }
    });
}

// ---------------- 通知（M0 验证保留；M4 接入提醒） ----------------

pub(crate) fn send_reminder_notification(
    ctx: egui::Context,
    shared: Arc<Shared>,
    title: String,
    body: String,
    task_id: Option<String>,
) {
    let activated_ctx = ctx.clone();
    let activated_shared = shared;
    let click_task = task_id.clone();
    let toast = Toast::new(Toast::POWERSHELL_APP_ID)
        .title(&title)
        .text1(&body)
        .duration(ToastDuration::Short)
        .on_activated(move |_| {
            match &click_task {
                Some(id) => activated_shared.push(Action::OpenTask(id.clone())),
                None => activated_shared.push(Action::OpenMain),
            }
            activated_ctx.request_repaint();
            Ok(())
        });
    let _ = toast.show();
    ctx.request_repaint();
}

// ---------------- 窗口图标（使用嵌入的多尺寸 ICO） ----------------

#[cfg(windows)]
fn find_main_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let title: Vec<u16> = "TaskMind\0".encode_utf16().collect();
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid == std::process::id()).then_some(hwnd)
}

#[cfg(windows)]
fn apply_embedded_window_icons(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, LoadImageW, SendMessageW, SetWindowPos, ICON_BIG, ICON_SMALL,
        IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_SETICON,
    };
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let load = |metric_x: i32, metric_y: i32| {
            let cx = GetSystemMetrics(metric_x).max(16);
            let cy = GetSystemMetrics(metric_y).max(16);
            LoadImageW(
                instance,
                1usize as *const u16,
                IMAGE_ICON,
                cx,
                cy,
                LR_DEFAULTCOLOR,
            )
        };
        let small = load(SM_CXSMICON, SM_CYSMICON);
        let big = load(SM_CXICON, SM_CYICON);
        if !small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
        }
        if !big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
        }
        if !small.is_null() || !big.is_null() {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[cfg(windows)]
fn is_window_visible(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    unsafe { IsWindowVisible(hwnd) != 0 }
}

#[cfg(windows)]
fn apply_main_window_dark_mode(hwnd: windows_sys::Win32::Foundation::HWND, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };
    let value: i32 = if dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &value as *const _ as _,
            4,
        );
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

// ---------------- 透明置顶浮球（窗口样式） ----------------

#[cfg(windows)]
pub(crate) fn find_ball_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let title: Vec<u16> = format!("{} ", ball::BALL_WINDOW_TITLE)
        .encode_utf16()
        .collect();
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid == std::process::id()).then_some(hwnd)
}

#[cfg(windows)]
fn style_ball_window(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, IsWindowVisible, SetWindowLongW, SetWindowPos, ShowWindow, GWL_STYLE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
        SW_SHOWNOACTIVATE, WS_BORDER, WS_CAPTION, WS_POPUP, WS_SYSMENU,
    };
    unsafe {
        let backdrop_none: i32 = 1; // DWMSBT_NONE
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &backdrop_none as *const _ as _,
            4,
        );
        let corner_none: i32 = 1; // DWMWCP_DONOTROUND
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_none as *const _ as _,
            4,
        );
        let border_none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            &border_none as *const _ as _,
            4,
        );
        let nc_disabled: i32 = DWMNCRP_DISABLED;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY as u32,
            &nc_disabled as *const _ as _,
            4,
        );

        let was_visible = IsWindowVisible(hwnd) != 0;
        if was_visible {
            ShowWindow(hwnd, SW_HIDE);
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let new_style = (style
            & !(WS_CAPTION
                | WS_BORDER
                | WS_SYSMENU
                | 0x0004_0000
                | 0x0001_0000
                | 0x0002_0000))
            | WS_POPUP;
        SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        if was_visible {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

// ---------------- eframe App ----------------

impl eframe::App for TaskMindApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.main_hidden && self.hide_grace_frames > 0 {
            // eframe 首帧 post_rendering 会无条件把根窗口设为可见，
            // 隐藏启动时在最初几帧持续压回隐藏状态。
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            self.hide_grace_frames -= 1;
            ctx.request_repaint();
        }
        #[cfg(windows)]
        if let Some(hwnd) = find_main_window() {
            if !self.window_icons_applied {
                apply_embedded_window_icons(hwnd);
                self.window_icons_applied = true;
            }
            if is_window_visible(hwnd) {
                let want_dark = theme::dark();
                if self.main_dark_applied != Some(want_dark) {
                    apply_main_window_dark_mode(hwnd, want_dark);
                    self.main_dark_applied = Some(want_dark);
                }
            } else {
                // 窗口尚不可见时设置 DWM 深色属性可能被系统忽略，可见后再应用。
                self.main_dark_applied = None;
                if !self.main_hidden {
                    ctx.request_repaint();
                }
            }
        } else {
            ctx.request_repaint();
        }
        if !self.main_hidden {
            self.main_ui.observe_window_state(ctx);
        }
        self.main_ui.tick_reminders(ctx);
        let actions: Vec<Action> = self
            .shared
            .actions
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        for action in actions {
            match action {
                Action::OpenMain => self.show_main(ctx),
                Action::OpenTask(task_id) => {
                    self.show_main(ctx);
                    self.main_ui.open_task_external(&task_id);
                    ctx.request_repaint();
                }
                Action::OpenAddTask => {
                    self.show_main(ctx);
                    self.main_ui.open_add_task();
                    ctx.request_repaint();
                }
                Action::OpenSettings => {
                    self.show_main(ctx);
                    self.main_ui.open_settings();
                    ctx.request_repaint();
                }
                Action::ToggleBall => {
                    let new_visible = self
                        .ball
                        .lock()
                        .map(|ball| !ball.visible)
                        .unwrap_or(false);
                    self.main_ui.set_ball_visible(new_visible);
                    ctx.request_repaint();
                }
                Action::HideBall => {
                    self.main_ui.set_ball_visible(false);
                    ctx.request_repaint();
                }
                Action::ToggleAutostart => {
                    match self.main_ui.toggle_autostart() {
                        Ok(enabled) => self.main_ui.push_toast(
                            if enabled {
                                "已开启开机自启".to_string()
                            } else {
                                "已关闭开机自启".to_string()
                            },
                            false,
                        ),
                        Err(error) => self.main_ui.push_toast(error, true),
                    }
                    ctx.request_repaint();
                }
                Action::Quit => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_main(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.main_hidden {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }

        let ball_visible = self
            .ball
            .lock()
            .map(|state| state.visible)
            .unwrap_or(false);
        if ball_visible {
            ball::show_floating_ball(&ctx, self.ball.clone(), self.shared.clone());
            #[cfg(windows)]
            if !self.ball_window_styled {
                if let Some(hwnd) = find_ball_window() {
                    style_ball_window(hwnd);
                    apply_embedded_window_icons(hwnd);
                    self.ball_window_styled = true;
                } else {
                    ctx.request_repaint();
                }
            }
        } else {
            self.ball_window_styled = false;
        }

        self.main_ui.show(ui);
        if self.main_ui.take_hide_request() {
            self.hide_main(&ctx);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 浮球 viewport 依赖透明清屏；主窗口由 CentralPanel 铺满不透明背景。
        [0.0, 0.0, 0.0, 0.0]
    }
}


#[cfg(test)]
mod tests {
    #[test]
    fn icon_assets_include_crisp_multi_size_frames() {
        let png = image::load_from_memory(include_bytes!("../../../resources/icon.png"))
            .expect("decode icon.png");
        assert_eq!((png.width(), png.height()), (256, 256));
        let tray = image::load_from_memory(include_bytes!("../../../resources/tray.png"))
            .expect("decode tray.png");
        assert_eq!((tray.width(), tray.height()), (32, 32));

        let ico = include_bytes!("../../../resources/icon.ico");
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert!(count >= 9, "expected multi-size ICO, got {count} frames");
        let mut sizes = Vec::new();
        let mut png_frame = false;
        for index in 0..count {
            let entry = 6 + index * 16;
            let width = ico[entry] as usize;
            let height = ico[entry + 1] as usize;
            let width = if width == 0 { 256 } else { width };
            let height = if height == 0 { 256 } else { height };
            assert_eq!(width, height);
            let bytes = u32::from_le_bytes([
                ico[entry + 8],
                ico[entry + 9],
                ico[entry + 10],
                ico[entry + 11],
            ]) as usize;
            let offset = u32::from_le_bytes([
                ico[entry + 12],
                ico[entry + 13],
                ico[entry + 14],
                ico[entry + 15],
            ]) as usize;
            assert!(bytes > 0);
            assert!(offset + bytes <= ico.len());
            if width == 256 {
                png_frame = &ico[offset..offset + 4] == b"\x89PNG";
            }
            sizes.push(width);
        }
        for required in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            assert!(
                sizes.contains(&required),
                "icon.ico missing {required}px frame; sizes={sizes:?}"
            );
        }
        assert!(png_frame, "256px ICO frame should be stored as PNG");
    }

    #[test]
    fn installer_refreshes_shortcuts_and_shell_icon_cache() {
        let nsi = include_str!("../../../packaging/installer.nsi");
        assert!(nsi.contains("SHChangeNotify"));
        assert!(nsi.contains("0x08000000"), "missing SHCNE_ASSOCCHANGED");
        assert!(nsi.contains("0x00002000"), "missing SHCNE_UPDATEITEM");
        assert!(nsi.contains("Delete \"$DESKTOP\\${INSTALL_NAME}.lnk\""));
        assert!(nsi.contains(
            "CreateShortcut \"$DESKTOP\\${INSTALL_NAME}.lnk\" \"$INSTDIR\\${APP_EXE}\" \"\" \"$INSTDIR\\${APP_EXE}\" 0"
        ));
        assert!(nsi.contains(
            "CreateShortcut \"$SMPROGRAMS\\${INSTALL_NAME}\\${INSTALL_NAME}.lnk\" \"$INSTDIR\\${APP_EXE}\" \"\" \"$INSTDIR\\${APP_EXE}\" 0"
        ));
    }
}
