//! Hilo trabajador: medios (SMTC), audio (Core Audio), batería, CPU/RAM,
//! pantalla completa, Bloq Mayús y eventos del sistema.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, PostMessageW,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::core::HSTRING;
use windows::Devices::Bluetooth::BluetoothDevice;
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::{NetworkOperatorTetheringManager, TetheringOperationalState};
use windows::Storage::Streams::DataReader;
use windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY;

use crate::gpu::GpuMonitor;

pub const WM_APP_UPDATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

// ---------------------------------------------------------------------------
// Tipos compartidos con la interfaz
// ---------------------------------------------------------------------------

/// Portada ya decodificada, redimensionada y premultiplicada en RGBA.
pub struct ArtImage {
    pub w: u32,
    pub h: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone)]
pub struct MediaState {
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    pub art_id: u64,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            has_session: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            app: String::new(),
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            can_next: false,
            can_prev: false,
            can_seek: false,
            art_id: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub enum SystemEvent {
    VolumeChanged { level: f32, muted: bool },
    BatteryPlugged { percent: u8 },
    BatteryUnplugged { percent: u8 },
    BatteryLow { percent: u8 },
    CapsChanged { on: bool },
    BrightnessChanged { level: u32 },
    Toast { app: String, title: String, body: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeatherSnapshot {
    pub temp_c: i32,
    pub condition: String,
    pub location: String,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerfSnapshot {
    pub target_name: String,
    pub running: bool,
    pub cpu_pct: f32,
    pub mem_mb: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickKind {
    Wifi,
    Bluetooth,
    Airplane,
    BatterySaver,
    Notifications,
    Hotspot,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickSnapshot {
    pub wifi_on: bool,
    pub bt_on: bool,
    pub airplane_on: bool,
    pub battery_saver: bool,
    pub notifications_on: bool,
    pub hotspot_on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub secured: bool,
    pub saved: bool,
    pub signal: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BtSnapshot {
    pub devices: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiSnapshot {
    pub ssid: String,
    pub connected: bool,
    pub networks: Vec<WifiNetwork>,
}

#[derive(Clone)]
pub struct Snapshot {
    pub media: MediaState,
    pub art: Option<Arc<ArtImage>>,
    pub volume: f32,
    pub muted: bool,
    pub battery_percent: Option<u8>,
    pub battery_ac: bool,
    pub cpu: f32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub fullscreen: bool,
    pub browser_active: bool,
    pub events: Vec<SystemEvent>,
    pub weather: WeatherSnapshot,
    pub perf: PerfSnapshot,
    pub quick: QuickSnapshot,
    pub wifi: WifiSnapshot,
    pub bt: BtSnapshot,
    pub brightness: Option<u32>,
    pub toast_allowed: bool,
    pub audio_peak: f32,
    pub gpu_util: Option<f32>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            media: MediaState::default(),
            art: None,
            volume: 0.5,
            muted: false,
            battery_percent: None,
            battery_ac: true,
            cpu: 0.0,
            mem_used_gb: 0.0,
            mem_total_gb: 0.0,
            fullscreen: false,
            browser_active: false,
            events: Vec::new(),
            weather: WeatherSnapshot::default(),
            perf: PerfSnapshot::default(),
            quick: QuickSnapshot::default(),
            wifi: WifiSnapshot::default(),
            bt: BtSnapshot::default(),
            brightness: None,
            toast_allowed: false,
            audio_peak: 0.0,
            gpu_util: None,
        }
    }
}

pub enum WorkerCmd {
    VolumeDelta(f32),
    SetVolume(f32),
    ToggleMute,
    MediaToggle,
    MediaNext,
    MediaPrev,
    MediaSeek(f32),
    RefreshWeather,
    SetPerfTarget(Option<String>),
    QuickToggle(QuickKind),
    WifiScan,
    WifiConnect(String),
    WifiJoin { ssid: String, password: Option<String> },
    WifiDisconnect,
    BtScan,
    SetBrightness(u32),
    Shutdown,
}

// ---------------------------------------------------------------------------
// Arranque del hilo
// ---------------------------------------------------------------------------

pub fn spawn(
    hwnd_raw: isize,
    cmd_rx: Receiver<WorkerCmd>,
    snap_tx: Sender<Snapshot>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("notch-pill-worker".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            worker_loop(hwnd_raw, cmd_rx, snap_tx);
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        })
        .expect("no se pudo crear el hilo trabajador")
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

struct Audio {
    endpoint: Option<IAudioEndpointVolume>,
    meter: Option<IAudioMeterInformation>,
    next_refresh: Instant,
    next_retry: Instant,
}

impl Audio {
    fn new() -> Self {
        Self {
            endpoint: None,
            meter: None,
            next_refresh: Instant::now() + Duration::from_secs(1),
            next_retry: Instant::now(),
        }
    }

    fn ensure(&mut self) {
        let now = Instant::now();
        if self.endpoint.is_some() && now < self.next_refresh {
            return;
        }
        if now < self.next_retry {
            return;
        }
        unsafe {
            let enumerator = match CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => { self.next_retry = now + Duration::from_secs(3); return; }
            };
            let device = match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                Ok(d) => d,
                Err(_) => { self.next_retry = now + Duration::from_secs(3); return; }
            };
            if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                self.endpoint = Some(ep);
            }
            if let Ok(m) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                self.meter = Some(m);
            }
            // Reintentar en 1s para seguir detectando cambios de dispositivo
            // (ej. conectar audífonos y que se conviertan en el dispositivo predeterminado).
            self.next_refresh = now + Duration::from_secs(1);
        }
    }

    fn get(&mut self) -> Option<(f32, bool)> {
        self.ensure();
        let ep = self.endpoint.as_ref()?;
        unsafe {
            let v = ep.GetMasterVolumeLevelScalar().ok()?;
            let m = ep.GetMute().ok()?;
            Some((v.clamp(0.0, 1.0), m.as_bool()))
        }
    }

    fn set_volume(&mut self, level: f32) -> Option<f32> {
        self.ensure();
        let ep = self.endpoint.as_ref()?;
        let level = level.clamp(0.0, 1.0);
        unsafe {
            let _ = ep.SetMasterVolumeLevelScalar(level, std::ptr::null());
        }
        Some(level)
    }

    fn toggle_mute(&mut self) -> Option<(f32, bool)> {
        self.ensure();
        let ep = self.endpoint.as_ref()?;
        unsafe {
            let v = ep.GetMasterVolumeLevelScalar().ok()?;
            let m = ep.GetMute().ok()?.as_bool();
            let _ = ep.SetMute(
                windows::Win32::Foundation::BOOL(if m { 0 } else { 1 }),
                std::ptr::null(),
            );
            Some((v, !m))
        }
    }

    fn peak(&mut self) -> f32 {
        self.ensure();
        unsafe {
            self.meter.as_ref().and_then(|m| m.GetPeakValue().ok()).unwrap_or(0.0)
        }
    }
}

// ---------------------------------------------------------------------------
// Medios (SMTC)
// ---------------------------------------------------------------------------

struct MediaPoller {
    manager: Option<SessionManager>,
    next_manager_retry: Instant,
    last_full: Instant,
    last_app: String,
    last_track_key: String,
    last_art_try: Instant,
    art_id: u64,
    art: Option<Arc<ArtImage>>,
    state: MediaState,
    last_session_seen: Instant,
}

impl MediaPoller {
    fn new() -> Self {
        Self {
            manager: None,
            next_manager_retry: Instant::now(),
            last_full: Instant::now() - Duration::from_secs(10),
            last_app: String::new(),
            last_track_key: String::new(),
            last_art_try: Instant::now() - Duration::from_secs(10),
            art_id: 0,
            art: None,
            state: MediaState::default(),
            last_session_seen: Instant::now(),
        }
    }

    fn ensure_manager(&mut self) -> bool {
        if self.manager.is_some() {
            return true;
        }
        let now = Instant::now();
        if now < self.next_manager_retry {
            return false;
        }
        match SessionManager::RequestAsync().and_then(|op| op.get()) {
            Ok(m) => {
                self.manager = Some(m);
                true
            }
            Err(_) => {
                self.next_manager_retry = now + Duration::from_secs(3);
                false
            }
        }
    }

    /// Devuelve `true` si el estado de medios cambió.
    fn poll(&mut self) -> bool {
        if !self.ensure_manager() {
            return false;
        }
        let before = self.fingerprint();
        let now = Instant::now();

        let manager = match self.manager.as_ref() {
            Some(m) => m,
            None => return false,
        };
        let session = match manager.GetCurrentSession() {
            Ok(s) => s,
            Err(_) => {
                if self.state.has_session {
                    self.state = MediaState::default();
                    self.art = None;
                    self.last_app.clear();
                    self.last_track_key.clear();
                    return before != self.fingerprint();
                }
                return false;
            }
        };
        self.last_session_seen = now;

        // App de origen
        let aumid = session
            .SourceAppUserModelId()
            .map(|h| h.to_string_lossy())
            .unwrap_or_default();
        let app = app_display_name(&aumid);

        // Propiedades completas (título, artista, álbum, portada)
        let need_full = now.duration_since(self.last_full) >= Duration::from_millis(700)
            || !self.state.has_session
            || app != self.last_app;
        if need_full {
            self.last_full = now;
            if let Ok(op) = session.TryGetMediaPropertiesAsync() {
                if let Ok(props) = op.get() {
                    let title = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
                    let artist = props.Artist().map(|h| h.to_string_lossy()).unwrap_or_default();
                    let album = props
                        .AlbumTitle()
                        .map(|h| h.to_string_lossy())
                        .unwrap_or_default();
                    let key = format!("{}\u{1f}{}\u{1f}{}", title, artist, album);
                    let track_changed = key != self.last_track_key;
                    self.last_track_key = key;
                    self.last_app = app.clone();
                    self.state.has_session = true;
                    self.state.title = title;
                    self.state.artist = artist;
                    self.state.album = album;
                    self.state.app = app;
                    if track_changed || (self.art.is_none() && now.duration_since(self.last_art_try) >= Duration::from_secs(4)) {
                        self.last_art_try = now;
                        self.art = props
                            .Thumbnail()
                            .ok()
                            .and_then(|t| fetch_thumbnail(&t))
                            .map(|img| Arc::new(img));
                        self.art_id += 1;
                        self.state.art_id = self.art_id;
                    }
                }
            }
        } else if self.state.app != app {
            self.state.app = app;
        }

        // Estado de reproducción y controles
        if let Ok(info) = session.GetPlaybackInfo() {
            self.state.playing = info
                .PlaybackStatus()
                .map(|s| s == PlaybackStatus::Playing)
                .unwrap_or(false);
            if let Ok(controls) = info.Controls() {
                self.state.can_next = controls.IsNextEnabled().unwrap_or(false);
                self.state.can_prev = controls.IsPreviousEnabled().unwrap_or(false);
                self.state.can_seek = controls.IsPlaybackPositionEnabled().unwrap_or(false);
            }
        }

        // Línea de tiempo
        if let Ok(tl) = session.GetTimelineProperties() {
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            self.state.position_ms = (pos / 10_000).max(0) as u64;
            self.state.duration_ms = (end / 10_000).max(0) as u64;
        }
        self.state.has_session = true;

        before != self.fingerprint()
    }

    fn fingerprint(&self) -> String {
        let s = &self.state;
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            s.has_session,
            s.title,
            s.artist,
            s.album,
            s.app,
            s.playing,
            s.position_ms / 250,
            s.duration_ms / 250,
            s.can_next,
            s.can_prev,
            s.can_seek,
            s.art_id
        )
    }

    fn with_session<F: FnOnce(&windows::Media::Control::GlobalSystemMediaTransportControlsSession)>(&self, f: F) {
        if let Some(m) = self.manager.as_ref() {
            if let Ok(session) = m.GetCurrentSession() {
                f(&session);
            }
        }
    }

    fn command(&mut self, cmd: &WorkerCmd) {
        match cmd {
            WorkerCmd::MediaToggle => self.with_session(|s| {
                if let Ok(op) = s.TryTogglePlayPauseAsync() {
                    let _ = op.get();
                }
            }),
            WorkerCmd::MediaNext => self.with_session(|s| {
                if let Ok(op) = s.TrySkipNextAsync() {
                    let _ = op.get();
                }
            }),
            WorkerCmd::MediaPrev => self.with_session(|s| {
                if let Ok(op) = s.TrySkipPreviousAsync() {
                    let _ = op.get();
                }
            }),
            WorkerCmd::MediaSeek(frac) => {
                let dur = self.state.duration_ms as f64;
                if dur > 0.0 {
                    let ticks = (dur * frac.clamp(0.0, 1.0) as f64 * 10_000.0) as i64;
                    self.with_session(|s| {
                        if let Ok(op) = s.TryChangePlaybackPositionAsync(ticks) {
                            let _ = op.get();
                        }
                    });
                    self.state.position_ms = (dur * frac.clamp(0.0, 1.0) as f64) as u64;
                }
            }
            _ => {}
        }
    }
}

fn fetch_thumbnail(
    thumb: &windows::Storage::Streams::IRandomAccessStreamReference,
) -> Option<ArtImage> {
    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 24 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    let mut buf = vec![0u8; loaded as usize];
    if loaded > 0 {
        reader.ReadBytes(&mut buf).ok()?;
    }
    decode_art(&buf)
}

fn decode_art(bytes: &[u8]) -> Option<ArtImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let resized = image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Triangle);
    let mut pixels = resized.into_raw();
    // Premultiplicar para tiny-skia.
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
    Some(ArtImage {
        w: 256,
        h: 256,
        pixels,
    })
}

