use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, FontId, PointerButton, Pos2, Rect, Shape, Stroke,
    StrokeKind, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};
use eframe::egui::epaint::{CubicBezierShape, Shadow};
use taskmind_core::constants::{
    BALL_PANEL_GAP, BALL_PANEL_WIDTH, BALL_SNAP_DISTANCE, DEFAULT_BALL_SIZE, DOCKED_BALL_SCALE,
    EXPANDED_BALL_HEIGHT, EXPANDED_BALL_WIDTH, MAX_BALL_SIZE, MIN_BALL_SIZE,
};
use taskmind_core::date::{format_due_label, now_local, DueTone};
use taskmind_core::models::{BallTopTask, TaskStatus};
use taskmind_core::settings::{BallDockEdge, BallSettings};

use crate::theme;
use crate::{Action, Shared};

pub(crate) const BALL_WINDOW_TITLE: &str = "TaskMind 浮球";
pub(crate) const HOVER_EXPAND_MS: u64 = 280;
pub(crate) const HOVER_COLLAPSE_MS: u64 = 260;
pub(crate) const DRAG_THRESHOLD_PX: f64 = 4.0;
pub(crate) const DRAG_SAFETY_MS: u64 = 15_000;

// ---------------- 屏幕/显示器抽象 ----------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BallArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BallArea {
    #[cfg(test)]
    fn distance_sq(&self, point: BallPoint) -> f64 {
        let dx = if point.x < self.x {
            self.x - point.x
        } else if point.x > self.x + self.width {
            point.x - (self.x + self.width)
        } else {
            0.0
        };
        let dy = if point.y < self.y {
            self.y - point.y
        } else if point.y > self.y + self.height {
            point.y - (self.y + self.height)
        } else {
            0.0
        };
        dx * dx + dy * dy
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BallPoint {
    pub x: f64,
    pub y: f64,
}

pub(crate) trait ScreenInfo {
    fn primary_work_area(&self) -> BallArea;
    fn work_area_at(&self, point: BallPoint) -> BallArea;
    fn cursor(&self) -> BallPoint;
    fn left_button_down(&self) -> bool;
}

#[cfg(windows)]
struct NativeScreen {
    scale: f64,
}

#[cfg(windows)]
impl NativeScreen {
    fn new(scale: f32) -> Self {
        Self {
            scale: if scale > 0.0 { scale as f64 } else { 1.0 },
        }
    }

    fn work_area_at_physical(&self, px: i32, py: i32) -> Option<BallArea> {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        let point = POINT { x: px, y: py };
        let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
        if monitor.is_null() {
            return None;
        }
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let rect = info.rcWork;
        let scale = self.scale;
        Some(BallArea {
            x: rect.left as f64 / scale,
            y: rect.top as f64 / scale,
            width: (rect.right - rect.left) as f64 / scale,
            height: (rect.bottom - rect.top) as f64 / scale,
        })
    }
}

#[cfg(windows)]
impl ScreenInfo for NativeScreen {
    fn primary_work_area(&self) -> BallArea {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
        };
        let point = POINT { x: 0, y: 0 };
        let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY) };
        if !monitor.is_null() {
            let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                let rect = info.rcWork;
                let scale = self.scale;
                return BallArea {
                    x: rect.left as f64 / scale,
                    y: rect.top as f64 / scale,
                    width: (rect.right - rect.left) as f64 / scale,
                    height: (rect.bottom - rect.top) as f64 / scale,
                };
            }
        }
        BallArea {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        }
    }

    fn work_area_at(&self, point: BallPoint) -> BallArea {
        let px = js_round(point.x * self.scale) as i32;
        let py = js_round(point.y * self.scale) as i32;
        self.work_area_at_physical(px, py)
            .unwrap_or_else(|| self.primary_work_area())
    }

    fn cursor(&self) -> BallPoint {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut point = POINT { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut point) } != 0 {
            BallPoint {
                x: point.x as f64 / self.scale,
                y: point.y as f64 / self.scale,
            }
        } else {
            BallPoint { x: 0.0, y: 0.0 }
        }
    }

    fn left_button_down(&self) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        let state = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) };
        (state as u16 & 0x8000) != 0
    }
}

#[cfg(not(windows))]
struct FallbackScreen {
    area: BallArea,
}

#[cfg(not(windows))]
impl ScreenInfo for FallbackScreen {
    fn primary_work_area(&self) -> BallArea {
        self.area
    }

    fn work_area_at(&self, _point: BallPoint) -> BallArea {
        self.area
    }

    fn cursor(&self) -> BallPoint {
        BallPoint { x: 0.0, y: 0.0 }
    }

    fn left_button_down(&self) -> bool {
        false
    }
}

pub(crate) fn screen_for_ctx(ctx: &Context) -> Box<dyn ScreenInfo> {
    #[cfg(windows)]
    {
        Box::new(NativeScreen::new(ctx.pixels_per_point()))
    }
    #[cfg(not(windows))]
    {
        let monitor = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0));
        Box::new(FallbackScreen {
            area: BallArea {
                x: 0.0,
                y: 0.0,
                width: monitor.x as f64,
                height: monitor.y as f64,
            },
        })
    }
}

// ---------------- 几何纯函数（对齐旧版 ballWindow.ts） ----------------

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn clamp_f(value: f64, min: f64, max: f64) -> f64 {
    value.min(max).max(min)
}

pub(crate) fn clamp_setting_size(size: i64) -> i64 {
    size.clamp(MIN_BALL_SIZE as i64, MAX_BALL_SIZE as i64)
}

pub(crate) fn normal_ball_size(setting_size: i64) -> f64 {
    let value = if setting_size == 0 {
        DEFAULT_BALL_SIZE as i64
    } else {
        setting_size
    };
    clamp_setting_size(value) as f64
}

pub(crate) fn docked_ball_size(setting_size: i64) -> f64 {
    (normal_ball_size(setting_size) * DOCKED_BALL_SCALE as f64)
        .round()
        .max(44.0)
}

pub(crate) fn current_ball_size(setting_size: i64, dock: BallDockEdge) -> f64 {
    if dock == BallDockEdge::None {
        normal_ball_size(setting_size)
    } else {
        docked_ball_size(setting_size)
    }
}

pub(crate) fn expanded_ball_width(size: f64) -> f64 {
    (EXPANDED_BALL_WIDTH as f64)
        .max(BALL_PANEL_WIDTH as f64 + BALL_PANEL_GAP as f64 + size + 16.0)
}

pub(crate) fn default_ball_position(screen: &dyn ScreenInfo, size: f64) -> BallPoint {
    let area = screen.primary_work_area();
    BallPoint {
        x: area.x + area.width - size - 28.0,
        y: area.y + js_round(area.height * 0.45),
    }
}

pub(crate) fn clamp_position(
    screen: &dyn ScreenInfo,
    x: f64,
    y: f64,
    size: f64,
) -> BallPoint {
    let probe = BallPoint {
        x: js_round(x + size / 2.0),
        y: js_round(y + size / 2.0),
    };
    let area = screen.work_area_at(probe);
    BallPoint {
        x: js_round(clamp_f(
            x,
            area.x,
            area.x + (area.width - size).max(0.0),
        )),
        y: js_round(clamp_f(
            y,
            area.y,
            area.y + (area.height - size).max(0.0),
        )),
    }
}

pub(crate) fn snap_to_dock(
    screen: &dyn ScreenInfo,
    edge: BallDockEdge,
    x: f64,
    y: f64,
    size: f64,
) -> BallPoint {
    if edge == BallDockEdge::None {
        return clamp_position(screen, x, y, size);
    }
    let area = screen.work_area_at(BallPoint {
        x: js_round(x + size / 2.0),
        y: js_round(y + size / 2.0),
    });
    let mut next_x = x;
    let mut next_y = y;
    match edge {
        BallDockEdge::Left => next_x = area.x,
        BallDockEdge::Right => next_x = area.x + area.width - size,
        BallDockEdge::Top => next_y = area.y,
        BallDockEdge::Bottom => next_y = area.y + area.height - size,
        BallDockEdge::None => {}
    }
    BallPoint {
        x: js_round(clamp_f(
            next_x,
            area.x,
            area.x + (area.width - size).max(0.0),
        )),
        y: js_round(clamp_f(
            next_y,
            area.y,
            area.y + (area.height - size).max(0.0),
        )),
    }
}

pub(crate) fn nearest_edge(area: BallArea, point: BallPoint) -> (BallDockEdge, f64) {
    let candidates = [
        (BallDockEdge::Left, (point.x - area.x).abs()),
        (BallDockEdge::Right, (area.x + area.width - point.x).abs()),
        (BallDockEdge::Top, (point.y - area.y).abs()),
        (BallDockEdge::Bottom, (area.y + area.height - point.y).abs()),
    ];
    let mut best = candidates[0];
    for candidate in candidates.iter().skip(1) {
        if candidate.1 < best.1 {
            best = *candidate;
        }
    }
    best
}

