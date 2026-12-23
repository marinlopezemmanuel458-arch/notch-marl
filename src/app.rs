//! Estado de la aplicación, entrada del usuario, acciones y persistencia.

use std::collections::VecDeque;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::{IntSize, Pixmap};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, COPYDATASTRUCT, RemoveClipboardFormatListener,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetWindowLongPtrW, KillTimer,
    PostMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TrackPopupMenu, GWL_EXSTYLE,
    MENU_ITEM_FLAGS, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_CLOSE, WS_EX_NOACTIVATE,
};

use crate::model::{
    now_unix, AppData, Mode, Note, NotificationKind, Phase, Settings, ShelfItem, ThemeId,
};
use crate::platform::{
    clipboard_read_text, clipboard_write_text, data_dir, file_name_of, local_now, wide, LocalNow,
    Presenter,
};
use crate::render::{Fonts, Icon, WIN_H, WIN_W};

use crate::worker::{ArtImage, QuickKind, Snapshot, SystemEvent, WorkerCmd};

// ---------------------------------------------------------------------------
// Tipos de interfaz
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleKey {
    Hover,
    Animations,
    Capture,
    Fullscreen,
    Clock24,
    Seconds,
    Autostart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputMode {
    LauncherAdd,
    PerfSearch,
    QuickActionAdd,
    WifiPassword,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickPanel {
    Wifi,
    Bluetooth,
    Project,
    Display,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Tab(usize),
    Collapse,
    PillClick,
    DismissIsland,
    NoteInput,
    NoteDelete(u64),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeekBar,
    VolumeBar,
    ToggleMute,
    ClipCopy(u64),
    ClipPin(u64),
    ClipDelete(u64),
    ClipClear,
    ShelfOpen(usize),
    ShelfReveal(usize),
    ShelfRemove(usize),
    ShelfClear,
    QuickActionRun(usize),
    QuickActionRemove(usize),
    QuickActionInput,
    QuickToggle(QuickKind),
    PanelOpen(QuickPanel),
    PanelClose,
    WifiRescan,
    WifiConnect(usize),
    WifiDisconnect,
    WifiSettings,
    WifiPasswordInput,
    BtScan,
    BtSettings,
    ProjectMode(u8),
    BrightnessBar,
    NotifRemove(u64),
    NotifClear,
    LaunchApp(usize),
    LauncherRemove(usize),
    RefreshWeather,
    PerfRefresh,
    PerfSelect(usize),
    PerfClear,
    PerfSearchInput,
    PerfBrowseExe,
    FocusStartPause,
    FocusReset,
    FocusSkip,
    FocusMinutes(u32),
    SetMode(Mode),
    SetTheme(ThemeId),
    SetTextScale(u16),
    SetCollapsedScale(u16),
    SetExpandedScale(u16),
    Toggle(ToggleKey),
}

#[derive(Clone, Copy, Debug)]
pub struct Hot {
    pub rect: Rect,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandKind {
    Volume,
    Brightness,
    Battery,
    BatteryLow,
    Caps,
    Clipboard,
    Focus,
    Shelf,
    Custom,
    Info,
}

#[derive(Clone, Debug)]
pub struct Island {
    pub kind: IslandKind,
    pub icon: Icon,
    pub title: String,
    pub body: String,
    pub progress: Option<f32>,
    pub width: f32,
}

impl Island {
    fn new(
        kind: IslandKind,
        icon: Icon,
        title: impl Into<String>,
        body: impl Into<String>,
        progress: Option<f32>,
        width: f32,
    ) -> Self {
        Self {
            kind,
            icon,
            title: title.into(),
            body: body.into(),
            progress,
            width,
        }
    }
}

#[derive(Default, Clone)]
pub struct RenderOut {
    pub seek_bar: Option<Rect>,
    pub volume_bar: Option<Rect>,
    pub brightness_bar: Option<Rect>,
    pub clip_list_rect: Option<Rect>,
    pub shelf_list_rect: Option<Rect>,
    pub launcher_list_rect: Option<Rect>,
    pub perf_list_rect: Option<Rect>,
    pub settings_list_rect: Option<Rect>,
    pub quick_tiles: Vec<(usize, Rect)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Drag {
    Volume,
    Seek,
    Brightness,
}

const TIMER_ID: usize = 1;
const HOTKEY_ID: i32 = 1;
const COPYDATA_NOTIFY: usize = 0x4E50;
const COPYDATA_QUIT: usize = 0x4E51;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const MAX_SHELF: usize = 40;
const ISLAND_MS: u64 = 2600;

/// Registro de depuración opcional (solo si `NOTCH_PILL_DEBUG` está definido).
fn dbg_log(msg: &str) {
    use std::io::Write;
    if std::env::var_os("NOTCH_PILL_DEBUG").is_none() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("notch-pill-debug.log"))
    {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() % 1_000_000)
            .unwrap_or(0);
        let _ = writeln!(f, "{ms} {msg}");
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    pub hwnd: HWND,
    pub cmd_tx: Sender<WorkerCmd>,
    pub snap_rx: Receiver<Snapshot>,

    pub scale: f32,
    pub pix: Pixmap,
    pub layer: Pixmap,
    pub fonts: Fonts,
    pub presenter: Presenter,
    pub dirty: bool,

    pub settings: Settings,
    pub data: AppData,
    pub now: LocalNow,
    pub snap: Snapshot,
    pub art: Option<(u64, Arc<Pixmap>)>,

    pub tab: usize,
    pub expanded: bool,
    pub pinned: bool,
    pub open_x: f32,
    pub island: Option<Island>,
    pub island_x: f32,
    island_until: Instant,
    queue: VecDeque<Island>,

    pub typing: bool,
    pub input: Option<String>,
    input_mode: InputMode,

    pub clip_scroll: usize,
    pub shelf_scroll: usize,
    pub notif_scroll: usize,
    pub quick_actions_scroll: usize,
    pub wifi_scroll: usize,
    pub quick_panel: Option<QuickPanel>,
    pub quick_tile_rects: Vec<(usize, Rect)>,
    wifi_pending_ssid: Option<String>,
    pub launcher_scroll: usize,
    pub perf_scroll: usize,
    pub settings_scroll: f32,
    pub perf_candidates: Vec<(String, String)>,
    pub perf_filter: String,
    pub cpu_hist: VecDeque<f32>,
    pub ram_hist: VecDeque<f32>,

    pub hot: Vec<Hot>,
    pub seek_bar: Option<Rect>,
    pub volume_bar: Option<Rect>,
    pub brightness_bar: Option<Rect>,
    pub clip_list_rect: Option<Rect>,
    pub shelf_list_rect: Option<Rect>,
    pub launcher_list_rect: Option<Rect>,
    pub perf_list_rect: Option<Rect>,
    pub settings_list_rect: Option<Rect>,

    mouse: (f32, f32),
    mouse_inside: bool,
    drag: Option<Drag>,

    own_clipboard: Option<String>,
    focus_last: Instant,
    last_tick: Instant,
    save_at: Option<Instant>,
    timer_fast: bool,
    pub blur: bool,
    pub region: Option<(i32, i32, i32, i32, i32, bool)>,
    pub autostart: bool,
    pub hover_reveal: bool,
    today: String,
}

fn run_detached(program: &str, args: &[&str]) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(program)
        .args(args)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn();
}

fn pick_exe_file(hwnd: HWND) -> Option<String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    unsafe {
        let mut file_buf = [0u16; 260];
        let filter: Vec<u16> = "Aplicaciones (*.exe)\0*.exe\0Todos los archivos (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "Seleccionar juego o app (.exe)\0".encode_utf16().collect();
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = PCWSTR(filter.as_ptr());
        ofn.lpstrFile = PWSTR(file_buf.as_mut_ptr());
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = PCWSTR(title.as_ptr());
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        let ok = GetOpenFileNameW(&mut ofn);
        if ok.as_bool() {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..len]);
            if path.is_empty() { None } else { Some(path) }
        } else {
            None
        }
    }
}