fn app_display_name(aumid: &str) -> String {
    let mut base = aumid.rsplit('\\').next().unwrap_or(aumid);
    if let Some((_, after)) = base.split_once('!') {
        base = after;
    }
    let base = base.strip_suffix(".exe").unwrap_or(base);
    let lower = base.to_ascii_lowercase();
    let mapped = if lower.starts_with("brave") {
        Some("Brave")
    } else if lower.starts_with("chrome") {
        Some("Chrome")
    } else if lower.starts_with("msedge") {
        Some("Edge")
    } else if lower.starts_with("firefox") {
        Some("Firefox")
    } else if lower.starts_with("opera") {
        Some("Opera")
    } else if lower.starts_with("spotify") {
        Some("Spotify")
    } else if lower.starts_with("vlc") {
        Some("VLC")
    } else if lower.starts_with("applemusic") || lower.starts_with("applemusicwin") {
        Some("Apple Music")
    } else if lower.starts_with("foobar2000") {
        Some("foobar2000")
    } else if lower.starts_with("wmplayer") {
        Some("Windows Media")
    } else if aumid.contains("ZuneMusic")
        || lower.contains("mediaplayer")
        || lower.starts_with("music.ui")
    {
        Some("Media Player")
    } else {
        None
    };
    if let Some(m) = mapped {
        return m.to_string();
    }
    if base.is_empty() {
        "Reproductor".into()
    } else {
        base.to_string()
    }
}