pub(crate) fn find_dock_edge(
    screen: &dyn ScreenInfo,
    cursor: BallPoint,
    x: f64,
    y: f64,
    size: f64,
) -> BallDockEdge {
    let snap_distance = BALL_SNAP_DISTANCE as f64;
    let cursor_area = screen.work_area_at(cursor);
    let (cursor_edge, cursor_distance) = nearest_edge(cursor_area, cursor);
    if cursor_distance <= snap_distance {
        return cursor_edge;
    }
    let center = BallPoint {
        x: js_round(x + size / 2.0),
        y: js_round(y + size / 2.0),
    };
    let area = screen.work_area_at(center);
    let candidates = [
        (BallDockEdge::Left, (x - area.x).abs()),
        (BallDockEdge::Right, (area.x + area.width - (x + size)).abs()),
        (BallDockEdge::Top, (y - area.y).abs()),
        (BallDockEdge::Bottom, (area.y + area.height - (y + size)).abs()),
    ];
    let mut best = candidates[0];
    for candidate in candidates.iter().skip(1) {
        if candidate.1 < best.1 {
            best = *candidate;
        }
    }
    if best.1 <= snap_distance {
        best.0
    } else {
        BallDockEdge::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpandedBounds {
    pub x: i64,
    pub y: i64,
    pub width: f64,
    pub height: f64,
    pub ball_x: f32,
    pub ball_y: f32,
}

pub(crate) fn expanded_bounds(
    screen: &dyn ScreenInfo,
    x: f64,
    y: f64,
    size: f64,
) -> ExpandedBounds {
    let area = screen.work_area_at(BallPoint {
        x: js_round(x + size / 2.0),
        y: js_round(y + size / 2.0),
    });
    let width = expanded_ball_width(size);
    let right_space = area.x + area.width - (x + size);
    let left_space = x - area.x;
    let panel_space = BALL_PANEL_WIDTH as f64 + BALL_PANEL_GAP as f64;
    let x2 = if right_space >= panel_space {
        x
    } else if left_space >= panel_space {
        x - (width - size)
    } else if right_space >= left_space {
        x
    } else {
        x - (width - size)
    };
    let y2 = y
        .max(area.y)
        .min(area.y + (area.height - EXPANDED_BALL_HEIGHT as f64).max(0.0));
    let rounded_x = js_round(x2);
    let rounded_y = js_round(y2);
    ExpandedBounds {
        x: rounded_x as i64,
        y: rounded_y as i64,
        width,
        height: EXPANDED_BALL_HEIGHT as f64,
        ball_x: (x - rounded_x) as f32,
        ball_y: (y - rounded_y) as f32,
    }
}

pub(crate) fn panel_height_formula(task_count: usize) -> f32 {
    (64 + task_count.max(1) * 70).min(286) as f32
}

pub(crate) fn panel_top(
    window_height: f32,
    ball_y: f32,
    task_count: usize,
) -> f32 {
    let formula = panel_height_formula(task_count);
    (ball_y - 24.0)
        .max(8.0)
        .min((window_height - formula - 8.0).max(8.0))
}

pub(crate) fn panel_left(
    window_width: f32,
    ball_x: f32,
    ball_size: f32,
) -> f32 {
    let panel_width = BALL_PANEL_WIDTH;
    let space_right = window_width - (ball_x + ball_size);
    let space_left = ball_x;
    if space_right >= panel_width + BALL_PANEL_GAP || space_right >= space_left {
        (ball_x + ball_size + BALL_PANEL_GAP).min(window_width - panel_width - 8.0)
    } else {
        (ball_x - panel_width - BALL_PANEL_GAP).max(8.0)
    }
}

pub(crate) fn ball_inner_size(ball_size: f32, docked: bool) -> f32 {
    if docked {
        (ball_size - 6.0).max(40.0)
    } else {
        (ball_size - 16.0).max(40.0)
    }
}

pub(crate) fn ball_icon_size(inner_size: f32) -> f32 {
    (inner_size * 0.36).round().max(16.0)
}

// ---------------- 右键菜单 ----------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BallCommand {
    OpenMain,
    AddTask,
    Settings,
    HideBall,
    Quit,
}

impl BallCommand {
    pub(crate) fn from_menu_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(Self::OpenMain),
            2 => Some(Self::AddTask),
            3 => Some(Self::Settings),
            4 => Some(Self::HideBall),
            5 => Some(Self::Quit),
            _ => None,
        }
    }

    pub(crate) fn menu_id(self) -> i32 {
        match self {
            Self::OpenMain => 1,
            Self::AddTask => 2,
            Self::Settings => 3,
            Self::HideBall => 4,
            Self::Quit => 5,
        }
    }

    pub(crate) fn action(self) -> Action {
        match self {
            Self::OpenMain => Action::OpenMain,
            Self::AddTask => Action::OpenAddTask,
            Self::Settings => Action::OpenSettings,
            Self::HideBall => Action::HideBall,
            Self::Quit => Action::Quit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BallMenuEntry {
    Item(BallCommand, &'static str),
    Separator,
}

pub(crate) const BALL_CONTEXT_MENU: &[BallMenuEntry] = &[
    BallMenuEntry::Item(BallCommand::OpenMain, "打开主界面"),
    BallMenuEntry::Item(BallCommand::AddTask, "添加任务"),
    BallMenuEntry::Item(BallCommand::Settings, "设置"),
    BallMenuEntry::Separator,
    BallMenuEntry::Item(BallCommand::HideBall, "隐藏浮球"),
    BallMenuEntry::Separator,
    BallMenuEntry::Item(BallCommand::Quit, "退出 TaskMind"),
];

#[cfg(windows)]
fn show_context_menu() -> Option<BallCommand> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
        TrackPopupMenu, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        WM_NULL,
    };
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for entry in BALL_CONTEXT_MENU {
            match entry {
                BallMenuEntry::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                BallMenuEntry::Item(command, label) => {
                    let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                    AppendMenuW(menu, MF_STRING, command.menu_id() as usize, wide.as_ptr());
                }
            }
        }
        let hwnd: windows_sys::Win32::Foundation::HWND =
            crate::find_ball_window().unwrap_or(std::ptr::null_mut());
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        if !hwnd.is_null() {
            SetForegroundWindow(hwnd);
        }
        let result = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        if !hwnd.is_null() {
            PostMessageW(hwnd, WM_NULL, 0, 0);
        }
        DestroyMenu(menu);
        if result == 0 {
            None
        } else {
            BallCommand::from_menu_id(result)
        }
    }
}

#[cfg(not(windows))]
fn show_context_menu() -> Option<BallCommand> {
    None
}

// ---------------- 状态机 ----------------

#[derive(Clone, Copy, Debug, Default)]
struct HoverTimers {
    expand_at: Option<u64>,
    collapse_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverEvent {
    Expand,
    Collapse,
}

impl HoverTimers {
    fn clear(&mut self) {
        self.expand_at = None;
        self.collapse_at = None;
    }

    fn on_enter(&mut self, expanded: bool, dragging: bool, now_ms: u64) {
        if expanded || dragging {
            return;
        }
        self.clear();
        self.expand_at = Some(now_ms + HOVER_EXPAND_MS);
    }

    fn on_leave(&mut self, expanded: bool, now_ms: u64) {
        self.expand_at = None;
        if !expanded {
            return;
        }
        self.collapse_at = Some(now_ms + HOVER_COLLAPSE_MS);
    }

    fn poll(&mut self, now_ms: u64) -> Option<HoverEvent> {
        if let Some(deadline) = self.collapse_at {
            if now_ms >= deadline {
                self.clear();
                return Some(HoverEvent::Collapse);
            }
        }
        if let Some(deadline) = self.expand_at {
            if now_ms >= deadline {
                self.clear();
                return Some(HoverEvent::Expand);
            }
        }
        None
    }

    fn next_deadline(&self) -> Option<u64> {
        match (self.expand_at, self.collapse_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Debug)]
struct DragState {
    offset_x: f64,
    offset_y: f64,
    start_cursor_x: f64,
    start_cursor_y: f64,
    moved: bool,
    was_expanded: bool,
    started_ms: u64,
}

impl DragState {
    fn expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.started_ms) >= DRAG_SAFETY_MS
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BallPersist {
    pub x: i64,
    pub y: i64,
    pub dock: BallDockEdge,
}

pub(crate) struct BallState {
    pub visible: bool,
    size_setting: i64,
    dock: BallDockEdge,
    initialized: bool,
    expanded: bool,
    collapsed_pos: (i64, i64),
    window_pos: (i64, i64),
    window_size: (f32, f32),
    ball_offset: (f32, f32),
    saved_pos: Option<(i64, i64)>,
    pending_resize: bool,
    pub(crate) top_tasks: Vec<BallTopTask>,
    persist: Option<BallPersist>,
    hover: HoverTimers,
    last_hovered: bool,
    drag: Option<DragState>,
}

impl Default for BallState {
    fn default() -> Self {
        Self {
            visible: false,
            size_setting: DEFAULT_BALL_SIZE as i64,
            dock: BallDockEdge::None,
            initialized: false,
            expanded: false,
            collapsed_pos: (0, 0),
            window_pos: (0, 0),
            window_size: (DEFAULT_BALL_SIZE as f32, DEFAULT_BALL_SIZE as f32),
            ball_offset: (0.0, 0.0),
            saved_pos: None,
            pending_resize: false,
            top_tasks: Vec::new(),
            persist: None,
            hover: HoverTimers::default(),
            last_hovered: false,
            drag: None,
        }
    }
}

impl BallState {
    pub(crate) fn apply_settings(&mut self, settings: &BallSettings) {
        let new_size = clamp_setting_size(settings.size);
        let new_dock = settings.dock;
        let size_changed = new_size != self.size_setting;
        let dock_changed = new_dock != self.dock;
        self.size_setting = new_size;
        self.dock = new_dock;

        if settings.visible != self.visible {
            if settings.visible {
                self.visible = true;
                self.initialized = false;
                self.expanded = false;
                self.drag = None;
                self.pending_resize = false;
                self.hover.clear();
                self.last_hovered = false;
                self.ball_offset = (0.0, 0.0);
                if let (Some(x), Some(y)) = (settings.x, settings.y) {
                    self.saved_pos = Some((x, y));
                }
            } else {
                self.visible = false;
                self.initialized = false;
                self.expanded = false;
                self.drag = None;
                self.pending_resize = false;
                self.hover.clear();
                self.last_hovered = false;
                let size = self.current_size() as f32;
                self.window_pos = self.collapsed_pos;
                self.window_size = (size, size);
                self.ball_offset = (0.0, 0.0);
            }
            return;
        }
        if !self.visible {
            return;
        }
        if self.initialized && (size_changed || dock_changed) {
            self.pending_resize = true;
        }
    }

    pub(crate) fn set_top_tasks(&mut self, tasks: Vec<BallTopTask>) {
        self.top_tasks = tasks;
    }

    pub(crate) fn take_persist(&mut self) -> Option<BallPersist> {
        self.persist.take()
    }

    #[cfg(test)]
    pub(crate) fn configured_size(&self) -> i64 {
        self.size_setting
    }

    pub(crate) fn current_size(&self) -> f64 {
        current_ball_size(self.size_setting, self.dock)
    }

    fn queue_persist(&mut self) {
        self.saved_pos = Some(self.window_pos);
        self.persist = Some(BallPersist {
            x: self.window_pos.0,
            y: self.window_pos.1,
            dock: self.dock,
        });
    }