fn list_running_apps() -> Vec<(String, String)> {
    use std::os::windows::process::CommandExt;
    let mut out: Vec<(String, String)> = Vec::new();
    let Ok(res) = std::process::Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output() else { return out; };
    let text = String::from_utf8_lossy(&res.stdout);
    let mut seen = std::collections::BTreeSet::new();
    for line in text.lines() {
        let mut parts = line.trim().trim_matches('"').split("\",\"");
        if let Some(name) = parts.next() {
            let name = name.trim().to_string();
            if name.is_empty() || !name.to_lowercase().ends_with(".exe") { continue; }
            let lower = name.to_lowercase();
            if matches!(lower.as_str(), "svchost.exe"|"conhost.exe"|"dllhost.exe"|"runtimebroker.exe"|"backgroundtaskhost.exe"|"taskhostw.exe"|"sihost.exe"|"ctfmon.exe"|"fontdrvhost.exe"|"dwm.exe"|"services.exe"|"lsass.exe"|"wininit.exe"|"csrss.exe"|"smss.exe"|"system"|"registry"|"memory compression"|"searchhost.exe"|"startmenuexperiencehost.exe"|"shellexperiencehost.exe"|"textinputhost.exe"|"widgets.exe"|"widgetservice.exe"|"securityhealthsystray.exe"|"securityhealthservice.exe"|"audiodg.exe"|"spoolsv.exe"|"wlanext.exe") { continue; }
            if seen.insert(lower.clone()) {
                out.push((name.clone(), name));
            }
        }
    }
    out.sort_by(|a,b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}
impl App {
    pub fn is_perf_search_typing(&self) -> bool {
        self.typing && self.input_mode == InputMode::PerfSearch
    }
    pub fn is_launcher_typing(&self) -> bool {
        self.typing && self.input_mode == InputMode::LauncherAdd
    }
    pub fn is_quick_action_typing(&self) -> bool {
        self.typing && self.input_mode == InputMode::QuickActionAdd
    }
    pub fn is_wifi_password_typing(&self) -> bool {
        self.typing && self.input_mode == InputMode::WifiPassword
    }
    pub fn wifi_pending_ssid(&self) -> Option<&str> {
        self.wifi_pending_ssid.as_deref()
    }

    pub fn filtered_perf_candidates(&self) -> Vec<(String, String)> {
        let f = self.perf_filter.trim().to_lowercase();
        if f.is_empty() {
            return self.perf_candidates.clone();
        }
        self.perf_candidates
            .iter()
            .filter(|(n, _)| n.to_lowercase().contains(&f))
            .cloned()
            .collect()
    }

    pub fn new(
        hwnd: HWND,
        cmd_tx: Sender<WorkerCmd>,
        snap_rx: Receiver<Snapshot>,
        scale: f32,
        x: i32,
        y: i32,
    ) -> Self {
        let mut settings = load_settings();
        settings.break_minutes = settings.break_minutes.clamp(1, 60);
        if !matches!(settings.focus_minutes, 15 | 25 | 50) {
            settings.focus_minutes = 25;
        }
        let mut data = load_data();
        let now = local_now();
        let today = now.date_key();
        if data.focus.day != today {
            data.focus.completed_today = 0;
            data.focus.day = today.clone();
        }
        // Una sesión que quedó "en marcha" al cerrar se restaura en pausa.
        data.focus.running = false;
        if data.focus.total_ms == 0 {
            data.focus.total_ms = match data.focus.phase {
                Phase::Focus => settings.focus_minutes as u64 * 60_000,
                Phase::Break => settings.break_minutes as u64 * 60_000,
            };
        }
        if data.focus.remaining_ms > data.focus.total_ms {
            data.focus.remaining_ms = data.focus.total_ms;
        }
        if data.focus.remaining_ms == 0 {
            data.focus.remaining_ms = data.focus.total_ms;
        }
        if data.focus.total_ms == 0 {
            data.focus.total_ms = 25 * 60_000;
            data.focus.remaining_ms = data.focus.total_ms;
        }
        data.notes.truncate(200);
        data.shelf.truncate(MAX_SHELF);
        data.seed_launcher_defaults();
        data.seed_quick_actions_defaults();

        let pw = (WIN_W * scale).round() as u32;
        let ph = (WIN_H * scale).round() as u32;
        let presenter = Presenter::new(hwnd, x, y, pw, ph).expect("no se pudo crear la ventana por capas");
        let pix = Pixmap::new(pw, ph).expect("no se pudo crear el búfer de dibujo");
        let layer = Pixmap::new(pw, ph).expect("no se pudo crear la capa de contenido");
        let fonts = Fonts::load();

        let mut cpu_hist = VecDeque::new();
        let mut ram_hist = VecDeque::new();
        for _ in 0..24 {
            cpu_hist.push_back(0.0);
            ram_hist.push_back(0.0);
        }

        let now_i = Instant::now();
        let mut snap = Snapshot::default();
        snap.weather = crate::worker::WeatherSnapshot {
            temp_c: data.weather.temp_c,
            condition: data.weather.condition.clone(),
            location: data.weather.location.clone(),
            updated_at: data.weather.updated_at,
        };
        let _ = cmd_tx.send(WorkerCmd::SetPerfTarget(
            data.perf_target.as_ref().map(|t| t.name.clone()),
        ));
        Self {
            hwnd,
            cmd_tx,
            snap_rx,
            scale,
            pix,
            layer,
            fonts,
            presenter,
            dirty: true,
            settings,
            data,
            now,
            snap,
            art: None,
            tab: 0,
            expanded: false,
            pinned: false,
            open_x: 0.0,
            island: None,
            island_x: 0.0,
            island_until: now_i,
            queue: VecDeque::new(),
            typing: false,
            input: None,
            input_mode: InputMode::LauncherAdd,
            clip_scroll: 0,
            shelf_scroll: 0,
            notif_scroll: 0,
            quick_actions_scroll: 0,
            wifi_scroll: 0,
            quick_panel: None,
            quick_tile_rects: Vec::new(),
            wifi_pending_ssid: None,
            launcher_scroll: 0,
            perf_scroll: 0,
            settings_scroll: 0.0,
            perf_candidates: Vec::new(),
            perf_filter: String::new(),
            cpu_hist,
            ram_hist,
            hot: Vec::new(),
            seek_bar: None,
            volume_bar: None,
            brightness_bar: None,
            clip_list_rect: None,
            shelf_list_rect: None,
            launcher_list_rect: None,
            perf_list_rect: None,
            settings_list_rect: None,
            mouse: (-1000.0, -1000.0),
            mouse_inside: false,
            drag: None,
            own_clipboard: None,
            focus_last: now_i,
            last_tick: now_i,
            save_at: None,
            timer_fast: false,
            blur: false,
            region: None,
            autostart: crate::platform::autostart_enabled(),
            hover_reveal: false,
            today,
        }
    }

    pub fn init_window(&mut self) {
        unsafe {
            let _ = AddClipboardFormatListener(self.hwnd);
            let _ = RegisterHotKey(
                self.hwnd,
                HOTKEY_ID,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                'N' as u32,
            );
            SetTimer(self.hwnd, TIMER_ID, 200, None);
        }
        self.timer_fast = false;
        self.render();
    }

    // -----------------------------------------------------------------------
    // Persistencia
    // -----------------------------------------------------------------------

    fn settings_path() -> PathBuf {
        data_dir().join("settings.json")
    }

    fn data_path() -> PathBuf {
        data_dir().join("data.json")
    }

    pub fn save_settings(&mut self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
            write_atomic(&Self::settings_path(), &json);
        }
    }

    pub fn save_data(&mut self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.data) {
            write_atomic(&Self::data_path(), &json);
        }
    }

    fn schedule_save(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(350));
    }

    // -----------------------------------------------------------------------
    // Foco / Pomodoro
    // -----------------------------------------------------------------------

    pub fn focus_remaining_ms(&self) -> u64 {
        self.data.focus.remaining_ms
    }

    fn sync_focus_remaining(&mut self, now: Instant) {
        if self.data.focus.running {
            let elapsed = now.duration_since(self.focus_last).as_millis() as u64;
            if elapsed > 0 {
                self.focus_last = now;
                self.data.focus.remaining_ms = self.data.focus.remaining_ms.saturating_sub(elapsed);
            }
        }
    }

    fn tick_focus(&mut self, now: Instant) {
        if !self.data.focus.running {
            return;
        }
        let elapsed = now.duration_since(self.focus_last).as_millis() as u64;
        if elapsed == 0 {
            return;
        }
        self.focus_last = now;
        if elapsed >= self.data.focus.remaining_ms {
            self.data.focus.remaining_ms = 0;
            self.complete_phase();
        } else {
            self.data.focus.remaining_ms -= elapsed;
        }
        self.dirty = true;
    }

    fn complete_phase(&mut self) {
        let was_focus = self.data.focus.phase == Phase::Focus;
        let now = Instant::now();
        if was_focus {
            self.data.focus.completed_today += 1;
            self.data.focus.phase = Phase::Break;
            self.data.focus.total_ms = self.settings.break_minutes as u64 * 60_000;
            self.data.focus.remaining_ms = self.data.focus.total_ms;
            self.data.focus.running = true;
            self.focus_last = now;
            self.push_island(Island::new(
                IslandKind::Focus,
                Icon::Timer,
                "Enfoque completado",
                format!("Descanso de {} min", self.settings.break_minutes),
                None,
                400.0,
            ));
        } else {
            self.data.focus.phase = Phase::Focus;
            self.data.focus.total_ms = self.settings.focus_minutes as u64 * 60_000;
            self.data.focus.remaining_ms = self.data.focus.total_ms;
            self.data.focus.running = false;
            self.push_island(Island::new(
                IslandKind::Focus,
                Icon::Timer,
                "Descanso terminado",
                "Listo para otro enfoque",
                None,
                400.0,
            ));
        }
        self.save_data();
        self.dirty = true;
    }

    fn focus_toggle(&mut self) {
        let now = Instant::now();
        if self.data.focus.running {
            self.sync_focus_remaining(now);
            self.data.focus.running = false;
        } else {
            if self.data.focus.remaining_ms == 0 {
                self.data.focus.remaining_ms = self.data.focus.total_ms;
            }
            self.data.focus.running = true;
            self.focus_last = now;
        }
        self.schedule_save();
        self.dirty = true;
    }

    fn focus_reset(&mut self) {
        self.data.focus.running = false;
        self.data.focus.remaining_ms = self.data.focus.total_ms;
        self.focus_last = Instant::now();
        self.schedule_save();
        self.dirty = true;
    }

    fn focus_skip(&mut self) {
        self.data.focus.remaining_ms = 0;
        self.data.focus.running = true;
        self.focus_last = Instant::now();
        self.complete_phase();
    }

    // -----------------------------------------------------------------------
    // Islas
    // -----------------------------------------------------------------------

    fn push_island(&mut self, isl: Island) {
        // Historial de notificaciones (los indicadores transitorios no cuentan).
        if !matches!(isl.kind, IslandKind::Volume | IslandKind::Caps | IslandKind::Brightness) {
            let kind = match isl.kind {
                IslandKind::Clipboard => NotificationKind::Clipboard,
                IslandKind::Shelf => NotificationKind::Note,
                IslandKind::Focus => NotificationKind::Focus,
                IslandKind::Battery | IslandKind::BatteryLow => NotificationKind::Battery,
                _ => NotificationKind::Info,
            };
            self.data
                .add_notification(isl.title.clone(), isl.body.clone(), kind);
            self.save_data();
            self.dirty = true;
        }
        if self.expanded {
            if self.queue.len() < 8 {
                self.queue.push_back(isl);
            }
            return;
        }
        self.show_island(isl);
    }

    /// Arranca ya el temporizador rápido para que la animación no espere al
    /// siguiente tick lento (200 ms).
    fn ensure_fast_timer(&mut self) {
        if self.settings.animations && !self.timer_fast {
            self.timer_fast = true;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ID);
                SetTimer(self.hwnd, TIMER_ID, 15, None);
            }
        }
    }

    fn show_island(&mut self, isl: Island) {
        self.island = Some(isl);
        self.island_until = Instant::now() + Duration::from_millis(ISLAND_MS);
        if !self.settings.animations {
            self.island_x = 1.0;
        }
        self.ensure_fast_timer();
        self.dirty = true;
    }

    fn dismiss_island(&mut self) {
        self.island_until = Instant::now();
        if !self.settings.animations {
            self.island_x = 0.0;
            self.island = None;
            self.dirty = true;
        } else {
            self.ensure_fast_timer();
        }
    }

    // -----------------------------------------------------------------------
    // Panel
    // -----------------------------------------------------------------------

    fn open_panel(&mut self, pin: bool) {
        dbg_log(&format!("open_panel pin={pin}"));
        self.expanded = true;
        if pin {
            self.pinned = true;
        }
        if !self.settings.animations {
            self.open_x = 1.0;
            self.island_x = 0.0;
        }
        self.ensure_fast_timer();
        self.dirty = true;
    }

    fn collapse(&mut self) {
        dbg_log(&format!("collapse typing={}", self.typing));
        if self.typing {
            self.commit_note();
        }
        self.expanded = false;
        self.pinned = false;
        self.drag = None;
        if !self.settings.animations {
            self.open_x = 0.0;
        }
        self.ensure_fast_timer();
        self.schedule_save();
        self.dirty = true;
    }

    fn hit_action(&self, lx: f32, ly: f32) -> Option<Action> {
        for h in self.hot.iter().rev() {
            if h.rect.contains(lx, ly) {
                return Some(h.action);
            }
        }
        None
    }

    // -----------------------------------------------------------------------
    // Escritura de notas
    // -----------------------------------------------------------------------

    fn start_typing(&mut self, mode: InputMode) {
        if self.typing {
            // Si ya está escribiendo en otro modo, cambiar modo.
            self.input_mode = mode;
            self.input = Some(match mode {
                InputMode::PerfSearch => self.perf_filter.clone(),
                InputMode::LauncherAdd | InputMode::QuickActionAdd | InputMode::WifiPassword => String::new(),
            });
            self.dirty = true;
            return;
        }
        self.typing = true;
        self.input_mode = mode;
        self.input = Some(match mode {
            InputMode::PerfSearch => self.perf_filter.clone(),
            InputMode::LauncherAdd | InputMode::QuickActionAdd | InputMode::WifiPassword => String::new(),
        });
        self.pinned = true;
        self.expanded = true;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize));
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
        self.dirty = true;
    }

    fn end_typing(&mut self) {
        if !self.typing {
            return;
        }
        self.typing = false;
        self.input = None;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        }
        self.dirty = true;
    }

    fn commit_note(&mut self) {
        if !self.typing {
            return;
        }
        let text = self.input.take().unwrap_or_default().trim().to_string();
        let mode = self.input_mode;
        self.end_typing();
        if text.is_empty() {
            if mode == InputMode::PerfSearch {
                self.perf_filter.clear();
                self.dirty = true;
            }
            return;
        }

        if mode == InputMode::PerfSearch {
            // Usar el texto como nombre de proceso/app a monitorear (manual o desde búsqueda).
            let name = if text.to_lowercase().ends_with(".exe") {
                text.clone()
            } else {
                // Si coincide con un candidato visible, usar ese nombre exacto.
                let lower = text.to_lowercase();
                self.filtered_perf_candidates()
                    .into_iter()
                    .find(|(n, _)| n.to_lowercase() == lower)
                    .map(|(n, _)| n)
                    .unwrap_or_else(|| {
                        // permitir escribir "fortnite" -> "fortnite.exe" como intento útil
                        format!("{}.exe", text)
                    })
            };
            self.perf_filter = text;
            self.data.perf_target = Some(crate::model::PerfTarget { name: name.clone(), title: name.clone() });
            let _ = self.cmd_tx.send(WorkerCmd::SetPerfTarget(Some(name.clone())));
            self.save_data();
            self.push_island(Island::new(
                IslandKind::Info,
                Icon::Gauge,
                "Monitoreando",
                name,
                None,
                320.0,
            ));
            self.dirty = true;
            return;
        }

        if mode == InputMode::WifiPassword {
            if let Some(ssid) = self.wifi_pending_ssid.take() {
                let _ = self.cmd_tx.send(WorkerCmd::WifiJoin { ssid, password: Some(text) });
            }
            self.dirty = true;
            return;
        }

        if mode == InputMode::QuickActionAdd {
            let (name, command) = if let Some((n, c)) = text.split_once('|') {
                (n.trim().to_string(), c.trim().to_string())
            } else {
                (text.clone(), text.clone())
            };
            if command.is_empty() {
                return;
            }
            let id = self.data.new_id();
            self.data.quick_actions.push(crate::model::QuickAction {
                id,
                name: name.clone(),
                command,
            });
            self.save_data();
            self.push_island(Island::new(
                IslandKind::Info,
                Icon::Sliders,
                "Acceso agregado",
                name,
                None,
                320.0,
            ));
            self.dirty = true;
            return;
        }

        if self.tab == 4 {
            // Lanzador: "Nombre | ruta" o solo ruta/comando
            let (name, path) = if let Some((n, p)) = text.split_once('|') {
                (n.trim().to_string(), p.trim().to_string())
            } else {
                let p = text.clone();
                let name = std::path::Path::new(&p)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&p)
                    .to_string();
                (name, p)
            };
            if path.is_empty() {
                return;
            }
            let id = self.data.new_id();
            self.data.launcher.push(crate::model::LauncherItem { id, name: name.clone(), path: path.clone() });
            self.save_data();
            self.push_island(Island::new(
                IslandKind::Info,
                Icon::Apps,
                "App agregada",
                name,
                None,
                320.0,
            ));
            self.dirty = true;
            return;
        }

        let id = self.data.new_id();
        self.data.notes.push(Note {
            id,
            text: text.clone(),
            created: now_unix(),
        });
        if self.data.notes.len() > 200 {
            let excess = self.data.notes.len() - 200;
            self.data.notes.drain(0..excess);
        }
        self.save_data();
        self.push_island(Island::new(
            IslandKind::Info,
            Icon::Check,
            "Nota guardada",
            text,
            None,
            380.0,
        ));
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Mensajes de ventana
    // -----------------------------------------------------------------------

    pub fn on_mouse_move(&mut self, lparam: LPARAM) {
        let (lx, ly) = self.client_to_logical(lparam);
        self.mouse = (lx, ly);
        if self.snap.browser_active && !self.hover_reveal {
            self.hover_reveal = true;
            self.dirty = true;
        }
        if !self.mouse_inside {
            self.mouse_inside = true;
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        if let Some(drag) = self.drag {
            match drag {
                Drag::Volume => self.apply_volume_at(lx),
                Drag::Seek => self.apply_seek_at(lx),
                Drag::Brightness => self.apply_brightness_at(lx),
            }
            return;
        }
        if !self.expanded
            && self.settings.open_on_hover
            && self.island_x < 0.2
            && self.hit_action(lx, ly) == Some(Action::PillClick)
        {
            self.open_panel(false);
        }
    }

    pub fn on_mouse_leave(&mut self) {
        dbg_log(&format!("mouse_leave expanded={} pinned={} drag={:?}", self.expanded, self.pinned, self.drag));
        self.mouse_inside = false;
        if self.hover_reveal {
            self.hover_reveal = false;
            self.dirty = true;
        }
        if self.drag.is_some() {
            return;
        }
        if self.expanded && !self.pinned && !self.typing {
            self.collapse();
        }
    }

    pub fn on_lbutton_down(&mut self, lparam: LPARAM) {
        let (lx, ly) = self.client_to_logical(lparam);
        self.mouse = (lx, ly);
        dbg_log(&format!("ldown lx={lx:.1} ly={ly:.1} expanded={} pinned={} hit={:?}", self.expanded, self.pinned, self.hit_action(lx, ly)));
        if self.typing {
            let hit = self.hit_action(lx, ly);
            if hit == Some(Action::NoteInput)
                || hit == Some(Action::PerfSearchInput)
                || hit == Some(Action::QuickActionInput)
                || hit == Some(Action::WifiPasswordInput)
            {
                return;
            }
            // Si clickea "Buscar .exe" dejamos que el dispatch lo maneje (hará commit/end si hace falta).
            if hit != Some(Action::PerfBrowseExe) {
                self.commit_note();
            }
        }
        let Some(action) = self.hit_action(lx, ly) else {
            // Un clic en una zona muerta del panel lo fija (si se abrió por hover).
            if self.expanded && !self.pinned {
                self.pinned = true;
                dbg_log("pinned by background click");
            }
            return;
        };
        match action {
            Action::VolumeBar => {
                self.drag = Some(Drag::Volume);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_volume_at(lx);
            }
            Action::MediaSeekBar => {
                self.drag = Some(Drag::Seek);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_seek_at(lx);
            }
            Action::BrightnessBar => {
                self.drag = Some(Drag::Brightness);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_brightness_at(lx);
            }
            other => self.dispatch(other),
        }
    }

    pub fn on_lbutton_up(&mut self) {
        if self.drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn on_rbutton_up(&mut self) {
        if self.typing {
            self.commit_note();
        }
        // El panel queda fijado mientras el menú contextual está abierto.
        if self.expanded {
            self.pinned = true;
        }
        if self.expanded && self.tab == 3 && self.quick_panel.is_none() {
            if let Some(i) = self.quick_tile_at(self.mouse.0, self.mouse.1) {
                self.show_tile_menu(i);
                return;
            }
        }
        self.show_context_menu();
    }

    fn quick_tile_at(&self, lx: f32, ly: f32) -> Option<usize> {
        self.quick_tile_rects
            .iter()
            .rev()
            .find(|(_, r)| r.contains(lx, ly))
            .map(|(i, _)| *i)
    }

    fn show_tile_menu(&mut self, index: usize) {
        let name = self
            .data
            .quick_actions
            .get(index)
            .map(|q| q.name.clone())
            .unwrap_or_default();
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let label = format!("Quitar “{}”", name);
            let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(wide(&label).as_ptr()));
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            if cmd == 1 && index < self.data.quick_actions.len() {
                self.data.quick_actions.remove(index);
                self.save_data();
                self.dirty = true;
            }
        }
    }

    pub fn on_wheel(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let delta = (((wparam.0 >> 16) & 0xFFFF) as i16) as i32;
        if delta == 0 {
            return;
        }
        let steps = delta as f32 / 120.0;
        let mut pt = POINT {
            x: ((lparam.0 & 0xFFFF) as i16) as i32,
            y: (((lparam.0 >> 16) & 0xFFFF) as i16) as i32,
        };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let lx = pt.x as f32 / self.scale;
        let ly = pt.y as f32 / self.scale;

        if self.expanded {
            let down = steps < 0.0;
            if self.tab == 2 && self.clip_list_rect.map(|r| r.contains(lx, ly)).unwrap_or(false) {
                let max_scroll = self.data.clips.len().saturating_sub(5);
                let cur = self.clip_scroll.min(max_scroll);
                self.clip_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 3 && self.quick_panel == Some(QuickPanel::Wifi) {
                let visible = if self.is_wifi_password_typing() { 3 } else { 4 };
                let max_scroll = self.snap.wifi.networks.len().saturating_sub(visible);
                let cur = self.wifi_scroll.min(max_scroll);
                self.wifi_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 3 && self.quick_panel == Some(QuickPanel::Bluetooth) {
                let max_scroll = self.snap.bt.devices.len().saturating_sub(5);
                let cur = self.wifi_scroll.min(max_scroll);
                self.wifi_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 3 && self.quick_panel.is_some() {
                // Subpaneles sin lista (Proyectar / Pantalla / Sonido): la rueda no hace nada.
            } else if self.tab == 3 {
                // Cuadrícula de 3 columnas, 3 filas visibles.
                let cells = self.data.quick_actions.len();
                let rows = (cells + 2) / 3;
                let max_scroll = rows.saturating_sub(3);
                let cur = self.quick_actions_scroll.min(max_scroll);
                self.quick_actions_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 4 && self.launcher_list_rect.map(|r| r.contains(lx, ly)).unwrap_or(true) {
                let max_scroll = self.data.launcher.len().saturating_sub(8);
                let cur = self.launcher_scroll.min(max_scroll);
                self.launcher_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 5 && self.perf_list_rect.map(|r| r.contains(lx, ly)).unwrap_or(true) {
                let max_scroll = self.filtered_perf_candidates().len().saturating_sub(6);
                let cur = self.perf_scroll.min(max_scroll);
                self.perf_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 7 {
                let max_scroll = self.data.notifications.len().saturating_sub(4);
                let cur = self.notif_scroll.min(max_scroll);
                self.notif_scroll = if down { (cur + 1).min(max_scroll) } else { cur.saturating_sub(1) };
                self.dirty = true;
            } else if self.tab == 8 {
                let max_scroll = 48.0f32;
                let delta_px = -steps * 28.0;
                self.settings_scroll = (self.settings_scroll + delta_px).clamp(0.0, max_scroll);
                self.dirty = true;
            } else {
                if self.typing {
                    self.end_typing();
                }
                const TABS: usize = 9;
                let step = if down { 1 } else { TABS - 1 };
                self.tab = (self.tab + step) % TABS;
                self.dirty = true;
            }
        } else if self.island.is_none() {
            let _ = self.cmd_tx.send(WorkerCmd::VolumeDelta(steps * 0.05));
        }
    }

    pub fn on_char(&mut self, ch: u32) {
        if !self.typing {
            return;
        }
        match ch {
            0x08 => {
                if let Some(input) = self.input.as_mut() {
                    input.pop();
                }
                if self.input_mode == InputMode::PerfSearch {
                    self.perf_filter = self.input.clone().unwrap_or_default();
                }
                self.dirty = true;
            }
            0x0D => {
                self.commit_note();
            }
            0x1B => {
                if self.input_mode == InputMode::PerfSearch {
                    self.perf_filter.clear();
                }
                if self.input_mode == InputMode::WifiPassword {
                    self.wifi_pending_ssid = None;
                }
                self.input = Some(String::new());
                self.end_typing();
            }
            c if c >= 0x20 && c != 0x7F => {
                if let Some(ch) = char::from_u32(c) {
                    if let Some(input) = self.input.as_mut() {
                        if input.chars().count() < 160 {
                            input.push(ch);
                        }
                    }
                }
                if self.input_mode == InputMode::PerfSearch {
                    self.perf_filter = self.input.clone().unwrap_or_default();
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    pub fn on_keydown(&mut self, vk: u32) {
        if vk == 0x1B {
            if self.typing {
                if self.input_mode == InputMode::WifiPassword {
                    self.wifi_pending_ssid = None;
                }
                self.end_typing();
            } else if self.quick_panel.is_some() {
                self.quick_panel = None;
                self.dirty = true;
            } else if self.expanded && self.pinned {
                self.collapse();
            }
        }
    }

    pub fn on_kill_focus(&mut self) {
        if self.typing {
            self.commit_note();
        }
    }

    pub fn on_hotkey(&mut self) {
        if self.expanded && self.pinned {
            self.collapse();
        } else {
            self.open_panel(true);
        }
    }

    pub fn on_clipboard_update(&mut self) {
        let Some(text) = clipboard_read_text() else {
            return;
        };
        if let Some(own) = self.own_clipboard.clone() {
            if own == text {
                self.own_clipboard = None;
                return;
            }
        }
        if text.trim().is_empty() {
            return;
        }
        let text: String = text.chars().take(20_000).collect();
        let is_new = self.data.add_clip(text.clone());
        self.save_data();
        self.dirty = true;
        let collapsed = !self.expanded;
        if is_new || collapsed || self.tab != 2 {
            let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let preview = preview_chars(&flat, 46);
            self.push_island(Island::new(
                IslandKind::Clipboard,
                Icon::Clipboard,
                "Copiado al portapapeles",
                preview,
                None,
                400.0,
            ));
        }
    }

    pub fn on_drop_files(&mut self, hdrop: HDROP) {
        let mut added: Vec<String> = Vec::new();
        unsafe {
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let n = DragQueryFileW(hdrop, i, Some(&mut buf));
                if n == 0 {
                    continue;
                }
                let path = String::from_utf16_lossy(&buf[..n as usize]);
                if path.is_empty() {
                    continue;
                }
                if self.data.shelf.iter().any(|s| s.path == path) {
                    continue;
                }
                self.data.shelf.insert(
                    0,
                    ShelfItem {
                        path: path.clone(),
                        added: now_unix(),
                    },
                );
                added.push(file_name_of(&path));
            }
            DragFinish(hdrop);
        }
        if self.data.shelf.len() > MAX_SHELF {
            self.data.shelf.truncate(MAX_SHELF);
        }
        if added.is_empty() {
            return;
        }
        self.save_data();
        self.dirty = true;
        let (title, body) = if added.len() == 1 {
            ("Añadido a la bandeja".to_string(), added[0].clone())
        } else {
            (
                format!("{} archivos añadidos", added.len()),
                format!("{} y {} más", added[0], added.len() - 1),
            )
        };
        self.push_island(Island::new(
            IslandKind::Shelf,
            Icon::Folder,
            title,
            body,
            None,
            380.0,
        ));
    }

    /// Devuelve `true` si el mensaje se procesó.
    pub fn on_copy_data(&mut self, lparam: isize) -> bool {
        unsafe {
            if lparam == 0 {
                return false;
            }
            let cds = &*(lparam as *const COPYDATASTRUCT);
            if cds.dwData == COPYDATA_QUIT {
                let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return true;
            }
            if cds.dwData != COPYDATA_NOTIFY {
                return false;
            }
            if cds.lpData.is_null() || cds.cbData < 2 {
                return true;
            }
            let units = cds.cbData as usize / 2;
            let slice = std::slice::from_raw_parts(cds.lpData as *const u16, units);
            let raw = String::from_utf16_lossy(slice);
            let mut parts = raw.split('\0');
            let title = parts.next().unwrap_or("").trim();
            let body = parts.next().unwrap_or("").trim();
            let title = if title.is_empty() { "Notificación" } else { title };
            let body = if body.is_empty() { " " } else { body };
            self.push_island(Island::new(
                IslandKind::Custom,
                Icon::Bell,
                title,
                body,
                None,
                400.0,
            ));
            true
        }
    }

    pub fn on_updates(&mut self) {
        while let Ok(snap) = self.snap_rx.try_recv() {
            self.apply_snapshot(snap);
        }
    }

    fn apply_snapshot(&mut self, snap: Snapshot) {
        // Portada
        if snap.media.art_id != self.snap.media.art_id || (self.art.is_none() && snap.art.is_some()) {
            self.art = snap
                .art
                .as_ref()
                .and_then(|art| pixmap_from_art(art).map(|p| (snap.media.art_id, Arc::new(p))));
        }
        // Historiales
        if (snap.cpu - self.snap.cpu).abs() > 0.0005 || snap.mem_used_gb != self.snap.mem_used_gb {
            self.cpu_hist.push_back(snap.cpu.clamp(0.0, 1.0));
            if self.cpu_hist.len() > 48 {
                self.cpu_hist.pop_front();
            }
            let ratio = if snap.mem_total_gb > 0.0 {
                (snap.mem_used_gb / snap.mem_total_gb).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.ram_hist.push_back(ratio);
            if self.ram_hist.len() > 48 {
                self.ram_hist.pop_front();
            }
        }

        // Avisos del sistema
        let events = snap.events.clone();
        if (snap.volume - self.snap.volume).abs() > 0.001 || snap.muted != self.snap.muted {
            dbg_log(&format!("apply_snapshot vol={:.2} muted={}", snap.volume, snap.muted));
        }
        // Persistir clima cuando llega uno nuevo
        if snap.weather.updated_at > 0 && snap.weather != self.snap.weather {
            self.data.weather.temp_c = snap.weather.temp_c;
            self.data.weather.condition = snap.weather.condition.clone();
            self.data.weather.location = snap.weather.location.clone();
            self.data.weather.updated_at = snap.weather.updated_at;
            self.save_data();
        }
        self.snap = snap;
        self.dirty = true;

        for ev in events {
            match ev {
                SystemEvent::VolumeChanged { level, muted } => {
                    let pct = (level * 100.0).round() as i32;
                    self.push_island(Island::new(
                        IslandKind::Volume,
                        if muted { Icon::VolumeMute } else { Icon::Volume },
                        "Volumen",
                        if muted { "Silenciado".to_string() } else { format!("{}%", pct) },
                        Some(if muted { 0.0 } else { level.clamp(0.0, 1.0) }),
                        300.0,
                    ));
                }
                SystemEvent::BatteryPlugged { percent } => {
                    self.push_island(Island::new(
                        IslandKind::Battery,
                        Icon::Bolt,
                        "Cargador conectado",
                        format!("Batería al {}%", percent),
                        None,
                        380.0,
                    ));
                }
                SystemEvent::BatteryUnplugged { percent } => {
                    self.push_island(Island::new(
                        IslandKind::Battery,
                        Icon::Battery,
                        "Cargador desconectado",
                        format!("Batería al {}%", percent),
                        None,
                        380.0,
                    ));
                }
                SystemEvent::BatteryLow { percent } => {
                    self.push_island(Island::new(
                        IslandKind::BatteryLow,
                        Icon::Battery,
                        "Batería baja",
                        format!("Queda {}% — conecta el cargador", percent),
                        None,
                        420.0,
                    ));
                }
                SystemEvent::CapsChanged { on } => {
                    self.push_island(Island::new(
                        IslandKind::Caps,
                        Icon::Keyboard,
                        "Bloq Mayús",
                        if on { "Activado" } else { "Desactivado" },
                        None,
                        300.0,
                    ));
                }
                SystemEvent::BrightnessChanged { level } => {
                    self.push_island(Island::new(
                        IslandKind::Brightness,
                        Icon::WeatherSun,
                        "Brillo",
                        format!("{level}%"),
                        Some(level as f32 / 100.0),
                        300.0,
                    ));
                }
                SystemEvent::Toast { app, title, body } => {
                    let t = if title.is_empty() { app.clone() } else { title };
                    let b = if body.is_empty() { app } else { body };
                    self.push_island(Island::new(
                        IslandKind::Custom,
                        Icon::Bell,
                        t,
                        b,
                        None,
                        420.0,
                    ));
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Tick / animaciones
    // -----------------------------------------------------------------------

    pub fn on_tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.1);
        self.last_tick = now;

        // Reloj
        let ln = local_now();
        if ln.second != self.now.second || ln.minute != self.now.minute || ln.day != self.now.day {
            self.now = ln;
            self.dirty = true;
            if self.now.date_key() != self.today {
                self.today = self.now.date_key();
                self.data.focus.completed_today = 0;
                self.data.focus.day = self.today.clone();
                self.schedule_save();
            }
        }

        // Enfoque
        self.tick_focus(now);

        // Animación del panel
        let anim = self.settings.animations;
        let speed = if anim { dt / 0.24 } else { 1.0 };
        let open_target = if self.expanded { 1.0 } else { 0.0 };
        if (self.open_x - open_target).abs() > 0.0001 {
            let step = speed.max(0.02);
            if self.open_x < open_target {
                self.open_x = (self.open_x + step).min(open_target);
            } else {
                self.open_x = (self.open_x - step).max(open_target);
            }
            self.dirty = true;
        }

        // Isla
        if self.island.is_some() {
            let want_show = !self.expanded && now < self.island_until;
            let isl_target = if want_show { 1.0 } else { 0.0 };
            if (self.island_x - isl_target).abs() > 0.0001 {
                let step = (speed * 1.25).max(0.02);
                if self.island_x < isl_target {
                    self.island_x = (self.island_x + step).min(isl_target);
                } else {
                    self.island_x = (self.island_x - step).max(isl_target);
                }
                self.dirty = true;
            }
            if isl_target == 0.0 && self.island_x <= 0.0001 {
                self.island = None;
                self.dirty = true;
            }
        }
        if self.island.is_none() && !self.expanded && self.island_x <= 0.0001 {
            if let Some(next) = self.queue.pop_front() {
                self.show_island(next);
            }
        }

        // Animación de ecualizador / portada en modo minimizado
        let music_anim = !self.expanded && self.snap.media.has_session && self.snap.media.playing;
        if music_anim {
            self.dirty = true;
        }

        // Guardado diferido
        if let Some(at) = self.save_at {
            if now >= at {
                self.save_at = None;
                self.save_data();
            }
        }

        // Temporizador rápido solo mientras haya animaciones / música en reproducción
        let animating = (self.open_x - open_target).abs() > 0.0001
            || (self.island.is_some() && (self.island_x - 0.0).abs() > 0.0001)
            || (self.island.is_some() && self.island_x < 1.0 && !self.expanded);
        let want_fast = (animating && anim) || music_anim;
        if want_fast != self.timer_fast {
            self.timer_fast = want_fast;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ID);
                SetTimer(self.hwnd, TIMER_ID, if want_fast { 15 } else { 200 }, None);
            }
        }

        if self.dirty {
            let t0 = Instant::now();
            self.render();
            if t0.elapsed().as_millis() > 30 {
                dbg_log(&format!("render took {}ms", t0.elapsed().as_millis()));
            }
        }
    }

    pub fn on_destroy(&mut self) {
        let now = Instant::now();
        self.sync_focus_remaining(now);
        self.save_settings();
        self.save_data();
        let _ = self.cmd_tx.send(WorkerCmd::Shutdown);
        unsafe {
            let _ = RemoveClipboardFormatListener(self.hwnd);
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let _ = KillTimer(self.hwnd, TIMER_ID);
        }
    }

    // -----------------------------------------------------------------------
    // Acciones
    // -----------------------------------------------------------------------

    fn dispatch(&mut self, action: Action) {
        match action {
            Action::Tab(i) => {
                dbg_log(&format!("tab -> {i}"));
                if self.typing {
                    self.end_typing();
                }
                self.tab = i.min(8);
                self.dirty = true;
            }
            Action::Collapse => self.collapse(),
            Action::PillClick => {
                if self.expanded {
                    self.pinned = true;
                } else {
                    if self.island.is_some() {
                        self.dismiss_island();
                    }
                    self.open_panel(true);
                }
            }
            Action::DismissIsland => self.dismiss_island(),
            Action::NoteInput => self.start_typing(InputMode::LauncherAdd),
            Action::PerfSearchInput => self.start_typing(InputMode::PerfSearch),
            Action::PerfBrowseExe => {
                if self.typing { self.end_typing(); }
                if let Some(path) = pick_exe_file(self.hwnd) {
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&path)
                        .to_string();
                    let name = if name.to_lowercase().ends_with(".exe") { name } else { format!("{}.exe", name) };
                    self.perf_filter = name.clone();
                    self.data.perf_target = Some(crate::model::PerfTarget { name: name.clone(), title: name.clone() });
                    let _ = self.cmd_tx.send(WorkerCmd::SetPerfTarget(Some(name.clone())));
                    self.save_data();
                    self.push_island(Island::new(
                        IslandKind::Info,
                        Icon::Gauge,
                        "Monitoreando",
                        name,
                        None,
                        320.0,
                    ));
                    self.dirty = true;
                }
            }
            Action::NoteDelete(id) => {
                self.data.notes.retain(|n| n.id != id);
                self.save_data();
                self.dirty = true;
            }
            Action::NotifRemove(id) => {
                self.data.notifications.retain(|n| n.id != id);
                self.save_data();
                self.dirty = true;
            }
            Action::NotifClear => {
                self.data.notifications.clear();
                self.notif_scroll = 0;
                self.save_data();
                self.dirty = true;
            }
            Action::MediaPrev => {
                let _ = self.cmd_tx.send(WorkerCmd::MediaPrev);
            }
            Action::MediaPlayPause => {
                let _ = self.cmd_tx.send(WorkerCmd::MediaToggle);
            }
            Action::MediaNext => {
                let _ = self.cmd_tx.send(WorkerCmd::MediaNext);
            }
            Action::MediaSeekBar | Action::VolumeBar => {}
            Action::ToggleMute => {
                let _ = self.cmd_tx.send(WorkerCmd::ToggleMute);
            }
            Action::ClipCopy(id) => {
                let Some(text) = self.data.clips.iter().find(|c| c.id == id).map(|c| c.text.clone()) else {
                    return;
                };
                self.own_clipboard = Some(text.clone());
                let ok = clipboard_write_text(&text);
                if !ok {
                    self.own_clipboard = None;
                    return;
                }
                self.dirty = true;
                let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let preview = preview_chars(&flat, 46);
                self.push_island(Island::new(
                    IslandKind::Clipboard,
                    Icon::Clipboard,
                    "Copiado al portapapeles",
                    preview,
                    None,
                    400.0,
                ));
            }
            Action::ClipPin(id) => {
                if let Some(item) = self.data.clips.iter_mut().find(|c| c.id == id) {
                    item.pinned = !item.pinned;
                }
                self.save_data();
                self.dirty = true;
            }
            Action::ClipDelete(id) => {
                self.data.clips.retain(|c| c.id != id);
                self.save_data();
                self.dirty = true;
            }
            Action::ClipClear => {
                self.data.clips.retain(|c| c.pinned);
                self.clip_scroll = 0;
                self.save_data();
                self.dirty = true;
            }
            Action::QuickActionRun(i) => {
                if let Some(item) = self.data.quick_actions.get(i) {
                    crate::platform::shell_open(&item.command);
                }
            }
            Action::QuickActionRemove(i) => {
                if i < self.data.quick_actions.len() {
                    self.data.quick_actions.remove(i);
                    self.save_data();
                    self.dirty = true;
                }
            }
            Action::QuickActionInput => self.start_typing(InputMode::QuickActionAdd),
            Action::QuickToggle(kind) => {
                let _ = self.cmd_tx.send(WorkerCmd::QuickToggle(kind));
            }
            Action::PanelOpen(kind) => {
                self.quick_panel = Some(kind);
                self.wifi_scroll = 0;
                match kind {
                    QuickPanel::Wifi => {
                        let _ = self.cmd_tx.send(WorkerCmd::WifiScan);
                    }
                    QuickPanel::Bluetooth => {
                        let _ = self.cmd_tx.send(WorkerCmd::BtScan);
                    }
                    _ => {}
                }
                self.dirty = true;
            }
            Action::PanelClose => {
                if self.typing && self.input_mode == InputMode::WifiPassword {
                    self.end_typing();
                }
                self.wifi_pending_ssid = None;
                self.quick_panel = None;
                self.dirty = true;
            }
            Action::BtScan => {
                let _ = self.cmd_tx.send(WorkerCmd::BtScan);
            }
            Action::BtSettings => {
                crate::platform::shell_open("ms-settings:bluetooth");
            }
            Action::ProjectMode(m) => {
                let arg = match m {
                    0 => "/internal",
                    1 => "/clone",
                    2 => "/extend",
                    _ => "/external",
                };
                run_detached("DisplaySwitch.exe", &[arg]);
                self.push_island(Island::new(
                    IslandKind::Info,
                    Icon::Projector,
                    "Proyectar",
                    match m {
                        0 => "Solo PC",
                        1 => "Duplicar",
                        2 => "Extender",
                        _ => "Solo segunda pantalla",
                    },
                    None,
                    300.0,
                ));
            }
            Action::BrightnessBar => {}
            Action::WifiRescan => {
                let _ = self.cmd_tx.send(WorkerCmd::WifiScan);
            }
            Action::WifiConnect(i) => {
                let Some(net) = self.snap.wifi.networks.get(i).cloned() else {
                    return;
                };
                if net.saved {
                    let _ = self.cmd_tx.send(WorkerCmd::WifiConnect(net.ssid));
                } else if !net.secured {
                    let _ = self.cmd_tx.send(WorkerCmd::WifiJoin { ssid: net.ssid, password: None });
                } else {
                    self.wifi_pending_ssid = Some(net.ssid);
                    self.start_typing(InputMode::WifiPassword);
                }
            }
            Action::WifiDisconnect => {
                let _ = self.cmd_tx.send(WorkerCmd::WifiDisconnect);
            }
            Action::WifiSettings => {
                crate::platform::shell_open("ms-settings:network-wifi");
            }
            Action::WifiPasswordInput => {
                if !self.typing {
                    self.start_typing(InputMode::WifiPassword);
                }
            }
            Action::ShelfOpen(i) => {
                if let Some(item) = self.data.shelf.get(i) {
                    crate::platform::shell_open(&item.path);
                }
            }
            Action::ShelfReveal(i) => {
                if let Some(item) = self.data.shelf.get(i) {
                    crate::platform::reveal_in_explorer(&item.path);
                }
            }
            Action::ShelfRemove(i) => {
                if i < self.data.shelf.len() {
                    self.data.shelf.remove(i);
                    self.save_data();
                    self.dirty = true;
                }
            }
            Action::ShelfClear => {
                self.data.shelf.clear();
                self.shelf_scroll = 0;
                self.save_data();
                self.dirty = true;
            }
            Action::LaunchApp(i) => {
                if let Some(item) = self.data.launcher.get(i) {
                    crate::platform::shell_open(&item.path);
                }
            }
            Action::LauncherRemove(i) => {
                if i < self.data.launcher.len() {
                    self.data.launcher.remove(i);
                    self.save_data();
                    self.dirty = true;
                }
            }
            Action::RefreshWeather => {
                let _ = self.cmd_tx.send(WorkerCmd::RefreshWeather);
                self.show_island(Island {
                    kind: IslandKind::Info,
                    icon: Icon::WeatherSun,
                    title: "Clima".to_string(),
                    body: "Actualizando…".to_string(),
                    progress: None,
                    width: 280.0,
                });
            }
            Action::PerfRefresh => {
                if self.typing && self.input_mode == InputMode::PerfSearch { self.end_typing(); }
                self.perf_candidates = list_running_apps();
                self.dirty = true;
            }
            Action::PerfSelect(i) => {
                if let Some((name, _)) = self.perf_candidates.get(i).cloned() {
                    if self.typing && self.input_mode == InputMode::PerfSearch { self.end_typing(); }
                    self.perf_filter = name.clone();
                    self.data.perf_target = Some(crate::model::PerfTarget { name: name.clone(), title: name.clone() });
                    let _ = self.cmd_tx.send(WorkerCmd::SetPerfTarget(Some(name)));
                    self.save_data();
                    self.dirty = true;
                }
            }
            Action::PerfClear => {
                if self.typing && self.input_mode == InputMode::PerfSearch { self.end_typing(); }
                self.data.perf_target = None;
                self.perf_filter.clear();
                let _ = self.cmd_tx.send(WorkerCmd::SetPerfTarget(None));
                self.snap.perf = crate::worker::PerfSnapshot::default();
                self.save_data();
                self.dirty = true;
            }
            Action::FocusStartPause => self.focus_toggle(),
            Action::FocusReset => self.focus_reset(),
            Action::FocusSkip => self.focus_skip(),
            Action::FocusMinutes(mins) => {
                self.settings.focus_minutes = mins;
                if self.data.focus.phase == Phase::Focus && !self.data.focus.running {
                    self.data.focus.total_ms = mins as u64 * 60_000;
                    self.data.focus.remaining_ms = self.data.focus.total_ms;
                }
                self.save_settings();
                self.schedule_save();
                self.dirty = true;
            }
            Action::SetMode(m) => {
                self.settings.mode = m;
                self.save_settings();
                self.dirty = true;
            }
            Action::SetTheme(t) => {
                self.settings.theme = t;
                self.save_settings();
                self.dirty = true;
            }
            Action::SetTextScale(pct) => {
                self.settings.text_scale_pct = pct.clamp(80, 140);
                self.save_settings();
                self.dirty = true;
            }
            Action::SetCollapsedScale(pct) => {
                self.settings.collapsed_scale_pct = pct.clamp(80, 130);
                self.save_settings();
                self.dirty = true;
            }
            Action::SetExpandedScale(pct) => {
                self.settings.expanded_scale_pct = pct.clamp(85, 115);
                self.save_settings();
                self.dirty = true;
            }
            Action::Toggle(key) => self.toggle(key),
        }
    }

    fn toggle(&mut self, key: ToggleKey) {
        if key == ToggleKey::Autostart {
            let want = !crate::platform::autostart_enabled();
            crate::platform::set_autostart(want);
            self.autostart = crate::platform::autostart_enabled();
            self.dirty = true;
            return;
        }
        let s = &mut self.settings;
        match key {
            ToggleKey::Hover => s.open_on_hover = !s.open_on_hover,
            ToggleKey::Animations => s.animations = !s.animations,
            ToggleKey::Capture => s.hide_from_capture = !s.hide_from_capture,
            ToggleKey::Fullscreen => s.fullscreen_autohide = !s.fullscreen_autohide,
            ToggleKey::Clock24 => s.clock_24h = !s.clock_24h,
            ToggleKey::Seconds => s.clock_seconds = !s.clock_seconds,
            ToggleKey::Autostart => {}
        }
        match key {
            ToggleKey::Animations => {
                if !self.settings.animations {
                    self.open_x = if self.expanded { 1.0 } else { 0.0 };
                    self.island_x = if self.island.is_some() && !self.expanded { 1.0 } else { 0.0 };
                }
            }
            ToggleKey::Capture => {
                crate::platform::set_capture_hidden(self.hwnd, self.settings.hide_from_capture);
            }
            _ => {}
        }
        self.save_settings();
        self.dirty = true;
    }

    fn apply_volume_at(&mut self, lx: f32) {
        let Some(bar) = self.volume_bar else { return };
        let frac = ((lx - bar.x) / bar.w).clamp(0.0, 1.0);
        self.snap.volume = frac;
        self.snap.muted = false;
        let _ = self.cmd_tx.send(WorkerCmd::SetVolume(frac));
        self.dirty = true;
    }

    fn apply_seek_at(&mut self, lx: f32) {
        let Some(bar) = self.seek_bar else { return };
        let frac = ((lx - bar.x) / bar.w).clamp(0.0, 1.0);
        if self.snap.media.duration_ms > 0 {
            self.snap.media.position_ms = (self.snap.media.duration_ms as f32 * frac) as u64;
        }
        let _ = self.cmd_tx.send(WorkerCmd::MediaSeek(frac));
        self.dirty = true;
    }

    fn apply_brightness_at(&mut self, lx: f32) {
        let Some(bar) = self.brightness_bar else { return };
        let frac = ((lx - bar.x) / bar.w).clamp(0.0, 1.0);
        self.snap.brightness = Some((frac * 100.0).round() as u32);
        let _ = self.cmd_tx.send(WorkerCmd::SetBrightness((frac * 100.0).round() as u32));
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Menú contextual
    // -----------------------------------------------------------------------

    fn show_context_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let open_label = if self.expanded { "Cerrar panel" } else { "Abrir panel" };
            let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(wide(open_label).as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let flag = |on: bool| -> MENU_ITEM_FLAGS {
                if on {
                    MF_CHECKED
                } else {
                    MENU_ITEM_FLAGS(0)
                }
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING | flag(self.settings.mode == Mode::Notch),
                10,
                PCWSTR(wide("Anclada al borde superior").as_ptr()),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING | flag(self.settings.mode == Mode::Island),
                11,
                PCWSTR(wide("Isla flotante").as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            if let Ok(sub) = CreatePopupMenu() {
                for (i, id) in ThemeId::ALL.iter().enumerate() {
                    let _ = AppendMenuW(
                        sub,
                        MF_STRING | flag(self.settings.theme == *id),
                        100 + i,
                        PCWSTR(wide(id.label()).as_ptr()),
                    );
                }
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    sub.0 as usize,
                    PCWSTR(wide("Tema").as_ptr()),
                );
            }
            if self.tab == 3 && self.quick_panel.is_none() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, 30, PCWSTR(wide("Agregar acceso rápido").as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 20, PCWSTR(wide("Salir").as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);

            match cmd {
                1 => {
                    if self.expanded {
                        self.collapse();
                    } else {
                        self.open_panel(true);
                    }
                }
                10 => self.dispatch(Action::SetMode(Mode::Notch)),
                11 => self.dispatch(Action::SetMode(Mode::Island)),
                30 => self.start_typing(InputMode::QuickActionAdd),
                20 => {
                    let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                c if (100..100 + ThemeId::ALL.len() as i32).contains(&c) => {
                    let id = ThemeId::ALL[(c - 100) as usize];
                    self.dispatch(Action::SetTheme(id));
                }
                _ => {}
            }
        }
    }

    // -----------------------------------------------------------------------
    // Auxiliares
    // -----------------------------------------------------------------------

    fn client_to_logical(&self, lparam: LPARAM) -> (f32, f32) {
        let x = ((lparam.0 & 0xFFFF) as i16) as i32;
        let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as i32;
        (x as f32 / self.scale, y as f32 / self.scale)
    }
}

// ---------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------

fn preview_chars(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_string()
    } else {
        let mut out: String = chars[..max.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    }
}

fn write_atomic(path: &PathBuf, content: &str) {
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, content).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn load_settings() -> Settings {
    std::fs::read_to_string(App::settings_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default()
}

fn load_data() -> AppData {
    std::fs::read_to_string(App::data_path())
        .ok()
        .and_then(|s| serde_json::from_str::<AppData>(&s).ok())
        .unwrap_or_default()
}

fn pixmap_from_art(art: &ArtImage) -> Option<Pixmap> {
    if art.pixels.len() != (art.w * art.h * 4) as usize {
        return None;
    }
    Pixmap::from_vec(
        art.pixels.clone(),
        IntSize::from_wh(art.w, art.h)?,
    )
}

// ---------------------------------------------------------------------------
// WndProc
// ---------------------------------------------------------------------------

pub unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, PostQuitMessage, WM_CHAR,
        WM_CLIPBOARDUPDATE, WM_COPYDATA, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND, WM_HOTKEY,
        WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_PAINT, WM_RBUTTONUP, WM_TIMER,
    };

    let ptr = GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA)
        as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;
    match msg {
        WM_MOUSEMOVE => {
            app.on_mouse_move(lparam);
            LRESULT(0)
        }
        WM_MOUSELEAVE_MSG => {
            app.on_mouse_leave();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            app.on_lbutton_down(lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            app.on_lbutton_up();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            app.on_rbutton_up();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            app.on_wheel(wparam, lparam);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ID {
                app.on_tick();
            }
            LRESULT(0)
        }
        WM_CHAR => {
            app.on_char(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            app.on_keydown(wparam.0 as u32);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            app.on_kill_focus();
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            app.on_clipboard_update();
            LRESULT(0)
        }
        WM_DROPFILES => {
            app.on_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_COPYDATA => LRESULT(app.on_copy_data(lparam.0) as isize),
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_ID as usize {
                app.on_hotkey();
            }
            LRESULT(0)
        }
        crate::worker::WM_APP_UPDATE => {
            app.on_updates();
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DESTROY => {
            app.on_destroy();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