// ---------------------------------------------------------------------------
// Sistema
// ---------------------------------------------------------------------------

struct Stats {
    last_idle: u64,
    last_kernel: u64,
    last_user: u64,
    has_last: bool,
    cpu: f32,
}

fn ft_to_u64(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl Stats {
    fn new() -> Self {
        Self {
            last_idle: 0,
            last_kernel: 0,
            last_user: 0,
            has_last: false,
            cpu: 0.0,
        }
    }

    fn sample(&mut self) -> f32 {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
                return self.cpu;
            }
            let i = ft_to_u64(&idle);
            let k = ft_to_u64(&kernel);
            let u = ft_to_u64(&user);
            if self.has_last {
                let di = i.saturating_sub(self.last_idle) as f32;
                let dk = k.saturating_sub(self.last_kernel) as f32;
                let du = u.saturating_sub(self.last_user) as f32;
                let total = dk + du;
                if total > 0.0 {
                    let raw = (1.0 - di / total).clamp(0.0, 1.0);
                    self.cpu = self.cpu * 0.4 + raw * 0.6;
                }
            }
            self.last_idle = i;
            self.last_kernel = k;
            self.last_user = u;
            self.has_last = true;
            self.cpu
        }
    }
}

fn sample_memory() -> (f32, f32) {
    unsafe {
        let mut ms = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            let total = ms.ullTotalPhys as f32 / (1024.0 * 1024.0 * 1024.0);
            let used = (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys)) as f32
                / (1024.0 * 1024.0 * 1024.0);
            (used, total)
        } else {
            (0.0, 0.0)
        }
    }
}

fn fetch_weather() -> Option<WeatherSnapshot> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(8))
        .build();
    let resp = agent
        .get("https://wttr.in/?format=j1&lang=es")
        .set("User-Agent", "notch-pill/0.1")
        .call()
        .ok()?;
    let body = resp.into_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let cur = v.get("current_condition")?.get(0)?;
    let temp_c = cur
        .get("temp_C")
        .and_then(|s| s.as_str())
        .and_then(|s| s.trim().parse::<i32>().ok())?;
    let condition = cur
        .get("lang_es")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .or_else(|| {
            cur.get("weatherDesc")
                .and_then(|a| a.get(0))
                .and_then(|o| o.get("value"))
                .and_then(|s| s.as_str())
        })
        .unwrap_or("")
        .trim()
        .to_string();
    let location = v
        .get("nearest_area")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("areaName"))
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(WeatherSnapshot {
        temp_c,
        condition,
        location,
        updated_at: crate::model::now_unix(),
    })
}

fn sample_perf(target: &str, prev: &mut Option<(u64, Instant)>, cpu_count: f32) -> PerfSnapshot {
    let target_lower = target.to_lowercase();
    let mut total_time: u64 = 0;
    let mut total_mem: u64 = 0;
    let mut running = false;
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(s) => s,
            Err(_) => return PerfSnapshot { target_name: target.to_string(), running: false, cpu_pct: 0.0, mem_mb: 0.0 },
        };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let name = {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    String::from_utf16_lossy(&entry.szExeFile[..len])
                };
                if name.to_lowercase() == target_lower {
                    running = true;
                    let pid = entry.th32ProcessID;
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid) {
                        let mut creation = FILETIME::default();
                        let mut exit = FILETIME::default();
                        let mut kernel = FILETIME::default();
                        let mut user = FILETIME::default();
                        if GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user).is_ok() {
                            total_time += ft_to_u64(&kernel) + ft_to_u64(&user);
                        }
                        let mut pmc = PROCESS_MEMORY_COUNTERS::default();
                        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                        if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
                            total_mem += pmc.WorkingSetSize as u64;
                        }
                        let _ = CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() { break; }
            }
        }
        let _ = CloseHandle(snap);
    }
    let now = Instant::now();
    let cpu_pct = if let Some((prev_time, prev_at)) = prev.as_ref() {
        let dt = now.duration_since(*prev_at).as_secs_f32().max(0.001);
        let dtime = total_time.saturating_sub(*prev_time) as f32; // 100-ns units
        let cpu = (dtime / 10_000_000.0) / dt / cpu_count * 100.0;
        cpu.clamp(0.0, 100.0)
    } else {
        0.0
    };
    *prev = Some((total_time, now));
    PerfSnapshot {
        target_name: target.to_string(),
        running,
        cpu_pct,
        mem_mb: total_mem as f32 / (1024.0 * 1024.0),
    }
}
fn cpu_count() -> f32 {
    std::thread::available_parallelism().map(|n| n.get() as f32).unwrap_or(1.0)
}

fn sample_battery() -> Option<(u8, bool)> {
    unsafe {
        let mut st = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut st).is_err() {
            return None;
        }
        if st.BatteryFlag == 128 || st.BatteryFlag == 255 || st.BatteryLifePercent == 255 {
            return None;
        }
        Some((st.BatteryLifePercent.min(100), st.ACLineStatus == 1))
    }
}

fn caps_on() -> bool {
    unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 }
}

// ---------------------------------------------------------------------------
// Accesos rápidos: radios (Wi-Fi / Bluetooth / modo avión)
// ---------------------------------------------------------------------------

fn wait_async<T: windows::core::RuntimeType + 'static>(
    op: windows::Foundation::IAsyncOperation<T>,
) -> Option<T> {
    use windows::Foundation::AsyncStatus;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match op.Status() {
            Ok(s) if s == AsyncStatus::Completed => return op.GetResults().ok(),
            Ok(s) if s == AsyncStatus::Error || s == AsyncStatus::Canceled => return None,
            _ => {}
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn system_radios() -> Vec<Radio> {
    let mut out = Vec::new();
    let Ok(op) = Radio::GetRadiosAsync() else {
        return out;
    };
    let Some(list) = wait_async(op) else {
        return out;
    };
    let n = list.Size().unwrap_or(0);
    for i in 0..n {
        if let Ok(r) = list.GetAt(i) {
            out.push(r);
        }
    }
    out
}

fn radio_on(radios: &[Radio], kind: RadioKind) -> bool {
    radios
        .iter()
        .filter(|r| r.Kind().map(|k| k == kind).unwrap_or(false))
        .any(|r| r.State().map(|s| s == RadioState::On).unwrap_or(false))
}

fn set_radio(radios: &[Radio], kind: RadioKind, on: bool) {
    let want = if on { RadioState::On } else { RadioState::Off };
    for r in radios {
        if r.Kind().map(|k| k == kind).unwrap_or(false) {
            if let Ok(op) = r.SetStateAsync(want) {
                let _ = wait_async(op);
            }
        }
    }
}

fn sample_quick() -> QuickSnapshot {
    let radios = system_radios();
    let wifi_on = radio_on(&radios, RadioKind::WiFi);
    let bt_on = radio_on(&radios, RadioKind::Bluetooth);
    let present = radios.iter().any(|r| {
        matches!(r.Kind(), Ok(k) if k == RadioKind::WiFi || k == RadioKind::Bluetooth)
    });
    QuickSnapshot {
        wifi_on,
        bt_on,
        airplane_on: present && !wifi_on && !bt_on,
        battery_saver: false,     // se refresca aparte (powercfg)
        notifications_on: false,  // se refresca aparte (registro)
        hotspot_on: false,        // se refresca aparte (WinRT)
    }
}

// ---------------------------------------------------------------------------
// Punto de acceso móvil (hotspot)
// ---------------------------------------------------------------------------

fn hotspot_state() -> bool {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return false;
    };
    let Ok(mgr) = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile) else {
        return false;
    };
    matches!(mgr.TetheringOperationalState(), Ok(s) if s == TetheringOperationalState::On)
}