    fn initialize(&mut self, screen: &dyn ScreenInfo) {
        let size = self.current_size();
        let fallback = default_ball_position(screen, size);
        let (saved_x, saved_y) = match self.saved_pos {
            Some((x, y)) => (x as f64, y as f64),
            None => (fallback.x, fallback.y),
        };
        let position = if self.dock == BallDockEdge::None {
            clamp_position(screen, saved_x, saved_y, size)
        } else {
            snap_to_dock(screen, self.dock, saved_x, saved_y, size)
        };
        self.window_pos = (position.x as i64, position.y as i64);
        self.collapsed_pos = self.window_pos;
        self.window_size = (size as f32, size as f32);
        self.expanded = false;
        self.initialized = true;
        self.ball_offset = (0.0, 0.0);
        self.queue_persist();
    }

    fn expand(&mut self, screen: &dyn ScreenInfo) {
        if self.expanded || !self.initialized {
            return;
        }
        let size = self.current_size();
        let x = self.collapsed_pos.0 as f64;
        let y = self.collapsed_pos.1 as f64;
        let bounds = expanded_bounds(screen, x, y, size);
        self.expanded = true;
        self.window_pos = (bounds.x, bounds.y);
        self.window_size = (bounds.width as f32, bounds.height as f32);
        self.ball_offset = (bounds.ball_x, bounds.ball_y);
        self.hover.clear();
    }

    fn collapse(&mut self, screen: &dyn ScreenInfo) {
        if !self.expanded {
            return;
        }
        let size = self.current_size();
        let x = self.collapsed_pos.0 as f64;
        let y = self.collapsed_pos.1 as f64;
        let position = if self.dock == BallDockEdge::None {
            clamp_position(screen, x, y, size)
        } else {
            snap_to_dock(screen, self.dock, x, y, size)
        };
        self.expanded = false;
        self.window_pos = (position.x as i64, position.y as i64);
        self.collapsed_pos = self.window_pos;
        self.window_size = (size as f32, size as f32);
        self.ball_offset = (0.0, 0.0);
        self.hover.clear();
        self.queue_persist();
    }

    fn update_size(&mut self, screen: &dyn ScreenInfo) {
        if self.expanded {
            self.collapse(screen);
            return;
        }
        let bounds_size = self.window_size.0 as f64;
        let new_size = self.current_size();
        let x = self.window_pos.0 as f64;
        let y = self.window_pos.1 as f64;
        let position = if self.dock == BallDockEdge::None {
            clamp_position(
                screen,
                x + bounds_size / 2.0 - new_size / 2.0,
                y + bounds_size / 2.0 - new_size / 2.0,
                new_size,
            )
        } else {
            snap_to_dock(screen, self.dock, x, y, new_size)
        };
        self.window_pos = (position.x as i64, position.y as i64);
        self.collapsed_pos = self.window_pos;
        self.window_size = (new_size as f32, new_size as f32);
        self.expanded = false;
        self.ball_offset = (0.0, 0.0);
        self.queue_persist();
    }

    fn reset_position(&mut self, screen: &dyn ScreenInfo) {
        self.drag = None;
        self.hover.clear();
        self.last_hovered = false;
        if self.expanded {
            self.collapse(screen);
        }
        self.expanded = false;
        let size = normal_ball_size(self.size_setting);
        let fallback = default_ball_position(screen, size);
        let position = clamp_position(screen, fallback.x, fallback.y, size);
        self.dock = BallDockEdge::None;
        self.window_pos = (position.x as i64, position.y as i64);
        self.collapsed_pos = self.window_pos;
        self.window_size = (size as f32, size as f32);
        self.ball_offset = (0.0, 0.0);
        if self.visible {
            self.initialized = true;
        }
        self.queue_persist();
    }

    fn ensure_visible(&mut self, screen: &dyn ScreenInfo) {
        if self.expanded || self.drag.is_some() || !self.initialized {
            return;
        }
        let size = self.current_size();
        let x = self.window_pos.0 as f64;
        let y = self.window_pos.1 as f64;
        let position = if self.dock == BallDockEdge::None {
            clamp_position(screen, x, y, size)
        } else {
            snap_to_dock(screen, self.dock, x, y, size)
        };
        let next = (position.x as i64, position.y as i64);
        let size_diff = (self.window_size.0 as f64 - size).abs() > 0.01
            || (self.window_size.1 as f64 - size).abs() > 0.01;
        if next != self.window_pos || size_diff {
            self.window_pos = next;
            self.collapsed_pos = next;
            self.window_size = (size as f32, size as f32);
            self.queue_persist();
        }
    }

    fn hover_input(&mut self, hovered: bool, expanded: bool, dragging: bool, now_ms: u64) {
        if hovered == self.last_hovered {
            return;
        }
        self.last_hovered = hovered;
        if hovered {
            self.hover.on_enter(expanded, dragging, now_ms);
        } else {
            self.hover.on_leave(expanded, now_ms);
        }
    }

    fn drag_begin(&mut self, screen: &dyn ScreenInfo, was_expanded: bool, now_ms: u64) {
        let cursor = screen.cursor();
        self.drag_begin_at(screen, was_expanded, now_ms, cursor);
    }

    fn drag_begin_at(
        &mut self,
        screen: &dyn ScreenInfo,
        was_expanded: bool,
        now_ms: u64,
        press_screen: BallPoint,
    ) {
        self.hover.clear();
        if self.expanded {
            self.collapse(screen);
        }
        let win_x = self.window_pos.0 as f64;
        let win_y = self.window_pos.1 as f64;
        self.drag = Some(DragState {
            offset_x: press_screen.x - win_x,
            offset_y: press_screen.y - win_y,
            start_cursor_x: press_screen.x,
            start_cursor_y: press_screen.y,
            moved: false,
            was_expanded,
            started_ms: now_ms,
        });
    }

    fn drag_tick(&mut self, screen: &dyn ScreenInfo) {
        let cursor = screen.cursor();
        let next = {
            let Some(drag) = self.drag.as_mut() else {
                return;
            };
            if !drag.moved {
                let dx = cursor.x - drag.start_cursor_x;
                let dy = cursor.y - drag.start_cursor_y;
                if (dx * dx + dy * dy).sqrt() < DRAG_THRESHOLD_PX {
                    return;
                }
                drag.moved = true;
            }
            (
                js_round(cursor.x - drag.offset_x) as i64,
                js_round(cursor.y - drag.offset_y) as i64,
            )
        };
        if self.window_pos == next {
            return;
        }
        self.window_pos = next;
        self.collapsed_pos = next;
    }

    fn finish_drag(&mut self, screen: &dyn ScreenInfo, _now_ms: u64) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.moved {
            if !drag.was_expanded {
                self.expand(screen);
            }
            return;
        }
        let cursor = screen.cursor();
        let x = self.window_pos.0 as f64;
        let y = self.window_pos.1 as f64;
        let previous_size = self.current_size();
        let previous_dock = self.dock;
        let edge = find_dock_edge(screen, cursor, x, y, previous_size);
        if edge != BallDockEdge::None {
            let size = docked_ball_size(self.size_setting);
            let position = snap_to_dock(screen, edge, x, y, size);
            self.dock = edge;
            self.window_pos = (position.x as i64, position.y as i64);
            self.collapsed_pos = self.window_pos;
            self.window_size = (size as f32, size as f32);
            self.expanded = false;
            self.ball_offset = (0.0, 0.0);
            self.queue_persist();
        } else {
            let size = normal_ball_size(self.size_setting);
            let position = if previous_dock == BallDockEdge::None {
                clamp_position(screen, x, y, size)
            } else {
                clamp_position(
                    screen,
                    x + previous_size / 2.0 - size / 2.0,
                    y + previous_size / 2.0 - size / 2.0,
                    size,
                )
            };
            self.dock = BallDockEdge::None;
            self.window_pos = (position.x as i64, position.y as i64);
            self.collapsed_pos = self.window_pos;
            self.window_size = (size as f32, size as f32);
            self.expanded = false;
            self.ball_offset = (0.0, 0.0);
            self.queue_persist();
        }
    }

    fn layout(&self) -> FrameLayout {
        let ball_size = self.current_size() as f32;
        let docked = self.dock != BallDockEdge::None;
        let (ball_x, ball_y) = if self.expanded {
            self.ball_offset
        } else {
            (0.0, 0.0)
        };
        let ball_rect =
            Rect::from_min_size(Pos2::new(ball_x, ball_y), Vec2::splat(ball_size));
        let panel = if self.expanded {
            Some(build_panel_layout(
                self.window_size.0,
                self.window_size.1,
                ball_x,
                ball_y,
                ball_size,
                self.top_tasks.len(),
            ))
        } else {
            None
        };
        FrameLayout {
            ball: ball_rect,
            panel,
            docked,
        }
    }

