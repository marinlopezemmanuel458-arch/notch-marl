use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Temas
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ThemeId {
    Obsidian,
    Graphite,
    Midnight,
    Aurora,
    Ember,
    Rose,
    Oled,
    Glass,
}

impl ThemeId {
    pub const ALL: [ThemeId; 8] = [
        ThemeId::Obsidian,
        ThemeId::Graphite,
        ThemeId::Midnight,
        ThemeId::Aurora,
        ThemeId::Ember,
        ThemeId::Rose,
        ThemeId::Oled,
        ThemeId::Glass,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeId::Obsidian => "Obsidiana",
            ThemeId::Graphite => "Grafito",
            ThemeId::Midnight => "Medianoche",
            ThemeId::Aurora => "Aurora",
            ThemeId::Ember => "Brasa",
            ThemeId::Rose => "Rosa",
            ThemeId::Oled => "OLED",
            ThemeId::Glass => "Glass",
        }
    }

    pub fn theme(self) -> Theme {
        match self {
            ThemeId::Obsidian => Theme {
                bg_top: [21, 22, 29],
                bg_bot: [10, 10, 14],
                card: [29, 31, 41],
                card_hi: [38, 41, 53],
                text: [245, 246, 250],
                muted: [140, 146, 163],
                accent: [94, 234, 212],
                on_accent: [4, 24, 21],
                ok: [74, 222, 128],
                warn: [251, 191, 36],
                danger: [248, 113, 113],
                panel_alpha: 1.0,
            },
            ThemeId::Graphite => Theme {
                bg_top: [38, 39, 45],
                bg_bot: [22, 23, 27],
                card: [46, 48, 56],
                card_hi: [58, 61, 70],
                text: [244, 244, 245],
                muted: [162, 165, 175],
                accent: [250, 204, 21],
                on_accent: [30, 24, 0],
                ok: [134, 239, 172],
                warn: [253, 186, 116],
                danger: [252, 129, 129],
                panel_alpha: 1.0,
            },
            ThemeId::Midnight => Theme {
                bg_top: [17, 27, 60],
                bg_bot: [7, 11, 29],
                card: [24, 36, 76],
                card_hi: [33, 48, 98],
                text: [238, 242, 255],
                muted: [142, 154, 194],
                accent: [114, 146, 255],
                on_accent: [7, 11, 32],
                ok: [110, 231, 183],
                warn: [253, 224, 71],
                danger: [252, 165, 165],
                panel_alpha: 1.0,
            },
            ThemeId::Aurora => Theme {
                bg_top: [10, 38, 33],
                bg_bot: [5, 18, 16],
                card: [17, 50, 44],
                card_hi: [24, 65, 56],
                text: [236, 253, 245],
                muted: [130, 172, 160],
                accent: [74, 222, 128],
                on_accent: [4, 26, 11],
                ok: [134, 239, 172],
                warn: [253, 224, 71],
                danger: [252, 165, 165],
                panel_alpha: 1.0,
            },
            ThemeId::Ember => Theme {
                bg_top: [46, 23, 13],
                bg_bot: [22, 10, 6],
                card: [58, 30, 19],
                card_hi: [75, 40, 25],
                text: [255, 243, 235],
                muted: [190, 152, 132],
                accent: [251, 146, 60],
                on_accent: [36, 14, 2],
                ok: [134, 239, 172],
                warn: [253, 224, 71],
                danger: [252, 165, 165],
                panel_alpha: 1.0,
            },
            ThemeId::Rose => Theme {
                bg_top: [48, 19, 36],
                bg_bot: [24, 8, 18],
                card: [60, 25, 45],
                card_hi: [78, 34, 58],
                text: [255, 241, 247],
                muted: [198, 152, 173],
                accent: [251, 113, 133],
                on_accent: [42, 8, 17],
                ok: [134, 239, 172],
                warn: [253, 224, 71],
                danger: [252, 165, 165],
                panel_alpha: 1.0,
            },
            ThemeId::Oled => Theme {
                bg_top: [5, 5, 6],
                bg_bot: [0, 0, 0],
                card: [17, 17, 20],
                card_hi: [28, 28, 33],
                text: [250, 250, 250],
                muted: [148, 148, 158],
                accent: [255, 255, 255],
                on_accent: [10, 10, 10],
                ok: [74, 222, 128],
                warn: [251, 191, 36],
                danger: [248, 113, 113],
                panel_alpha: 1.0,
            },
            ThemeId::Glass => Theme {
                bg_top: [46, 55, 70],
                bg_bot: [16, 20, 27],
                card: [62, 73, 90],
                card_hi: [80, 93, 112],
                text: [246, 249, 255],
                muted: [168, 180, 198],
                accent: [147, 197, 253],
                on_accent: [11, 22, 38],
                ok: [110, 231, 183],
                warn: [253, 224, 71],
                danger: [252, 165, 165],
                panel_alpha: 0.45,
            },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg_top: [u8; 3],
    pub bg_bot: [u8; 3],
    pub card: [u8; 3],
    pub card_hi: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    pub ok: [u8; 3],
    pub warn: [u8; 3],
    pub danger: [u8; 3],
    /// Opacidad del fondo del panel (1.0 = opaco; < 1 deja ver el escritorio).
    pub panel_alpha: f32,
}

/// Máximo de elementos en el historial del portapapeles.
pub const MAX_CLIPS: usize = 60;

// ---------------------------------------------------------------------------
// Ajustes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Mode {
    /// Notch pegada al borde superior de la pantalla.
    Notch,
    /// Isla flotante, separada del borde superior.
    Island,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub theme: ThemeId,
    pub open_on_hover: bool,
    pub animations: bool,
    pub hide_from_capture: bool,
    pub fullscreen_autohide: bool,
    pub clock_24h: bool,
    pub clock_seconds: bool,
    pub focus_minutes: u32,
    pub break_minutes: u32,
    pub text_scale_pct: u16,
    pub collapsed_scale_pct: u16,
    pub expanded_scale_pct: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Notch,
            theme: ThemeId::Oled,
            open_on_hover: true,
            animations: true,
            hide_from_capture: false,
            fullscreen_autohide: true,
            clock_24h: true,
            clock_seconds: false,
            focus_minutes: 25,
            break_minutes: 5,
            text_scale_pct: 100,
            collapsed_scale_pct: 100,
            expanded_scale_pct: 100,
        }
    }
}