fn set_hotspot(on: bool) -> bool {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return false;
    };
    let Ok(mgr) = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile) else {
        return false;
    };
    let op = if on {
        mgr.StartTetheringAsync()
    } else {
        mgr.StopTetheringAsync()
    };
    match op {
        Ok(op) => wait_async(op).is_some(),
        Err(_) => false,
    }
}

// ---------------------------------------------------------------------------
// Notificaciones (interruptor maestro de Windows)
// ---------------------------------------------------------------------------

const NOTIF_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const NOTIF_VALUE: &str = "NOC_GLOBAL_SETTING_TOASTS_ENABLED";

fn notifications_enabled() -> bool {
    if let Some(txt) = run_hidden("reg", &["query", NOTIF_KEY, "/v", NOTIF_VALUE]) {
        for line in txt.lines() {
            let t = line.trim();
            if t.contains(NOTIF_VALUE) {
                if let Some(last) = t.split_whitespace().last() {
                    let hex = last.trim_start_matches("0x");
                    if let Ok(v) = u32::from_str_radix(hex, 16) {
                        return v != 0;
                    }
                }
            }
        }
    }
    true
}

fn set_notifications(on: bool) {
    let _ = run_hidden(
        "reg",
        &[
            "add",
            NOTIF_KEY,
            "/v",
            NOTIF_VALUE,
            "/t",
            "REG_DWORD",
            "/d",
            if on { "1" } else { "0" },
            "/f",
        ],
    );
}

const POWER_SAVER_GUID: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
const BALANCED_GUID: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