    /// 返回 true 表示需要弹出右键菜单（在释放锁之后调用原生菜单）。
    fn handle_frame(
        &mut self,
        ctx: &Context,
        ui: &mut Ui,
        screen: &dyn ScreenInfo,
        shared: &Shared,
        now_ms: u64,
    ) -> bool {
        if !self.visible {
            return false;
        }
        if !self.initialized {
            self.initialize(screen);
        }
        if self.pending_resize {
            self.pending_resize = false;
            self.update_size(screen);
        }

        let window_rect =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(self.window_size.0, self.window_size.1));
        let actual_outer = ctx.input(|i| i.viewport().outer_rect);
        let hover_rect = actual_outer
            .map(|rect| Rect::from_min_size(Pos2::ZERO, rect.size()))
            .unwrap_or(window_rect);
        let base = ui.max_rect().min;
        let (
            hover_pos,
            pointer_pos,
            press_origin,
            primary_pressed,
            primary_clicked,
            secondary_clicked,
        ) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
                i.pointer.press_origin(),
                i.pointer.button_pressed(PointerButton::Primary),
                i.pointer.primary_clicked(),
                i.pointer.secondary_clicked(),
            )
        });
        let to_local = |pos: Pos2| Pos2::new(pos.x - base.x, pos.y - base.y);
        #[cfg(windows)]
        let global_hover_local = actual_outer.and_then(|rect| {
            let cursor = screen.cursor();
            let local = Pos2::new(
                (cursor.x - rect.min.x as f64) as f32,
                (cursor.y - rect.min.y as f64) as f32,
            );
            (cursor.x > 0.0 || cursor.y > 0.0).then_some(local)
        });
        #[cfg(not(windows))]
        let global_hover_local: Option<Pos2> = None;
        let hover_local = global_hover_local.or_else(|| hover_pos.map(to_local));
        let pointer_local = pointer_pos.map(to_local);
        let press_local = press_origin.map(to_local);
        let press_screen = press_origin.map(|pos| {
            actual_outer
                .map(|rect| BallPoint {
                    x: rect.min.x as f64 + pos.x as f64,
                    y: rect.min.y as f64 + pos.y as f64,
                })
                .unwrap_or_else(|| screen.cursor())
        });
        let hovered = hover_local.is_some_and(|pos| hover_rect.contains(pos));

        // 拖动轮询（全局光标与按键）
        if self.drag.is_some() {
            let down = screen.left_button_down();
            let expired = self.drag.as_ref().is_some_and(|drag| drag.expired(now_ms));
            if !down || expired {
                self.finish_drag(screen, now_ms);
            } else {
                self.drag_tick(screen);
            }
        }

        // 按下小球：开始拖动/点击（展开时先收起）
        let layout_before = self.layout();
        if self.drag.is_none()
            && primary_pressed
            && press_local.is_some_and(|pos| layout_before.ball.contains(pos))
        {
            let was_expanded = self.expanded;
            if let Some(press) = press_screen {
                self.drag_begin_at(screen, was_expanded, now_ms, press);
            } else {
                self.drag_begin(screen, was_expanded, now_ms);
            }
        }

        // 面板交互（展开状态）
        let mut menu_requested = false;
        if self.expanded && self.drag.is_none() {
            let layout = self.layout();
            if let Some(panel) = &layout.panel {
                if primary_clicked {
                    if let Some(pos) = pointer_local {
                        if panel.open_button.contains(pos) {
                            shared.push(Action::OpenMain);
                            ctx.request_repaint_of(ViewportId::ROOT);
                            ctx.request_repaint();
                        } else if let Some(index) = panel
                            .rows
                            .iter()
                            .position(|row| row.contains(pos))
                        {
                            if let Some(task) = self.top_tasks.get(index) {
                                shared.push(Action::OpenTask(task.id.clone()));
                                ctx.request_repaint_of(ViewportId::ROOT);
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }
        }

        // 右键菜单（整个浮球/面板区域）
        if secondary_clicked && self.drag.is_none() && self.visible {
            self.hover.clear();
            menu_requested = true;
        }

        // 悬停展开/收起定时
        let dragging = self.drag.is_some();
        self.hover_input(hovered, self.expanded, dragging, now_ms);
        match self.hover.poll(now_ms) {
            Some(HoverEvent::Expand) => {
                if !self.expanded && self.drag.is_none() {
                    self.expand(screen);
                }
            }
            Some(HoverEvent::Collapse) => {
                if self.expanded {
                    self.collapse(screen);
                }
            }
            None => {}
        }

        // 显示器变化/越界时夹回 work area
        self.ensure_visible(screen);

        // 窗口位置/尺寸同步
        self.sync_window_bounds(ctx);

        // 有持久化变更时唤醒主视口尽快落盘
        if self.persist.is_some() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }

        // 重绘调度
        if self.drag.is_some() {
            ctx.request_repaint_after(Duration::from_millis(8));
        }
        if let Some(deadline) = self.hover.next_deadline() {
            let wait = deadline.saturating_sub(now_ms).max(1);
            ctx.request_repaint_after(Duration::from_millis(wait));
        }
        if self.expanded {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        // 绘制
        let layout = self.layout();
        let painter = ui.painter_at(ui.max_rect());
        let origin = base.to_vec2();
        let translate = |rect: Rect| rect.translate(origin);
        let hover_local_in = pointer_local;
        let now_due: DateTime<Local> = now_local();
        let hover_ball = self.drag.is_none() && hovered;
        if let Some(panel) = &layout.panel {
            self.draw_panel(
                ctx,
                &painter,
                panel,
                origin,
                hover_local_in,
                now_due,
            );
        }
        let ball_rect = translate(layout.ball);
        let ball_hovered = hover_local_in.is_some_and(|pos| layout.ball.contains(pos));
        self.draw_ball(
            ctx,
            &painter,
            ball_rect,
            layout.docked,
            ball_hovered && hover_ball,
            self.drag.is_some(),
        );

        // 指针形状
        if ui.rect_contains_pointer(ui.max_rect()) {
            if self.drag.is_some() {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            } else if ball_hovered {
                ctx.set_cursor_icon(CursorIcon::Grab);
            } else if let Some(pos) = hover_local_in {
                if let Some(panel) = &layout.panel {
                    if panel.open_button.contains(pos) || panel.rows.iter().any(|r| r.contains(pos))
                    {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
            }
        }
        menu_requested
    }

    fn sync_window_bounds(&self, ctx: &Context) {
        let want_pos = Pos2::new(self.window_pos.0 as f32, self.window_pos.1 as f32);
        let want_size = Vec2::new(self.window_size.0.max(1.0), self.window_size.1.max(1.0));
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let pos_mismatch = outer.is_some_and(|rect| (rect.min - want_pos).length() > 0.75);
        let size_mismatch = inner
            .or(outer)
            .is_some_and(|rect| (rect.size() - want_size).length() > 0.75);
        if pos_mismatch {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(want_pos));
        }
        if size_mismatch {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(want_size));
        }
        if pos_mismatch || size_mismatch {
            ctx.request_repaint();
        }
    }

    // ---------------- 绘制 ----------------

    fn draw_ball(
        &self,
        ctx: &Context,
        painter: &egui::Painter,
        ball_rect: Rect,
        docked: bool,
        hovered: bool,
        dragging: bool,
    ) {
        let size = ball_rect.width();
        let inner_size = ball_inner_size(size, docked);
        let hover_t =
            ctx.animate_bool_with_time(egui::Id::unique("tm_ball_hover_scale"), hovered, 0.2);
        let scale = if dragging {
            0.95
        } else {
            1.0 + 0.04 * hover_t
        };
        let display_inner = inner_size * scale;
        let center = ball_rect.center();

        // 阴影
        painter.circle_filled(
            center + Vec2::new(0.0, 2.0),
            display_inner / 2.0 + 1.0,
            Color32::from_black_alpha(55),
        );
        // 渐变圆
        paint_gradient_circle(
            painter,
            center,
            display_inner / 2.0,
            Color32::from_rgb(0x14, 0xb8, 0xa6),
            Color32::from_rgb(0x0d, 0x94, 0x88),
            Color32::from_rgb(0x05, 0x96, 0x69),
        );
        // border-white/30
        painter.circle_stroke(
            center,
            (display_inner / 2.0 - 0.5).max(0.0),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 77)),
        );

        let icon_px = ball_icon_size(display_inner);
        let icon_rect = Rect::from_center_size(center, Vec2::splat(icon_px));
        let count = self.top_tasks.len();
        if count > 0 {
            draw_bell_icon(painter, icon_rect, Color32::WHITE);
        } else {
            draw_check_icon(painter, icon_rect, Color32::WHITE);
        }

        if count > 0 {
            let badge_px = if docked { 20.0 } else { 24.0 };
            let inner_rect = Rect::from_center_size(center, Vec2::splat(display_inner));
            let badge_right = if docked {
                inner_rect.right() - 0.5 * scale
            } else {
                inner_rect.right() + 6.0 * scale
            };
            let badge_top = if docked {
                inner_rect.top() + 0.5 * scale
            } else {
                inner_rect.top() - 6.0 * scale
            };
            let badge_rect = Rect::from_min_size(
                Pos2::new(badge_right - badge_px, badge_top),
                Vec2::splat(badge_px),
            );
            painter.circle_filled(badge_rect.center(), badge_px / 2.0, Color32::WHITE);
            painter.circle_filled(
                badge_rect.center(),
                (badge_px - 4.0) / 2.0,
                Color32::from_rgb(0xfb, 0xbf, 0x24),
            );
            let font = FontId::proportional(if docked { 9.0 } else { 10.0 });
            let text = count.min(3).to_string();
            let galley = painter.layout_no_wrap(
                text,
                font,
                Color32::from_rgb(0x45, 0x1a, 0x03),
            );
            let text_pos = badge_rect.center() - galley.size() / 2.0;
            painter.galley(text_pos, galley, Color32::from_rgb(0x45, 0x1a, 0x03));
        }
    }

    fn draw_panel(
        &self,
        ctx: &Context,
        painter: &egui::Painter,
        panel: &PanelLayout,
        offset: Vec2,
        pointer_local: Option<Pos2>,
        now: DateTime<Local>,
    ) {
        let rect = panel.rect.translate(offset);
        let border = theme::border();
        let shadow_color = if theme::dark() {
            Color32::from_black_alpha(140)
        } else {
            Color32::from_black_alpha(45)
        };
        painter.add(
            Shadow {
                offset: [0, 10],
                blur: 24,
                spread: 0,
                color: shadow_color,
            }
            .as_shape(rect, 16.0),
        );
        let fill = {
            let surface = theme::surface();
            Color32::from_rgba_unmultiplied(surface.r(), surface.g(), surface.b(), 242)
        };
        painter.rect_filled(rect, 16.0, fill);
        painter.rect_stroke(rect, 16.0, Stroke::new(1.0, border), StrokeKind::Inside);

        let header = panel.header_rect.translate(offset);
        let open_button = panel.open_button.translate(offset);
        let body = panel.body_rect.translate(offset);
        let footer = panel.footer_rect.translate(offset);

        // 顶部分隔线
        painter.line_segment(
            [
                Pos2::new(rect.left(), header.bottom()),
                Pos2::new(rect.right(), header.bottom()),
            ],
            Stroke::new(1.0, border),
        );

        // 脉冲圆点
        let dot_center = Pos2::new(rect.left() + 18.0, header.center().y);
        let time = ctx.input(|i| i.time) as f32;
        let phase = (time * 1.0).fract();
        let ping_radius = 4.0 + 7.0 * phase;
        let ping_alpha = ((1.0 - phase) * 0.4 * 255.0) as u8;
        painter.circle_filled(
            dot_center,
            ping_radius,
            Color32::from_rgba_unmultiplied(0x2d, 0xd4, 0xbf, ping_alpha),
        );
        painter.circle_filled(dot_center, 4.0, Color32::from_rgb(0x14, 0xb8, 0xa6));

        // 标题
        let count = self.top_tasks.len();
        let title = if count > 0 {
            format!("最紧急 Top {count}")
        } else {
            "最紧急 ".to_string()
        };
        painter.text(
            Pos2::new(rect.left() + 31.0, header.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(11.0),
            theme::fg(),
        );

        // 打开主界面按钮（外链图标）
        let open_hover = pointer_local.is_some_and(|pos| {
            let local = Pos2::new(pos.x, pos.y);
            panel.open_button.contains(local)
        });
        if open_hover {
            painter.rect_filled(open_button, 8.0, theme::surface_hover());
        }
        let link_color = if open_hover { theme::fg() } else { theme::muted() };
        draw_external_link_icon(painter, Rect::from_center_size(open_button.center(), Vec2::splat(14.0)), link_color);

        if count == 0 {
            // 空态
            let circle_center = Pos2::new(
                body.center().x,
                body.top() + 28.0 + panel_empty_circle_size() / 2.0,
            );
            let circle_bg = if theme::dark() {
                Color32::from_rgba_unmultiplied(52, 211, 153, 26)
            } else {
                Color32::from_rgb(0xec, 0xfd, 0xf5)
            };
            painter.circle_filled(circle_center, 20.0, circle_bg);
            let check_color = if theme::dark() {
                Color32::from_rgb(0x6e, 0xe7, 0xb7)
            } else {
                Color32::from_rgb(0x05, 0x96, 0x69)
            };
            draw_check_icon(
                painter,
                Rect::from_center_size(circle_center, Vec2::splat(20.0)),
                check_color,
            );
            let title_y = circle_center.y + 20.0 + 8.0 + 8.0;
            painter.text(
                Pos2::new(body.center().x, title_y),
                Align2::CENTER_CENTER,
                "暂无紧急任务",
                FontId::proportional(12.0),
                theme::fg(),
            );
            let desc_y = title_y + 8.0 + 4.0 + 7.0;
            painter.text(
                Pos2::new(body.center().x, desc_y),
                Align2::CENTER_CENTER,
                "有截止日期的未完成任务会出现在这里",
                FontId::proportional(10.0),
                theme::muted(),
            );
        } else {
            for (index, task) in self.top_tasks.iter().take(3).enumerate() {
                let Some(row_local) = panel.rows.get(index).copied() else {
                    break;
                };
                let row = row_local.translate(offset);
                let row_hovered = pointer_local.is_some_and(|pos| row_local.contains(pos));
                if row_hovered {
                    painter.rect_filled(row, 12.0, theme::surface_hover());
                }
                let dot_center = Pos2::new(row.left() + 14.0, row.center().y);
                painter.circle_filled(dot_center, 4.0, status_dot_color(task.status));

                let title_x = row.left() + 26.0;
                let chevron_reserve = 10.0 + 14.0 + 8.0;
                let max_title_w = (row.width() - 26.0 - chevron_reserve).max(20.0);
                let title_font = FontId::proportional(12.0);
                let title_text = truncate_to_width(painter, &task.title, &title_font, max_title_w);
                painter.text(
                    Pos2::new(title_x, row.top() + 10.0 + 9.0),
                    Align2::LEFT_CENTER,
                    title_text,
                    title_font,
                    theme::fg(),
                );
                let due = format_due_label(
                    task.due_date.as_deref(),
                    task.due_time.as_deref(),
                    now,
                );
                painter.text(
                    Pos2::new(title_x, row.top() + 10.0 + 18.0 + 2.0 + 7.5),
                    Align2::LEFT_CENTER,
                    due.text,
                    FontId::proportional(10.0),
                    due_tone_color(due.tone),
                );
                if row_hovered {
                    let chevron = Rect::from_center_size(
                        Pos2::new(row.right() - 10.0 - 7.0, row.center().y),
                        Vec2::splat(14.0),
                    );
                    draw_chevron_right_icon(painter, chevron, theme::muted());
                }
            }
        }

        // 底部说明
        painter.line_segment(
            [
                Pos2::new(rect.left(), footer.top()),
                Pos2::new(rect.right(), footer.top()),
            ],
            Stroke::new(1.0, border),
        );
        painter.text(
            Pos2::new(rect.left() + 14.0, footer.center().y),
            Align2::LEFT_CENTER,
            "拖动小球可移动 · 拖到屏幕边缘会自动缩小贴边",
            FontId::proportional(9.0),
            theme::muted(),
        );
    }
}

// ---------------- 面板布局 ----------------

const PANEL_HEADER_H: f32 = 48.0;
const PANEL_ROW_H: f32 = 55.0;
const PANEL_BODY_PAD: f32 = 6.0;
const PANEL_FOOTER_H: f32 = 32.0;
const PANEL_SEPARATOR_H: f32 = 1.0;

fn panel_empty_circle_size() -> f32 {
    40.0
}

fn panel_empty_body_height() -> f32 {
    28.0 + 40.0 + 8.0 + 16.0 + 4.0 + 14.0 + 28.0
}

struct PanelLayout {
    rect: Rect,
    header_rect: Rect,
    open_button: Rect,
    body_rect: Rect,
    rows: Vec<Rect>,
    footer_rect: Rect,
}

struct FrameLayout {
    ball: Rect,
    panel: Option<PanelLayout>,
    docked: bool,
}

impl PanelLayout {
    fn from_parts(
        left: f32,
        top: f32,
        panel_width: f32,
        task_count: usize,
    ) -> Self {
        let body_h = if task_count == 0 {
            panel_empty_body_height()
        } else {
            PANEL_BODY_PAD * 2.0 + task_count.min(3) as f32 * PANEL_ROW_H
        };
        let total_h = PANEL_HEADER_H
            + PANEL_SEPARATOR_H
            + body_h
            + PANEL_SEPARATOR_H
            + PANEL_FOOTER_H;
        let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(panel_width, total_h));
        let header_rect =
            Rect::from_min_size(rect.min, Vec2::new(panel_width, PANEL_HEADER_H));
        let open_button = Rect::from_min_size(
            Pos2::new(
                rect.right() - 14.0 - 28.0,
                rect.top() + (PANEL_HEADER_H - 28.0) / 2.0,
            ),
            Vec2::splat(28.0),
        );
        let body_top = rect.top() + PANEL_HEADER_H + PANEL_SEPARATOR_H;
        let body_rect = Rect::from_min_size(
            Pos2::new(rect.left(), body_top),
            Vec2::new(panel_width, body_h),
        );
        let mut rows = Vec::new();
        if task_count > 0 {
            for index in 0..task_count.min(3) {
                rows.push(Rect::from_min_size(
                    Pos2::new(
                        rect.left() + PANEL_BODY_PAD,
                        body_top + PANEL_BODY_PAD + index as f32 * PANEL_ROW_H,
                    ),
                    Vec2::new(panel_width - PANEL_BODY_PAD * 2.0, PANEL_ROW_H),
                ));
            }
        }
        let footer_top = body_rect.bottom() + PANEL_SEPARATOR_H;
        let footer_rect =
            Rect::from_min_size(Pos2::new(rect.left(), footer_top), Vec2::new(panel_width, PANEL_FOOTER_H));
        Self {
            rect,
            header_rect,
            open_button,
            body_rect,
            rows,
            footer_rect,
        }
    }
}