// ---------------------------------------------------------------------------
// Datos persistentes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Phase {
    Focus,
    Break,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusState {
    pub phase: Phase,
    pub running: bool,
    /// Milisegundos restantes de la fase actual.
    pub remaining_ms: u64,
    /// Duración total de la fase actual en milisegundos.
    pub total_ms: u64,
    pub completed_today: u32,
    /// Día local en formato YYYY-MM-DD para reiniciar el contador.
    pub day: String,
}

impl Default for FocusState {
    fn default() -> Self {
        let total = 25 * 60 * 1000;
        Self {
            phase: Phase::Focus,
            running: false,
            remaining_ms: total,
            total_ms: total,
            completed_today: 0,
            day: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub created: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ClipItem {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    pub created: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ShelfItem {
    pub path: String,
    pub added: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LauncherItem {
    pub id: u64,
    pub name: String,
    pub path: String, // ej. "notepad.exe", "wt.exe", "https://github.com", o ruta completa
}

#[derive(Clone, Serialize, Deserialize)]
pub struct QuickAction {
    pub id: u64,
    pub name: String,
    pub command: String, // ms-settings:..., comando o URL
}

#[derive(Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum NotificationKind {
    #[default]
    Info,
    Clipboard,
    Media,
    Battery,
    Focus,
    Note,
    Weather,
    Perf,
    Wifi,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NotificationItem {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub kind: NotificationKind,
    pub created: u64,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WeatherState {
    pub temp_c: i32,
    pub condition: String, // ej. "Parcialmente nublado", "Soleado", "Lluvia"
    pub location: String,  // ej. "Madrid"
    pub updated_at: u64,
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PerfTarget {
    pub name: String,  // exe name, ej "game.exe"
    pub title: String, // nombre amigable
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppData {
    pub notes: Vec<Note>,
    pub clips: Vec<ClipItem>,
    pub shelf: Vec<ShelfItem>,
    pub launcher: Vec<LauncherItem>,
    pub quick_actions: Vec<QuickAction>,
    pub notifications: Vec<NotificationItem>,
    pub weather: WeatherState,
    pub perf_target: Option<PerfTarget>,
    pub focus: FocusState,
    pub next_id: u64,
}

impl AppData {
    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Guarda una notificación en el historial (más reciente primero, máx. 100).
    pub fn add_notification(&mut self, title: String, body: String, kind: NotificationKind) -> u64 {
        let id = self.new_id();
        self.notifications.insert(
            0,
            NotificationItem {
                id,
                title,
                body,
                kind,
                created: now_unix(),
            },
        );
        self.notifications.truncate(100);
        id
    }

    pub fn seed_launcher_defaults(&mut self) {
        if !self.launcher.is_empty() {
            return;
        }
        let defaults: &[(&str, &str)] = &[
            ("Explorador", "explorer.exe"),
            ("Bloc de notas", "notepad.exe"),
            ("Calculadora", "calc.exe"),
            ("Configuración", "ms-settings:"),
            ("Terminal", "wt.exe"),
            ("Captura", "ms-screenclip:"),
            ("Paint", "mspaint.exe"),
            ("Administrador de tareas", "taskmgr.exe"),
        ];
        for (name, path) in defaults {
            let id = self.new_id();
            self.launcher.push(LauncherItem {
                id,
                name: (*name).to_string(),
                path: (*path).to_string(),
            });
        }
    }

    pub fn seed_quick_actions_defaults(&mut self) {
        if !self.quick_actions.is_empty() {
            return;
        }
        let defaults: &[(&str, &str)] = &[
            ("Wi‑Fi", "ms-settings:network-wifi"),
            ("Bluetooth", "ms-settings:bluetooth"),
            ("Modo avión", "ms-settings:network-airplanemode"),
            ("Ahorro de energía", "ms-settings:batterysaver"),
            ("Proyectar", "ms-settings:project"),
            ("Pantalla", "ms-settings:display"),
            ("Sonido", "ms-settings:sound"),
            ("Notificaciones", "ms-settings:notifications"),
            ("VPN", "ms-settings:network-vpn"),
            ("Hotspot móvil", "ms-settings:network-mobilehotspot"),
        ];
        for (name, cmd) in defaults {
            let id = self.new_id();
            self.quick_actions.push(QuickAction {
                id,
                name: (*name).to_string(),
                command: (*cmd).to_string(),
            });
        }
    }

    /// Añade texto al historial. Devuelve `true` si era nuevo.
    pub fn add_clip(&mut self, text: String) -> bool {
        if let Some(pos) = self.clips.iter().position(|c| c.text == text) {
            let mut item = self.clips.remove(pos);
            item.created = now_unix();
            // Los fijados se quedan arriba; el resto, al principio.
            if item.pinned {
                let insert_at = self.clips.iter().take_while(|c| c.pinned).count();
                self.clips.insert(insert_at, item);
            } else {
                self.clips.insert(0, item);
            }
            return false;
        }
        let id = self.new_id();
        let item = ClipItem {
            id,
            text,
            pinned: false,
            created: now_unix(),
        };
        let insert_at = self.clips.iter().take_while(|c| c.pinned).count();
        self.clips.insert(insert_at, item);
        // Límite: 60 elementos; los fijados nunca se descartan.
        while self.clips.len() > MAX_CLIPS {
            if let Some(pos) = self.clips.iter().rposition(|c| !c.pinned) {
                self.clips.remove(pos);
            } else {
                break;
            }
        }
        true
    }

    /// Ordena el historial: fijados primero (más recientes arriba) y luego el resto.
    pub fn sorted_clips(&self) -> Vec<&ClipItem> {
        let mut v: Vec<&ClipItem> = self.clips.iter().collect();
        v.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.created.cmp(&a.created)));
        v
    }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_ago(created: u64, now: u64) -> String {
    let diff = now.saturating_sub(created);
    match diff {
        0..=4 => "ahora".to_string(),
        5..=59 => format!("hace {} s", diff),
        60..=3599 => format!("hace {} min", diff / 60),
        3600..=86399 => format!("hace {} h", diff / 3600),
        _ => format!("hace {} d", diff / 86400),
    }
}

pub fn format_mmss(ms: u64) -> String {
    let total_secs = (ms + 999) / 1000;
    let m = total_secs / 60;
    let s = total_secs % 60;
    format!("{:02}:{:02}", m, s)
}

pub fn format_media_time(ms: u64) -> String {
    let total_secs = ms / 1000;
    let m = total_secs / 60;
    let s = total_secs % 60;
    format!("{}:{:02}", m, s)
}