fn run_hidden(program: &str, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

fn power_saver_active() -> bool {
    run_hidden("powercfg", &["/getactivescheme"])
        .map(|t| t.to_lowercase().contains(POWER_SAVER_GUID))
        .unwrap_or(false)
}

fn apply_quick_toggle(kind: QuickKind, prev: &QuickSnapshot) -> QuickSnapshot {
    let mut q = sample_quick();
    q.battery_saver = prev.battery_saver;
    q.notifications_on = prev.notifications_on;
    q.hotspot_on = prev.hotspot_on;

    match kind {
        QuickKind::BatterySaver => {
            let active = power_saver_active();
            let target = if active { BALANCED_GUID } else { POWER_SAVER_GUID };
            let _ = run_hidden("powercfg", &["/setactive", target]);
            q.battery_saver = power_saver_active();
        }
        QuickKind::Notifications => {
            let on = notifications_enabled();
            set_notifications(!on);
            q.notifications_on = notifications_enabled();
        }
        QuickKind::Hotspot => {
            let on = hotspot_state();
            set_hotspot(!on);
            q.hotspot_on = hotspot_state();
        }
        QuickKind::Wifi => {
            let radios = system_radios();
            let on = radio_on(&radios, RadioKind::WiFi);
            set_radio(&radios, RadioKind::WiFi, !on);
        }
        QuickKind::Bluetooth => {
            let radios = system_radios();
            let on = radio_on(&radios, RadioKind::Bluetooth);
            set_radio(&radios, RadioKind::Bluetooth, !on);
        }
        QuickKind::Airplane => {
            let radios = system_radios();
            let airplane = !radio_on(&radios, RadioKind::WiFi) && !radio_on(&radios, RadioKind::Bluetooth);
            let want = airplane; // si estaba en modo avión, encender radios
            set_radio(&radios, RadioKind::WiFi, want);
            set_radio(&radios, RadioKind::Bluetooth, want);
            set_radio(&radios, RadioKind::MobileBroadband, want);
        }
    }
    // Dar un instante a Windows para aplicar el cambio.
    std::thread::sleep(Duration::from_millis(250));
    if kind == QuickKind::Wifi || kind == QuickKind::Bluetooth || kind == QuickKind::Airplane {
        let r = sample_quick();
        q.wifi_on = r.wifi_on;
        q.bt_on = r.bt_on;
        q.airplane_on = r.airplane_on;
    }
    q
}

// ---------------------------------------------------------------------------
// Wi-Fi: listar, conectar y desconectar vía netsh
// ---------------------------------------------------------------------------

fn wifi_current_ssid() -> String {
    let Some(txt) = run_hidden("netsh", &["wlan", "show", "interfaces"]) else {
        return String::new();
    };
    for line in txt.lines() {
        let t = line.trim();
        if t.starts_with("SSID") && !t.starts_with("BSSID") {
            if let Some((_, v)) = t.split_once(':') {
                let v = v.trim();
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    String::new()
}

fn wifi_profiles() -> Vec<String> {
    let mut out = Vec::new();
    if let Some(txt) = run_hidden("netsh", &["wlan", "show", "profiles"]) {
        for line in txt.lines() {
            if let Some((_, v)) = line.split_once(':') {
                let v = v.trim();
                if !v.is_empty() {
                    out.push(v.to_string());
                }
            }
        }
    }
    out
}

fn wifi_scan_networks(saved: &[String]) -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    let Some(txt) = run_hidden("netsh", &["wlan", "show", "networks"]) else {
        return out;
    };
    let mut cur: Option<WifiNetwork> = None;
    let flush = |cur: &mut Option<WifiNetwork>, out: &mut Vec<WifiNetwork>| {
        if let Some(mut n) = cur.take() {
            if n.ssid.is_empty() {
                return;
            }
            n.saved = saved.iter().any(|s| s.eq_ignore_ascii_case(&n.ssid));
            if let Some(prev) = out.iter_mut().find(|p| p.ssid == n.ssid) {
                if n.signal > prev.signal {
                    prev.signal = n.signal;
                }
                prev.saved |= n.saved;
                prev.secured |= n.secured;
            } else {
                out.push(n);
            }
        }
    };
    for line in txt.lines() {
        let t = line.trim();
        if t.starts_with("SSID ") {
            flush(&mut cur, &mut out);
            if let Some((_, v)) = t.split_once(':') {
                cur = Some(WifiNetwork {
                    ssid: v.trim().to_string(),
                    secured: false,
                    saved: false,
                    signal: 0,
                });
            }
        } else if let Some(n) = cur.as_mut() {
            let lower = t.to_lowercase();
            if lower.contains("autentic") || lower.contains("authentication") {
                n.secured = !(lower.contains("abierta") || lower.contains("open"));
            }
            if let Some(pos) = t.find('%') {
                if let Some(num) = t[..pos].split_whitespace().last() {
                    if let Ok(v) = num.parse::<u8>() {
                        n.signal = v.min(100);
                    }
                }
            }
        }
    }
    flush(&mut cur, &mut out);
    out.sort_by(|a, b| b.saved.cmp(&a.saved).then(b.signal.cmp(&a.signal)));
    out
}

fn wifi_scan(prev: &WifiSnapshot) -> WifiSnapshot {
    let ssid = wifi_current_ssid();
    let saved = wifi_profiles();
    WifiSnapshot {
        connected: !ssid.is_empty(),
        ssid,
        networks: wifi_scan_networks(&saved),
        ..prev.clone()
    }
}

fn wifi_connect(profile: &str) -> bool {
    let arg = format!("name=\"{}\"", profile);
    run_hidden("netsh", &["wlan", "connect", &arg]).is_some()
}

fn wifi_disconnect() -> bool {
    run_hidden("netsh", &["wlan", "disconnect"]).is_some()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn wifi_join(ssid: &str, password: Option<&str>) -> bool {
    let name = xml_escape(ssid);
    let security = match password {
        Some(pass) => format!(
            "<authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            xml_escape(pass)
        ),
        None => "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string(),
    };
    let xml = format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>"
    );
    let path = std::env::temp_dir().join("notch-pill-wifi.xml");
    if std::fs::write(&path, xml).is_err() {
        return false;
    }
    let arg = format!("filename=\"{}\"", path.to_string_lossy());
    let _ = run_hidden("netsh", &["wlan", "add", "profile", &arg, "user=all"]);
    let _ = std::fs::remove_file(&path);
    wifi_connect(ssid)
}

// ---------------------------------------------------------------------------
// Bluetooth: dispositivos vinculados
// ---------------------------------------------------------------------------

fn bt_devices() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(selector) = BluetoothDevice::GetDeviceSelectorFromPairingState(true) else {
        return out;
    };
    let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&selector) else {
        return out;
    };
    let Some(infos) = wait_async(op) else {
        return out;
    };
    let n = infos.Size().unwrap_or(0);
    for i in 0..n {
        if let Ok(info) = infos.GetAt(i) {
            if let Ok(name) = info.Name() {
                let name = name.to_string();
                if !name.trim().is_empty() {
                    out.push(name);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// Brillo del monitor (dxva2)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct PhysicalMonitor {
    handle: windows::Win32::Foundation::HANDLE,
    description: [u16; 128],
}

#[link(name = "dxva2")]
extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(
        hmonitor: windows::Win32::Graphics::Gdi::HMONITOR,
        count: *mut u32,
    ) -> i32;
    fn GetPhysicalMonitorsFromHMONITOR(
        hmonitor: windows::Win32::Graphics::Gdi::HMONITOR,
        count: u32,
        monitors: *mut PhysicalMonitor,
    ) -> i32;
    fn DestroyPhysicalMonitors(count: u32, monitors: *const PhysicalMonitor) -> i32;
    fn GetMonitorBrightness(
        monitor: windows::Win32::Foundation::HANDLE,
        min: *mut u32,
        cur: *mut u32,
        max: *mut u32,
    ) -> i32;
    fn SetMonitorBrightness(monitor: windows::Win32::Foundation::HANDLE, value: u32) -> i32;
}

unsafe fn with_physical_monitor<R>(hwnd: HWND, f: impl FnOnce(windows::Win32::Foundation::HANDLE) -> R) -> Option<R> {
    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
    let mut count = 0u32;
    if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) == 0 || count == 0 {
        return None;
    }
    let mut monitors = vec![
        PhysicalMonitor {
            handle: windows::Win32::Foundation::HANDLE::default(),
            description: [0; 128],
        };
        count as usize
    ];
    if GetPhysicalMonitorsFromHMONITOR(hmon, count, monitors.as_mut_ptr()) == 0 {
        return None;
    }
    let r = f(monitors[0].handle);
    let _ = DestroyPhysicalMonitors(count, monitors.as_ptr());
    Some(r)
}

fn brightness_percent(hwnd: HWND) -> Option<u32> {
    unsafe {
        with_physical_monitor(hwnd, |h| {
            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
            if GetMonitorBrightness(h, &mut mn, &mut cur, &mut mx) == 0 {
                return None;
            }
            Some(if mx > mn {
                (((cur.saturating_sub(mn)) as f32 / (mx - mn) as f32) * 100.0).round() as u32
            } else {
                100
            })
        })
        .flatten()
    }
}

fn set_brightness(hwnd: HWND, pct: u32) -> bool {
    unsafe {
        with_physical_monitor(hwnd, |h| {
            let (mut mn, mut cur, mut mx) = (0u32, 0u32, 0u32);
            if GetMonitorBrightness(h, &mut mn, &mut cur, &mut mx) == 0 {
                return false;
            }
            let target = if mx > mn {
                mn + (((mx - mn) as f32) * (pct.min(100) as f32) / 100.0).round() as u32
            } else {
                cur
            };
            SetMonitorBrightness(h, target) != 0
        })
        .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// Brillo por WMI (MSMonitorClass) - lo que usa Windows en muchos portátiles
// ---------------------------------------------------------------------------

struct WmiBrightness {
    services: windows::Win32::System::Wmi::ISWbemServices,
}

impl WmiBrightness {
    fn new() -> Option<Self> {
        use windows::core::BSTR;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::System::Wmi::{ISWbemLocator, SWbemLocator};
        unsafe {
            let locator: ISWbemLocator =
                CoCreateInstance(&SWbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
            let services = locator
                .ConnectServer(
                    &BSTR::from("."),
                    &BSTR::from("ROOT\\WMI"),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    None,
                )
                .ok()?;
            Some(Self { services })
        }
    }

    fn query_first(&self, query: &str) -> Option<windows::Win32::System::Wmi::ISWbemObject> {
        use windows::core::BSTR;
        use windows::Win32::System::Wmi::WBEM_FLAG_RETURN_IMMEDIATELY;
        unsafe {
            let set = match self.services.ExecQuery(
                &BSTR::from(query),
                &BSTR::from("WQL"),
                WBEM_FLAG_RETURN_IMMEDIATELY.0,
                None,
            ) {
                Ok(s) => s,
                Err(e) => {
                    dbg_w(&format!("wmi query failed: {e:?}"));
                    return None;
                }
            };
            match set.ItemIndex(0) {
                Ok(o) => Some(o),
                Err(e) => {
                    dbg_w(&format!("wmi item failed: {e:?}"));
                    None
                }
            }
        }
    }

    fn get(&self) -> Option<u32> {
        use windows::core::BSTR;
        unsafe {
            let Some(obj) = self.query_first("SELECT * FROM WmiMonitorBrightness") else {
                dbg_w("wmi get: query_failed");
                return None;
            };
            let Ok(props) = obj.Properties_() else {
                dbg_w("wmi get: Properties_ failed");
                return None;
            };
            let Ok(prop) = props.Item(&BSTR::from("CurrentBrightness"), 0) else {
                dbg_w("wmi get: item failed");
                return None;
            };
            let Ok(v) = prop.Value() else {
                dbg_w("wmi get: value failed");
                return None;
            };
            match u16::try_from(&v) {
                Ok(n) => Some(n as u32),
                Err(e) => {
                    dbg_w(&format!("wmi get: variant convert failed {e:?}"));
                    None
                }
            }
        }
    }

    fn set(&self, pct: u32) -> bool {
        use windows::core::{BSTR, VARIANT};
        unsafe {
            let Some(obj) = self.query_first("SELECT * FROM WmiMonitorBrightnessMethods") else {
                return false;
            };
            let Ok(methods) = obj.Methods_() else { return false };
            let Ok(method) = methods.Item(&BSTR::from("WmiSetBrightness"), 0) else {
                return false;
            };
            let Ok(in_def) = method.InParameters() else { return false };
            let Ok(in_params) = in_def.SpawnInstance_(0) else { return false };
            let Ok(props) = in_params.Properties_() else { return false };
            let brightness = VARIANT::from(pct.min(100) as u8);
            let timeout = VARIANT::from(1u32);
            if let Ok(prop) = props.Item(&BSTR::from("Brightness"), 0) {
                let _ = prop.SetValue(&brightness);
            }
            if let Ok(prop) = props.Item(&BSTR::from("Timeout"), 0) {
                let _ = prop.SetValue(&timeout);
            }
            let _ = obj.ExecMethod_(&BSTR::from("WmiSetBrightness"), &in_params, 0, None);
            std::thread::sleep(Duration::from_millis(120));
            self.get().map(|v| v.abs_diff(pct) <= 3).unwrap_or(true)
        }
    }
}

fn read_brightness(wmi: &Option<WmiBrightness>, hwnd: HWND) -> Option<u32> {
    wmi.as_ref()
        .and_then(|w| w.get())
        .or_else(|| brightness_percent(hwnd))
}

fn write_brightness(wmi: &Option<WmiBrightness>, hwnd: HWND, pct: u32) -> bool {
    if let Some(w) = wmi {
        if w.set(pct) {
            return true;
        }
    }
    set_brightness(hwnd, pct)
}

// ---------------------------------------------------------------------------
// Notificaciones de Windows (toasts) vía UserNotificationListener
// ---------------------------------------------------------------------------

fn toast_access_allowed() -> bool {
    let Ok(listener) = UserNotificationListener::Current() else {
        return false;
    };
    let Ok(op) = listener.RequestAccessAsync() else {
        return false;
    };
    matches!(
        wait_async(op),
        Some(s) if s == UserNotificationListenerAccessStatus::Allowed
    )
}

fn toast_text(item: &UserNotification) -> (String, String, String) {
    let app = item
        .AppInfo()
        .ok()
        .and_then(|a| a.DisplayInfo().ok())
        .and_then(|d| d.DisplayName().ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let mut texts: Vec<String> = Vec::new();
    if let Ok(notification) = item.Notification() {
        if let Ok(visual) = notification.Visual() {
            if let Ok(binding) = visual.GetBinding(&HSTRING::from("ToastGeneric")) {
                if let Ok(els) = binding.GetTextElements() {
                    let count = els.Size().unwrap_or(0);
                    for i in 0..count {
                        if let Ok(t) = els.GetAt(i) {
                            if let Ok(s) = t.Text() {
                                let s = s.to_string();
                                if !s.trim().is_empty() {
                                    texts.push(s);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let title = texts.first().cloned().unwrap_or_default();
    let body = if texts.len() > 1 {
        texts[1..].join(" · ")
    } else {
        String::new()
    };
    (app, title, body)
}

fn poll_toasts(
    seen: &mut std::collections::HashSet<u32>,
    first: bool,
) -> Vec<SystemEvent> {
    let mut evs = Vec::new();
    let Ok(listener) = UserNotificationListener::Current() else {
        return evs;
    };
    let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
        return evs;
    };
    let Some(list) = wait_async(op) else {
        return evs;
    };
    let n = list.Size().unwrap_or(0);
    let mut current: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for i in 0..n {
        let Ok(item) = list.GetAt(i) else { continue };
        let id = item.Id().unwrap_or(0);
        current.insert(id);
        if !seen.insert(id) {
            continue;
        }
        if first {
            continue;
        }
        let (app, title, body) = toast_text(&item);
        evs.push(SystemEvent::Toast { app, title, body });
    }
    // Olvidar ids que ya no están para no bloquear uno reutilizado.
    seen.retain(|id| current.contains(id));
    evs
}

fn foreground_is_browser() -> bool {
    use windows::core::PWSTR;
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        if ok.is_err() {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let exe = path.rsplit('\\').next().unwrap_or("");
        matches!(
            exe,
            "chrome.exe"
                | "msedge.exe"
                | "brave.exe"
                | "firefox.exe"
                | "opera.exe"
                | "opera_gx.exe"
                | "vivaldi.exe"
                | "arc.exe"
                | "zen.exe"
                | "chromium.exe"
                | "thorium.exe"
        )
    }
}

fn foreground_is_fullscreen() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(fg, &mut cls);
        let class = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "MultitaskingViewFrame"
                | "ForegroundStaging"
                | "NotchPillRsWindow"
        ) {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return false;
        }
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
    }
}

/// Registro de depuración opcional (solo si `NOTCH_PILL_DEBUG` está definido).
fn dbg_w(msg: &str) {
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
        let _ = writeln!(f, "{ms} [worker] {msg}");
    }
}

fn differs(a: &Snapshot, b: &Snapshot) -> bool {
    let ma = &a.media;
    let mb = &b.media;
    a.volume.to_bits() != b.volume.to_bits()
        || a.muted != b.muted
        || a.battery_percent != b.battery_percent
        || a.battery_ac != b.battery_ac
        || (a.cpu - b.cpu).abs() > 0.004
        || (a.mem_used_gb - b.mem_used_gb).abs() > 0.01
        || (a.mem_total_gb - b.mem_total_gb).abs() > 0.01
        || a.fullscreen != b.fullscreen
        || a.browser_active != b.browser_active
        || a.weather != b.weather
        || a.perf != b.perf
        || a.quick != b.quick
        || a.wifi != b.wifi
        || a.bt != b.bt
        || a.brightness != b.brightness
        || a.toast_allowed != b.toast_allowed
        || (a.audio_peak - b.audio_peak).abs() > 0.01
        || a.gpu_util != b.gpu_util
        || ma.has_session != mb.has_session
        || ma.title != mb.title
        || ma.artist != mb.artist
        || ma.album != mb.album
        || ma.app != mb.app
        || ma.playing != mb.playing
        || ma.position_ms / 250 != mb.position_ms / 250
        || ma.duration_ms / 250 != mb.duration_ms / 250
        || ma.can_next != mb.can_next
        || ma.can_prev != mb.can_prev
        || ma.can_seek != mb.can_seek
        || ma.art_id != mb.art_id
}

// ---------------------------------------------------------------------------
// Bucle principal del trabajador
// ---------------------------------------------------------------------------

fn worker_loop(hwnd_raw: isize, cmd_rx: Receiver<WorkerCmd>, snap_tx: Sender<Snapshot>) {
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let mut snap = Snapshot::default();
    let mut audio = Audio::new();
    let mut media = MediaPoller::new();
    let mut stats = Stats::new();

    let mut last_sent: Option<Snapshot> = None;
    let mut last_volume: Option<(f32, bool)> = None;
    let mut suppress_volume_until = Instant::now();
    let mut last_ac: Option<bool> = None;
    let mut last_battery_pct: Option<u8> = None;
    let mut last_caps: Option<bool> = None;

    let mut next_battery = Instant::now();
    let mut next_stats = Instant::now();
    let mut next_fullscreen = Instant::now();
    let mut next_quick = Instant::now();
    let mut next_wifi = Instant::now();
    let mut next_power = Instant::now();
    let mut next_bright = Instant::now();
    let mut wmi = WmiBrightness::new();

    let mut toast_seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut toast_first = true;
    let mut toast_allowed: Option<bool> = None;
    let mut next_toast = Instant::now() + Duration::from_secs(6);
    let mut next_toast_access = Instant::now();

    let (weather_tx, weather_rx) = std::sync::mpsc::channel::<Option<WeatherSnapshot>>();
    let mut next_weather = Instant::now(); // primera carga inmediata
    let mut weather_inflight = false;

    let mut perf_target: Option<String> = None;
    let mut perf_prev: Option<(u64, Instant)> = None;
    let mut next_perf = Instant::now();
    let perf_cpu_count = cpu_count();

    // GPU: uso máximo de las GPUs (contadores de Windows).
    let mut gpu_monitor = GpuMonitor::new();
    let mut next_gpu = Instant::now();

    let mut events: Vec<SystemEvent> = Vec::new();
    let mut force_send = false;

    loop {
        // 0) Resultado de clima (async)
        while let Ok(w) = weather_rx.try_recv() {
            weather_inflight = false;
            if let Some(w) = w {
                snap.weather = w;
                force_send = true;
                last_sent = None; // asegurar envío
            } else {
                // fallo: reintentar en 2 min
                next_weather = Instant::now() + Duration::from_secs(120);
            }
        }

        // 1) Comandos pendientes de la interfaz
        let mut shutting_down = false;
        let mut request_weather = false;
        loop {
            match cmd_rx.try_recv() {
                Ok(cmd) => match &cmd {
                    WorkerCmd::Shutdown => {
                        shutting_down = true;
                    }
                    WorkerCmd::VolumeDelta(delta) => {
                        let cur = audio.get().map(|(v, _)| v).unwrap_or(snap.volume);
                        if audio.set_volume(cur + delta).is_some() {
                            if let Some((v, m)) = audio.get() {
                                snap.volume = v;
                                snap.muted = m;
                                last_volume = Some((v, m));
                            }
                            suppress_volume_until = Instant::now() + Duration::from_millis(280);
                            force_send = true;
                        }
                    }
                    WorkerCmd::SetVolume(level) => {
                        if audio.set_volume(*level).is_some() {
                            if let Some((v, m)) = audio.get() {
                                snap.volume = v;
                                snap.muted = m;
                                last_volume = Some((v, m));
                            }
                            suppress_volume_until = Instant::now() + Duration::from_millis(280);
                            force_send = true;
                        }
                    }
                    WorkerCmd::ToggleMute => {
                        if let Some((v, m)) = audio.toggle_mute() {
                            snap.volume = v;
                            snap.muted = m;
                            last_volume = Some((v, m));
                            suppress_volume_until = Instant::now() + Duration::from_millis(280);
                            force_send = true;
                        }
                    }
                    WorkerCmd::RefreshWeather => {
                        request_weather = true;
                    }
                    WorkerCmd::QuickToggle(kind) => {
                        snap.quick = apply_quick_toggle(*kind, &snap.quick);
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::WifiScan => {
                        snap.wifi = wifi_scan(&snap.wifi);
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::WifiConnect(profile) => {
                        wifi_connect(profile);
                        std::thread::sleep(Duration::from_millis(600));
                        snap.wifi = wifi_scan(&snap.wifi);
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::WifiJoin { ssid, password } => {
                        wifi_join(ssid, password.as_deref());
                        std::thread::sleep(Duration::from_millis(600));
                        snap.wifi = wifi_scan(&snap.wifi);
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::WifiDisconnect => {
                        wifi_disconnect();
                        std::thread::sleep(Duration::from_millis(400));
                        snap.wifi = wifi_scan(&snap.wifi);
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::BtScan => {
                        snap.bt.devices = bt_devices();
                        force_send = true;
                        last_sent = None;
                    }
                    WorkerCmd::SetBrightness(pct) => {
                        if write_brightness(&wmi, hwnd, *pct) {
                        snap.brightness = read_brightness(&wmi, hwnd).or(Some(*pct));
                            force_send = true;
                            last_sent = None;
                        }
                    }
                    WorkerCmd::SetPerfTarget(name) => {
                        perf_target = name.clone();
                        perf_prev = None;
                        next_perf = Instant::now();
                        if let Some(n) = name {
                            snap.perf = PerfSnapshot { target_name: n.clone(), running: false, cpu_pct: 0.0, mem_mb: 0.0 };
                        } else {
                            snap.perf = PerfSnapshot::default();
                        }
                        force_send = true;
                    }
                    _ => {
                        media.command(&cmd);
                    }
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    shutting_down = true;
                    break;
                }
            }
        }
        if shutting_down {
            break;
        }

        // Clima: primer intento, manual o cada 20 min
        let now_w = Instant::now();
        if !weather_inflight && (request_weather || now_w >= next_weather) {
            weather_inflight = true;
            next_weather = now_w + Duration::from_secs(20 * 60);
            let tx = weather_tx.clone();
            std::thread::spawn(move || {
                let w = fetch_weather();
                let _ = tx.send(w);
            });
        }

        // Rendimiento de app/juego seleccionado
        if let Some(target) = perf_target.clone() {
            if now_w >= next_perf {
                next_perf = now_w + Duration::from_millis(1000);
                let p = sample_perf(&target, &mut perf_prev, perf_cpu_count);
                if p != snap.perf {
                    snap.perf = p;
                    force_send = true;
                    last_sent = None;
                }
            }
        }

        // Enviar cuanto antes los cambios de volumen, sin esperar al sondeo
        // de medios (que puede tardar en sesiones SMTC lentas).
        if force_send && events.is_empty() {
            force_send = false;
            if snap_tx.send(snap.clone()).is_ok() {
                let _ = unsafe { PostMessageW(hwnd, WM_APP_UPDATE, None, None) };
                dbg_w("force_send posted");
                last_sent = Some(snap.clone());
            } else {
                break;
            }
        }

        let now = Instant::now();

        // 2) Audio
        if let Some((v, m)) = audio.get() {
            if let Some((lv, lm)) = last_volume {
                let changed = (v - lv).abs() > 0.012 || m != lm;
                if changed && now >= suppress_volume_until {
                    events.push(SystemEvent::VolumeChanged { level: v, muted: m });
                }
            }
            snap.volume = v;
            snap.muted = m;
            last_volume = Some((v, m));
        }

        // 3) Medios
        let poll_t0 = Instant::now();
        media.poll();
        if poll_t0.elapsed() > Duration::from_millis(80) {
            dbg_w(&format!("media.poll took {}ms", poll_t0.elapsed().as_millis()));
        }
        snap.media = media.state.clone();
        snap.art = media.art.clone();

        // 4) Bloq Mayús
        let caps = caps_on();
        if let Some(prev) = last_caps {
            if caps != prev {
                events.push(SystemEvent::CapsChanged { on: caps });
            }
        }
        last_caps = Some(caps);

        // 5) Batería
        if now >= next_battery {
            next_battery = now + Duration::from_millis(900);
            let bat = sample_battery();
            snap.battery_percent = bat.map(|(p, _)| p);
            let ac = bat.map(|(_, ac)| ac).unwrap_or(true);
            let pct = bat.map(|(p, _)| p);
            if let (Some(prev_ac), Some(p)) = (last_ac, pct) {
                if ac != prev_ac {
                    if ac {
                        events.push(SystemEvent::BatteryPlugged { percent: p });
                    } else {
                        events.push(SystemEvent::BatteryUnplugged { percent: p });
                    }
                }
            }
            if let (Some(prev_pct), Some(p)) = (last_battery_pct, pct) {
                if !ac && p <= 15 && prev_pct > 15 {
                    events.push(SystemEvent::BatteryLow { percent: p });
                }
            }
            snap.battery_ac = ac;
            if bat.is_some() {
                last_ac = Some(ac);
                last_battery_pct = pct;
            }
        }

        // 5b) Estado de radios / accesos rápidos
        if now >= next_quick {
            next_quick = now + Duration::from_secs(2);
            let mut q = sample_quick();
            q.battery_saver = snap.quick.battery_saver;
            q.notifications_on = snap.quick.notifications_on;
            q.hotspot_on = snap.quick.hotspot_on;
            if q != snap.quick {
                snap.quick = q;
            }
        }
        if now >= next_power {
            next_power = now + Duration::from_secs(10);
            let bs = power_saver_active();
            if bs != snap.quick.battery_saver {
                snap.quick.battery_saver = bs;
            }
            let no = notifications_enabled();
            if no != snap.quick.notifications_on {
                snap.quick.notifications_on = no;
            }
            let ho = hotspot_state();
            if ho != snap.quick.hotspot_on {
                snap.quick.hotspot_on = ho;
            }
        }
        if now >= next_wifi {
            next_wifi = now + Duration::from_secs(5);
            let ssid = wifi_current_ssid();
            if ssid != snap.wifi.ssid || snap.wifi.connected != !ssid.is_empty() {
                snap.wifi.ssid = ssid;
                snap.wifi.connected = !snap.wifi.ssid.is_empty();
            }
        }
        if now >= next_bright {
            next_bright = now + Duration::from_secs(1);
            if wmi.is_none() {
                wmi = WmiBrightness::new();
            }
            let b = read_brightness(&wmi, hwnd);
            match (snap.brightness, b) {
                (Some(prev), Some(cur)) if prev.abs_diff(cur) >= 2 => {
                    dbg_w(&format!("brightness event {prev}->{cur}"));
                    snap.brightness = b;
                    events.push(SystemEvent::BrightnessChanged { level: cur });
                }
                (None, Some(cur)) => {
                    dbg_w(&format!("brightness init {cur}"));
                    snap.brightness = b;
                }
                (Some(prev), Some(cur)) if prev != cur => {
                    snap.brightness = b;
                }
                _ => {}
            }
        }
        // Toasts de Windows (requiere identidad de paquete + permiso userNotificationListener)
        if now >= next_toast {
            next_toast = now + Duration::from_secs(3);
            if toast_allowed.is_none() && now >= next_toast_access {
                next_toast_access = now + Duration::from_secs(60);
                let allowed = toast_access_allowed();
                toast_allowed = Some(allowed);
                snap.toast_allowed = allowed;
                dbg_w(&format!("toast access allowed={allowed}"));
            }
            if toast_allowed == Some(true) {
                let evs = poll_toasts(&mut toast_seen, toast_first);
                toast_first = false;
                if !evs.is_empty() {
                    events.extend(evs);
                }
            }
        }

        // 6) CPU / RAM
        if now >= next_stats {
            next_stats = now + Duration::from_millis(1000);
            snap.cpu = stats.sample();
            let (used, total) = sample_memory();
            snap.mem_used_gb = used;
            snap.mem_total_gb = total;
        }

        // 6b) GPU (uso máximo de las GPUs, si el equipo tiene una)
        if now >= next_gpu {
            next_gpu = now + Duration::from_secs(1);
            if let Some(g) = gpu_monitor.as_mut() {
                if let Some(u) = g.sample() {
                    if snap.gpu_util != Some(u) {
                        dbg_w(&format!("gpu_util={u}"));
                    }
                    snap.gpu_util = Some(u);
                }
            }
        }

        // 7) Pantalla completa
        if now >= next_fullscreen {
            next_fullscreen = now + Duration::from_millis(300);
            snap.fullscreen = foreground_is_fullscreen();
            let ba = foreground_is_browser();
            if ba != snap.browser_active {
                dbg_w(&format!("browser_active={ba}"));
                snap.browser_active = ba;
            }
        }

        // Nivel de audio para ecualizador
        let peak = audio.peak();
        snap.audio_peak = if snap.media.playing && !snap.muted { peak } else { 0.0 };

        // 8) Enviar si cambió algo
        let should_send = !events.is_empty()
            || last_sent
                .as_ref()
                .map(|l| differs(l, &snap))
                .unwrap_or(true);
        if should_send {
            snap.events = std::mem::take(&mut events);
            if snap_tx.send(snap.clone()).is_ok() {
                let _ = unsafe { PostMessageW(hwnd, WM_APP_UPDATE, None, None) };
            } else {
                break;
            }
            last_sent = Some(snap.clone());
        }

        // 9) Esperar al siguiente tick o a un comando
        match cmd_rx.recv_timeout(Duration::from_millis(90)) {
            Ok(cmd) => match cmd {
                WorkerCmd::Shutdown => break,
                WorkerCmd::VolumeDelta(delta) => {
                    let cur = audio.get().map(|(v, _)| v).unwrap_or(snap.volume);
                    if audio.set_volume(cur + delta).is_some() {
                        if let Some((v, m)) = audio.get() {
                            snap.volume = v;
                            snap.muted = m;
                            last_volume = Some((v, m));
                        }
                        suppress_volume_until = Instant::now() + Duration::from_millis(280);
                        force_send = true;
                    }
                }
                WorkerCmd::SetVolume(level) => {
                    if audio.set_volume(level).is_some() {
                        if let Some((v, m)) = audio.get() {
                            snap.volume = v;
                            snap.muted = m;
                            last_volume = Some((v, m));
                        }
                        suppress_volume_until = Instant::now() + Duration::from_millis(280);
                        force_send = true;
                    }
                }
                WorkerCmd::QuickToggle(kind) => {
                    snap.quick = apply_quick_toggle(kind, &snap.quick);
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::WifiScan => {
                    snap.wifi = wifi_scan(&snap.wifi);
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::WifiConnect(profile) => {
                    wifi_connect(&profile);
                    std::thread::sleep(Duration::from_millis(600));
                    snap.wifi = wifi_scan(&snap.wifi);
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::WifiJoin { ssid, password } => {
                    wifi_join(&ssid, password.as_deref());
                    std::thread::sleep(Duration::from_millis(600));
                    snap.wifi = wifi_scan(&snap.wifi);
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::WifiDisconnect => {
                    wifi_disconnect();
                    std::thread::sleep(Duration::from_millis(400));
                    snap.wifi = wifi_scan(&snap.wifi);
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::BtScan => {
                    snap.bt.devices = bt_devices();
                    force_send = true;
                    last_sent = None;
                }
                WorkerCmd::SetBrightness(pct) => {
                    if write_brightness(&wmi, hwnd, pct) {
                    snap.brightness = read_brightness(&wmi, hwnd).or(Some(pct));
                        force_send = true;
                        last_sent = None;
                    }
                }
                WorkerCmd::ToggleMute => {
                    let t0 = Instant::now();
                    let res = audio.toggle_mute();
                    dbg_w(&format!(
                        "toggle_mute -> {:?} in {}ms",
                        res,
                        t0.elapsed().as_millis()
                    ));
                    if let Some((v, m)) = res {
                        snap.volume = v;
                        snap.muted = m;
                        last_volume = Some((v, m));
                        suppress_volume_until = Instant::now() + Duration::from_millis(280);
                        force_send = true;
                    }
                }
                other => media.command(&other),
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