fn build_panel_layout(
    window_width: f32,
    window_height: f32,
    ball_x: f32,
    ball_y: f32,
    ball_size: f32,
    task_count: usize,
) -> PanelLayout {
    let left = panel_left(window_width, ball_x, ball_size);
    let top = panel_top(window_height, ball_y, task_count);
    PanelLayout::from_parts(left, top, BALL_PANEL_WIDTH, task_count)
}

// ---------------- 颜色与图标 ----------------

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn paint_gradient_circle(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    top_left: Color32,
    middle: Color32,
    bottom_right: Color32,
) {
    if radius <= 0.0 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(center, middle);
    let segments = 40usize;
    for i in 0..=segments {
        let angle = i as f32 / segments as f32 * std::f32::consts::TAU;
        let dx = angle.cos() * radius;
        let dy = angle.sin() * radius;
        let t = ((dx + dy) / (2.0 * radius)).clamp(-1.0, 1.0);
        let color = if t < 0.0 {
            lerp_color(top_left, middle, t + 1.0)
        } else {
            lerp_color(middle, bottom_right, t)
        };
        mesh.colored_vertex(center + Vec2::new(dx, dy), color);
    }
    for i in 0..segments {
        mesh.add_triangle(0, 1 + i as u32, 2 + i as u32);
    }
    painter.add(Shape::mesh(mesh));
}

pub(crate) fn paint_ball_preview(painter: &egui::Painter, center: Pos2, diameter: f32) {
    paint_gradient_circle(
        painter,
        center,
        diameter / 2.0,
        Color32::from_rgb(0x14, 0xb8, 0xa6),
        Color32::from_rgb(0x0d, 0x94, 0x88),
        Color32::from_rgb(0x05, 0x96, 0x69),
    );
}

fn status_dot_color(status: TaskStatus) -> Color32 {
    match status {
        TaskStatus::Todo => Color32::from_rgb(0x94, 0xa3, 0xb8),
        TaskStatus::InProgress => Color32::from_rgb(0xf5, 0x9e, 0x0b),
        TaskStatus::Suspended => Color32::from_rgb(0x8b, 0x5c, 0xf6),
        TaskStatus::Done => Color32::from_rgb(0x10, 0xb9, 0x81),
    }
}

fn due_tone_color(tone: DueTone) -> Color32 {
    let dark = theme::dark();
    match tone {
        DueTone::Overdue => {
            if dark {
                Color32::from_rgb(0xfc, 0xa5, 0xa5)
            } else {
                Color32::from_rgb(0xdc, 0x26, 0x26)
            }
        }
        DueTone::Today => {
            if dark {
                Color32::from_rgb(0xfc, 0xd3, 0x4d)
            } else {
                Color32::from_rgb(0xd9, 0x77, 0x06)
            }
        }
        DueTone::Soon => {
            if dark {
                Color32::from_rgb(0x7d, 0xd3, 0xfc)
            } else {
                Color32::from_rgb(0x02, 0x84, 0xc7)
            }
        }
        DueTone::Normal | DueTone::None => theme::muted(),
    }
}

fn stroke_width_for_icon(rect: Rect) -> f32 {
    (rect.width() * 2.0 / 24.0).max(1.4)
}

fn draw_check_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let p = |fx: f32, fy: f32| {
        Pos2::new(
            rect.left() + fx * rect.width(),
            rect.top() + fy * rect.height(),
        )
    };
    let stroke = Stroke::new(stroke_width_for_icon(rect), color);
    let pts = vec![p(0.2, 0.53), p(0.42, 0.76), p(0.82, 0.26)];
    painter.add(Shape::line(pts.clone(), stroke));
    let cap = stroke.width / 2.0;
    for point in [pts[0], pts[1], pts[2]] {
        painter.circle_filled(point, cap, color);
    }
}

fn draw_chevron_right_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let p = |fx: f32, fy: f32| {
        Pos2::new(
            rect.left() + fx * rect.width(),
            rect.top() + fy * rect.height(),
        )
    };
    let stroke = Stroke::new(1.5, color);
    let pts = vec![p(0.34, 0.22), p(0.68, 0.5), p(0.34, 0.78)];
    painter.add(Shape::line(pts.clone(), stroke));
    for point in pts {
        painter.circle_filled(point, 0.75, color);
    }
}

fn draw_external_link_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let p = |fx: f32, fy: f32| {
        Pos2::new(
            rect.left() + fx * rect.width(),
            rect.top() + fy * rect.height(),
        )
    };
    let stroke = Stroke::new(1.5, color);
    painter.add(Shape::line(vec![p(0.62, 0.14), p(0.86, 0.14), p(0.86, 0.38)], stroke));
    painter.line_segment([p(0.42, 0.58), p(0.84, 0.16)], stroke);
    painter.add(Shape::line(
        vec![
            p(0.74, 0.54),
            p(0.74, 0.78),
            p(0.22, 0.78),
            p(0.22, 0.26),
            p(0.42, 0.26),
        ],
        stroke,
    ));
}

fn draw_bell_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let p = |x: f32, y: f32| {
        Pos2::new(
            rect.left() + x / 24.0 * rect.width(),
            rect.top() + y / 24.0 * rect.height(),
        )
    };
    let stroke = Stroke::new(stroke_width_for_icon(rect), color);
    let cubic = |points: [Pos2; 4]| {
        CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke)
    };
    // 钟罩顶部圆弧
    painter.add(cubic([p(6.0, 8.0), p(6.0, 4.4), p(8.6, 2.0), p(12.0, 2.0)]));
    painter.add(cubic([p(12.0, 2.0), p(15.4, 2.0), p(18.0, 4.4), p(18.0, 8.0)]));
    // 右侧向下外扩
    painter.add(cubic([p(18.0, 8.0), p(18.0, 14.2), p(21.0, 16.0), p(21.0, 17.0)]));
    // 底部横线
    painter.line_segment([p(21.0, 17.0), p(3.0, 17.0)], stroke);
    // 左侧向上收拢
    painter.add(cubic([p(3.0, 17.0), p(3.0, 16.0), p(6.0, 14.2), p(6.0, 8.0)]));
    // 铃舌
    painter.add(cubic([p(10.2, 20.6), p(10.9, 22.2), p(13.1, 22.2), p(13.8, 20.6)]));
    for point in [
        p(6.0, 8.0),
        p(12.0, 2.0),
        p(18.0, 8.0),
        p(21.0, 17.0),
        p(3.0, 17.0),
        p(10.2, 20.6),
        p(13.8, 20.6),
    ] {
        painter.circle_filled(point, stroke.width / 2.0, color);
    }
}

fn truncate_to_width(
    painter: &egui::Painter,
    text: &str,
    font: &FontId,
    max_width: f32,
) -> String {
    let measure = |value: &str| {
        painter
            .layout_no_wrap(value.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if measure(text) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high + 1) / 2;
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if measure(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

// ---------------- 浮球 viewport 入口 ----------------

pub(crate) fn ball_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("taskmind.floating-ball")
}

fn monotonic_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub(crate) fn show_floating_ball(
    ctx: &Context,
    ball: Arc<Mutex<BallState>>,
    shared: Arc<Shared>,
) {
    let id = ball_viewport_id();
    let (size, pos) = {
        let mut guard = match ball.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        if !guard.visible {
            return;
        }
        if !guard.initialized {
            let screen = screen_for_ctx(ctx);
            guard.initialize(screen.as_ref());
        }
        (guard.window_size, guard.window_pos)
    };
    let builder = ViewportBuilder::default()
        .with_title(BALL_WINDOW_TITLE)
        .with_transparent(true)
        .with_icon(crate::app_icon())
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_inner_size([size.0.max(1.0), size.1.max(1.0)])
        .with_position([pos.0 as f32, pos.1 as f32]);
    ctx.show_viewport_deferred(id, builder, move |ui, _class| {
        let ctx = ui.ctx().clone();
        let screen = screen_for_ctx(&ctx);
        let now_ms = monotonic_ms();
        let menu_requested = {
            let mut state = match ball.lock() {
                Ok(guard) => guard,
                Err(_) => return,
            };
            if !state.visible {
                return;
            }
            state.handle_frame(&ctx, ui, screen.as_ref(), &shared, now_ms)
        };
        if menu_requested {
            if let Some(command) = show_context_menu() {
                shared.push(command.action());
                ctx.request_repaint_of(ViewportId::ROOT);
                ctx.request_repaint();
            }
        }
    });
}

pub(crate) fn request_ball_repaint(ctx: &Context) {
    ctx.request_repaint_of(ball_viewport_id());
}

pub(crate) fn reset_ball_position(ball: &Arc<Mutex<BallState>>, ctx: &Context) {
    let screen = screen_for_ctx(ctx);
    if let Ok(mut state) = ball.lock() {
        state.reset_position(screen.as_ref());
    }
    request_ball_repaint(ctx);
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nearest_work_area(areas: &[BallArea], fallback: BallArea, point: BallPoint) -> BallArea {
        let mut best: Option<(f64, BallArea)> = None;
        for area in areas {
            let distance = area.distance_sq(point);
            if best.is_none_or(|(current, _)| distance < current) {
                best = Some((distance, *area));
            }
        }
        best.map(|(_, area)| area).unwrap_or(fallback)
    }

    struct MockScreen {
        primary: BallArea,
        areas: Vec<BallArea>,
        cursor: BallPoint,
        button: bool,
    }

    impl MockScreen {
        fn single(width: f64, height: f64) -> Self {
            let area = BallArea {
                x: 0.0,
                y: 0.0,
                width,
                height,
            };
            Self {
                primary: area,
                areas: vec![area],
                cursor: BallPoint { x: 0.0, y: 0.0 },
                button: false,
            }
        }
    }

    impl ScreenInfo for MockScreen {
        fn primary_work_area(&self) -> BallArea {
            self.primary
        }

        fn work_area_at(&self, point: BallPoint) -> BallArea {
            nearest_work_area(&self.areas, self.primary, point)
        }

        fn cursor(&self) -> BallPoint {
            self.cursor
        }

        fn left_button_down(&self) -> bool {
            self.button
        }
    }

    fn area_1920() -> BallArea {
        BallArea {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        }
    }

    fn screen_1920() -> MockScreen {
        MockScreen::single(1920.0, 1040.0)
    }

    #[test]
    fn sizes_and_scale_follow_original_constants() {
        assert_eq!(clamp_setting_size(10), 56);
        assert_eq!(clamp_setting_size(200), 120);
        assert_eq!(normal_ball_size(0), 88.0);
        assert_eq!(normal_ball_size(88), 88.0);
        assert_eq!(normal_ball_size(56), 56.0);
        assert_eq!(normal_ball_size(120), 120.0);
        assert_eq!(docked_ball_size(88), 55.0);
        assert_eq!(docked_ball_size(56), 44.0);
        assert_eq!(docked_ball_size(120), 74.0);
        assert_eq!(docked_ball_size(70), 44.0);
        assert_eq!(docked_ball_size(72), 45.0);
        assert_eq!(current_ball_size(88, BallDockEdge::None), 88.0);
        assert_eq!(current_ball_size(88, BallDockEdge::Right), 55.0);
        assert_eq!(expanded_ball_width(88.0), 392.0);
        assert_eq!(expanded_ball_width(56.0), 380.0);
        assert_eq!(expanded_ball_width(120.0), 424.0);
        assert_eq!(ball_inner_size(88.0, false), 72.0);
        assert_eq!(ball_inner_size(55.0, true), 49.0);
        assert_eq!(ball_inner_size(44.0, true), 40.0);
        assert_eq!(ball_icon_size(72.0), 26.0);
        assert_eq!(ball_icon_size(49.0), 18.0);
        assert_eq!(ball_icon_size(40.0), 16.0);
    }

    #[test]
    fn default_and_clamp_positions_use_work_area() {
        let screen = screen_1920();
        let fallback = default_ball_position(&screen, 88.0);
        assert_eq!(fallback, BallPoint { x: 1804.0, y: 468.0 });

        let clamped = clamp_position(&screen, 3000.0, -50.0, 88.0);
        assert_eq!(clamped, BallPoint { x: 1832.0, y: 0.0 });
        let clamped = clamp_position(&screen, -100.0, 2000.0, 88.0);
        assert_eq!(clamped, BallPoint { x: 0.0, y: 952.0 });
    }

    #[test]
    fn clamp_position_handles_multi_monitor_work_areas() {
        let primary = area_1920();
        let left = BallArea {
            x: -1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        let screen = MockScreen {
            primary,
            areas: vec![primary, left],
            cursor: BallPoint { x: 0.0, y: 0.0 },
            button: false,
        };
        // 球中心落在左侧显示器：夹在 [-1920, -88]
        let clamped = clamp_position(&screen, -1950.0, 100.0, 88.0);
        assert_eq!(clamped, BallPoint { x: -1920.0, y: 100.0 });
        let clamped = clamp_position(&screen, -50.0, 100.0, 88.0);
        assert_eq!(clamped, BallPoint { x: -88.0, y: 100.0 });
    }

    #[test]
    fn snap_to_dock_and_nearest_edge() {
        let screen = screen_1920();
        assert_eq!(
            snap_to_dock(&screen, BallDockEdge::Left, 400.0, 300.0, 55.0),
            BallPoint { x: 0.0, y: 300.0 }
        );
        assert_eq!(
            snap_to_dock(&screen, BallDockEdge::Right, 400.0, 300.0, 55.0),
            BallPoint { x: 1865.0, y: 300.0 }
        );
        assert_eq!(
            snap_to_dock(&screen, BallDockEdge::Top, 400.0, 300.0, 55.0),
            BallPoint { x: 400.0, y: 0.0 }
        );
        assert_eq!(
            snap_to_dock(&screen, BallDockEdge::Bottom, 400.0, 300.0, 55.0),
            BallPoint { x: 400.0, y: 985.0 }
        );
        assert_eq!(
            snap_to_dock(&screen, BallDockEdge::None, 400.0, 300.0, 55.0),
            BallPoint { x: 400.0, y: 300.0 }
        );
        let area = area_1920();
        assert_eq!(
            nearest_edge(area, BallPoint { x: 5.0, y: 500.0 }).0,
            BallDockEdge::Left
        );
        assert_eq!(
            nearest_edge(area, BallPoint { x: 1915.0, y: 500.0 }).0,
            BallDockEdge::Right
        );
        assert_eq!(
            nearest_edge(area, BallPoint { x: 900.0, y: 3.0 }).0,
            BallDockEdge::Top
        );
        assert_eq!(
            nearest_edge(area, BallPoint { x: 900.0, y: 1035.0 }).0,
            BallDockEdge::Bottom
        );
    }

    #[test]
    fn find_dock_edge_prefers_cursor_then_window_near_edge() {
        let mut screen = screen_1920();
        // 光标贴近屏幕左边缘，即使窗口在别处也吸附左侧
        screen.cursor = BallPoint { x: 10.0, y: 500.0 };
        assert_eq!(
            find_dock_edge(&screen, screen.cursor, 900.0, 400.0, 88.0),
            BallDockEdge::Left
        );
        // 光标在中间，窗口贴近右边缘
        screen.cursor = BallPoint { x: 960.0, y: 520.0 };
        assert_eq!(
            find_dock_edge(&screen, screen.cursor, 1920.0 - 88.0 - 12.0, 400.0, 88.0),
            BallDockEdge::Right
        );
        // 窗口贴近底部
        assert_eq!(
            find_dock_edge(&screen, screen.cursor, 900.0, 1040.0 - 88.0 - 10.0, 88.0),
            BallDockEdge::Bottom
        );
        // 远离边缘
        assert_eq!(
            find_dock_edge(&screen, screen.cursor, 900.0, 400.0, 88.0),
            BallDockEdge::None
        );
    }

    #[test]
    fn expanded_bounds_chooses_side_and_clamps_y() {
        let screen = screen_1920();
        // 右侧空间不足，左侧足够：窗口向左扩展
        let bounds = expanded_bounds(&screen, 1804.0, 468.0, 88.0);
        assert_eq!(bounds.width, 392.0);
        assert_eq!(bounds.height, 320.0);
        assert_eq!((bounds.x, bounds.y), (1500, 468));
        assert_eq!((bounds.ball_x, bounds.ball_y), (304.0, 0.0));

        // 右侧空间足够：窗口位置不变
        let bounds = expanded_bounds(&screen, 800.0, 468.0, 88.0);
        assert_eq!((bounds.x, bounds.y), (800, 468));
        assert_eq!((bounds.ball_x, bounds.ball_y), (0.0, 0.0));

        // 底部越界：夹回 workArea 底部
        let bounds = expanded_bounds(&screen, 800.0, 900.0, 88.0);
        assert_eq!(bounds.y, 1040 - 320);

        // 两侧都不足 288：选择较大的一侧
        let narrow = MockScreen::single(500.0, 800.0);
        // 球放在中间：右空间 500-(212+88)=200，左 212 → 左侧更大 → 向左扩展
        let bounds = expanded_bounds(&narrow, 212.0, 100.0, 88.0);
        assert_eq!(bounds.width, 392.0);
        assert_eq!(bounds.x, 212 - (392 - 88));
    }

    #[test]
    fn panel_layout_matches_original_positioning_formulas() {
        assert_eq!(panel_height_formula(0), 134.0);
        assert_eq!(panel_height_formula(1), 134.0);
        assert_eq!(panel_height_formula(2), 204.0);
        assert_eq!(panel_height_formula(3), 274.0);
        assert_eq!(panel_height_formula(4), 286.0);
        assert_eq!(panel_top(320.0, 0.0, 3), 8.0);
        assert_eq!(panel_top(320.0, 100.0, 1), 100.0 - 24.0);
        assert_eq!(panel_top(320.0, 300.0, 3), 320.0 - 274.0 - 8.0);

        // 展开后：窗口 392 宽，球在 x=304，右侧空间 0，左侧 304 -> 面板在球左边
        assert_eq!(panel_left(392.0, 304.0, 88.0), 16.0);
        // 右侧空间足够 -> 面板在球右边
        assert_eq!(panel_left(392.0, 0.0, 88.0), 100.0);

        let panel = build_panel_layout(392.0, 320.0, 304.0, 0.0, 88.0, 3);
        assert_eq!(panel.rect.left(), 16.0);
        assert_eq!(panel.rect.top(), 8.0);
        assert_eq!(panel.rows.len(), 3);
        assert_eq!(panel.rows[0].left(), 22.0);
        assert_eq!(panel.rows[0].top(), 8.0 + 49.0 + 6.0);
        assert_eq!(panel.rows[0].width(), 264.0);
        assert_eq!(panel.rows[0].height(), 55.0);
        assert_eq!(panel.rows[1].top() - panel.rows[0].top(), 55.0);
        assert_eq!(panel.open_button.right(), panel.rect.right() - 14.0);

        let empty = build_panel_layout(392.0, 320.0, 304.0, 0.0, 88.0, 0);
        assert!(empty.rows.is_empty());
        assert_eq!(
            empty.rect.height(),
            PANEL_HEADER_H + 1.0 + panel_empty_body_height() + 1.0 + PANEL_FOOTER_H
        );
    }

    #[test]
    fn hover_timers_expand_after_280_and_collapse_after_260() {
        let mut timers = HoverTimers::default();
        timers.on_enter(false, false, 1000);
        assert_eq!(timers.poll(1279), None);
        assert_eq!(timers.poll(1280), Some(HoverEvent::Expand));
        assert_eq!(timers.next_deadline(), None);

        // 展开时进入不重新计时
        timers.on_enter(true, false, 2000);
        assert_eq!(timers.next_deadline(), None);
        // 离开后 260ms 收起
        timers.on_leave(true, 2000);
        assert_eq!(timers.poll(2259), None);
        assert_eq!(timers.poll(2260), Some(HoverEvent::Collapse));

        // 折叠状态离开只取消展开计时
        timers.on_enter(false, false, 3000);
        timers.on_leave(false, 3100);
        assert_eq!(timers.next_deadline(), None);
        assert_eq!(timers.poll(4000), None);

        // 拖动中进入不安排展开
        timers.on_enter(false, true, 5000);
        assert_eq!(timers.next_deadline(), None);
    }

    fn initialized_state(dock: BallDockEdge, size: i64, pos: (i64, i64)) -> BallState {
        let mut state = BallState::default();
        state.visible = true;
        state.size_setting = size;
        state.dock = dock;
        state.initialized = true;
        state.saved_pos = Some(pos);
        state.window_pos = pos;
        state.collapsed_pos = pos;
        let s = current_ball_size(size, dock) as f32;
        state.window_size = (s, s);
        state
    }

    #[test]
    fn initialize_clamps_and_snaps_saved_position() {
        let screen = screen_1920();
        let mut state = BallState::default();
        state.apply_settings(&BallSettings {
            visible: true,
            x: None,
            y: None,
            size: 88,
            dock: BallDockEdge::None,
        });
        assert!(state.visible && !state.initialized);
        state.initialize(&screen);
        assert_eq!(state.window_pos, (1804, 468));
        assert_eq!(state.window_size, (88.0, 88.0));
        assert_eq!(
            state.take_persist(),
            Some(BallPersist {
                x: 1804,
                y: 468,
                dock: BallDockEdge::None
            })
        );

        // 停靠右侧：使用缩小尺寸并吸附
        let mut docked = BallState::default();
        docked.apply_settings(&BallSettings {
            visible: true,
            x: Some(100),
            y: Some(200),
            size: 88,
            dock: BallDockEdge::Right,
        });
        docked.initialize(&screen);
        assert_eq!(docked.window_size, (55.0, 55.0));
        assert_eq!(docked.window_pos, (1865, 200));
        assert_eq!(
            docked.take_persist(),
            Some(BallPersist {
                x: 1865,
                y: 200,
                dock: BallDockEdge::Right
            })
        );
    }

    #[test]
    fn expand_and_collapse_update_window_geometry_and_persist() {
        let screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (1804, 468));
        state.expand(&screen);
        assert!(state.expanded);
        assert_eq!(state.window_pos, (1500, 468));
        assert_eq!(state.window_size, (392.0, 320.0));
        assert_eq!(state.ball_offset, (304.0, 0.0));
        assert_eq!(state.take_persist(), None);

        state.collapse(&screen);
        assert!(!state.expanded);
        assert_eq!(state.window_pos, (1804, 468));
        assert_eq!(state.window_size, (88.0, 88.0));
        assert_eq!(
            state.take_persist(),
            Some(BallPersist {
                x: 1804,
                y: 468,
                dock: BallDockEdge::None
            })
        );
    }

    #[test]
    fn update_size_keeps_center_for_floating_and_snaps_for_docked() {
        let screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (100, 100));
        state.apply_settings(&BallSettings {
            visible: true,
            x: Some(100),
            y: Some(100),
            size: 104,
            dock: BallDockEdge::None,
        });
        assert!(state.pending_resize);
        state.pending_resize = false;
        state.update_size(&screen);
        assert_eq!(state.window_size, (104.0, 104.0));
        assert_eq!(state.window_pos, (92, 92));
        assert_eq!(
            state.take_persist(),
            Some(BallPersist {
                x: 92,
                y: 92,
                dock: BallDockEdge::None
            })
        );

        // 停靠左侧时更新大小：保持贴边，尺寸为 104 * 0.62 = 64
        let mut docked = initialized_state(BallDockEdge::Left, 88, (0, 200));
        docked.apply_settings(&BallSettings {
            visible: true,
            x: Some(0),
            y: Some(200),
            size: 104,
            dock: BallDockEdge::Left,
        });
        assert!(docked.pending_resize);
        docked.pending_resize = false;
        docked.update_size(&screen);
        assert_eq!(docked.window_size, (64.0, 64.0));
        assert_eq!(docked.window_pos, (0, 200));

        // 展开状态下改大小：先按新尺寸/停靠收起
        let mut expanded = initialized_state(BallDockEdge::None, 88, (1804, 468));
        expanded.expand(&screen);
        expanded.apply_settings(&BallSettings {
            visible: true,
            x: None,
            y: None,
            size: 104,
            dock: BallDockEdge::None,
        });
        expanded.pending_resize = false;
        expanded.update_size(&screen);
        assert!(!expanded.expanded);
        assert_eq!(expanded.window_size, (104.0, 104.0));
        assert_eq!(expanded.window_pos, (1804, 468));
    }

    #[test]
    fn drag_requires_4px_and_docks_or_restores_size_on_release() {
        let mut screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (1804, 468));
        // 光标位于球中心偏内
        screen.cursor = BallPoint { x: 1848.0, y: 512.0 };
        state.drag_begin(&screen, false, 0);
        assert!(state.drag.is_some());

        // 小于 4px 不移动
        screen.cursor = BallPoint { x: 1850.0, y: 512.0 };
        state.drag_tick(&screen);
        assert_eq!(state.window_pos, (1804, 468));
        assert!(!state.drag.as_ref().unwrap().moved);

        // 达到阈值后跟随光标
        screen.cursor = BallPoint { x: 1853.0, y: 514.0 };
        state.drag_tick(&screen);
        assert!(state.drag.as_ref().unwrap().moved);
        assert_eq!(state.window_pos, (1809, 470));

        // 松手贴近右边缘（窗口右边缘距 1920 为 17px <= 28）
        screen.cursor = BallPoint { x: 1919.0, y: 700.0 };
        state.drag_tick(&screen);
        // 现在窗口位置 x = 1919 - 44 = 1875，右边缘 1963 超出；findDockEdge 使用光标距离右边缘 1px => Right
        state.finish_drag(&screen, 100);
        assert_eq!(state.dock, BallDockEdge::Right);
        assert_eq!(state.window_size, (55.0, 55.0));
        assert_eq!(state.window_pos.0, 1865);
        let persisted = state.take_persist().expect("persist after drag");
        assert_eq!(persisted.dock, BallDockEdge::Right);
        assert_eq!(persisted.x, 1865);

        // 从停靠状态拖离：恢复 88px，并以旧中心居中
        screen.cursor = BallPoint { x: 1900.0, y: 500.0 };
        state.drag_begin(&screen, false, 200);
        screen.cursor = BallPoint { x: 1000.0, y: 400.0 };
        state.drag_tick(&screen);
        let (dragged_x, dragged_y) = state.window_pos;
        state.finish_drag(&screen, 300);
        assert_eq!(state.dock, BallDockEdge::None);
        assert_eq!(state.window_size, (88.0, 88.0));
        // 以旧 55px 中心居中放大到 88px：偏移 -16.5px
        let expected_x = js_round(dragged_x as f64 + 55.0 / 2.0 - 44.0) as i64;
        let expected_y = js_round(dragged_y as f64 + 55.0 / 2.0 - 44.0) as i64;
        assert_eq!(state.window_pos, (expected_x, expected_y));
        let persisted = state.take_persist().expect("persist after undock");
        assert_eq!(persisted.dock, BallDockEdge::None);
    }

    #[test]
    fn drag_uses_press_origin_when_cursor_already_moved() {
        let mut screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (1804, 468));
        // 按下发生在球内 (1848, 512)，但处理帧时物理光标已移到 (1900, 600)
        let press = BallPoint { x: 1848.0, y: 512.0 };
        screen.cursor = BallPoint { x: 1900.0, y: 600.0 };
        state.drag_begin_at(&screen, false, 100, press);
        state.drag_tick(&screen);
        assert_eq!(state.window_pos, (1856, 556));
        assert!(state.drag.as_ref().unwrap().moved);
    }

    #[test]
    fn click_without_drag_toggles_expand_and_press_while_expanded_collapses() {
        let mut screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (800, 468));
        screen.cursor = BallPoint { x: 844.0, y: 512.0 };
        state.drag_begin(&screen, false, 0);
        state.finish_drag(&screen, 50);
        assert!(state.expanded, "单击折叠小球应展开");

        // 再次按下（was_expanded=true）会先收起，松开未移动不再展开
        screen.cursor = BallPoint { x: 844.0, y: 512.0 };
        state.drag_begin(&screen, true, 100);
        assert!(!state.expanded);
        state.finish_drag(&screen, 150);
        assert!(!state.expanded);

        // 拖动后松手不会触发展开
        screen.cursor = BallPoint { x: 844.0, y: 512.0 };
        state.drag_begin(&screen, false, 200);
        screen.cursor = BallPoint { x: 850.0, y: 520.0 };
        state.drag_tick(&screen);
        state.finish_drag(&screen, 250);
        assert!(!state.expanded);
    }

    #[test]
    fn drag_safety_expires_after_15_seconds() {
        let screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::None, 88, (800, 468));
        state.drag_begin(&screen, false, 1000);
        assert!(!state.drag.as_ref().unwrap().expired(15_999));
        assert!(state.drag.as_ref().unwrap().expired(16_000));
    }

    #[test]
    fn reset_position_uses_primary_work_area_and_clears_dock() {
        let screen = screen_1920();
        let mut state = initialized_state(BallDockEdge::Right, 104, (1865, 100));
        state.expand(&screen);
        state.reset_position(&screen);
        assert_eq!(state.dock, BallDockEdge::None);
        assert!(!state.expanded);
        let size = normal_ball_size(104);
        assert_eq!(state.window_size, (size as f32, size as f32));
        let fallback = default_ball_position(&screen, size);
        assert_eq!(
            state.window_pos,
            (fallback.x as i64, fallback.y as i64)
        );
        assert_eq!(
            state.take_persist(),
            Some(BallPersist {
                x: fallback.x as i64,
                y: fallback.y as i64,
                dock: BallDockEdge::None
            })
        );
    }

    #[test]
    fn apply_settings_handles_visibility_and_resize_flags() {
        let mut state = BallState::default();
        let base = BallSettings {
            visible: true,
            x: None,
            y: None,
            size: 88,
            dock: BallDockEdge::None,
        };
        state.apply_settings(&base);
        assert!(state.visible);
        assert!(!state.initialized);

        let screen = screen_1920();
        state.initialize(&screen);
        assert_eq!(state.take_persist().unwrap().x, 1804);

        // 仅改大小 -> 标记 pending_resize
        state.apply_settings(&BallSettings {
            size: 96,
            ..base.clone()
        });
        assert!(state.pending_resize);
        assert_eq!(state.configured_size(), 96);

        // 隐藏 -> 清理展开/拖动/计时器并取消初始化
        state.expanded = true;
        state.hover.on_enter(false, false, 10);
        state.apply_settings(&BallSettings {
            visible: false,
            ..base.clone()
        });
        assert!(!state.visible);
        assert!(!state.initialized);
        assert!(!state.expanded);
        assert!(state.drag.is_none());
        assert_eq!(state.hover.next_deadline(), None);

        // 再次显示：按设置中的位置重建
        state.apply_settings(&BallSettings {
            visible: true,
            x: Some(300),
            y: Some(200),
            size: 96,
            dock: BallDockEdge::None,
        });
        assert!(state.visible);
        assert!(!state.initialized);
        state.initialize(&screen);
        assert_eq!(state.window_pos, (300, 200));
        assert_eq!(state.window_size, (96.0, 96.0));
    }

    #[test]
    fn context_menu_entries_and_commands_match_original() {
        let labels: Vec<_> = BALL_CONTEXT_MENU
            .iter()
            .map(|entry| match entry {
                BallMenuEntry::Separator => "---",
                BallMenuEntry::Item(_, label) => *label,
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                "打开主界面",
                "添加任务",
                "设置",
                "---",
                "隐藏浮球",
                "---",
                "退出 TaskMind",
            ]
        );
        assert_eq!(BallCommand::OpenMain.menu_id(), 1);
        assert_eq!(BallCommand::AddTask.menu_id(), 2);
        assert_eq!(BallCommand::Settings.menu_id(), 3);
        assert_eq!(BallCommand::HideBall.menu_id(), 4);
        assert_eq!(BallCommand::Quit.menu_id(), 5);
        for command in [
            BallCommand::OpenMain,
            BallCommand::AddTask,
            BallCommand::Settings,
            BallCommand::HideBall,
            BallCommand::Quit,
        ] {
            assert_eq!(BallCommand::from_menu_id(command.menu_id()), Some(command));
        }
        assert_eq!(BallCommand::from_menu_id(0), None);
        assert_eq!(BallCommand::from_menu_id(99), None);
        assert_eq!(BallCommand::OpenMain.action(), Action::OpenMain);
        assert_eq!(BallCommand::AddTask.action(), Action::OpenAddTask);
        assert_eq!(BallCommand::Settings.action(), Action::OpenSettings);
        assert_eq!(BallCommand::HideBall.action(), Action::HideBall);
        assert_eq!(BallCommand::Quit.action(), Action::Quit);
    }
}
