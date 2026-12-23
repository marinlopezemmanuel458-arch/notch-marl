//! Modo de desarrollo: renderiza fotogramas de ejemplo a PNG sin mostrar la
//! ventana en pantalla. Se usa con `notch-marl --dump-frames <carpeta>`.

use std::mem::size_of;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

use tiny_skia::{IntSize, Pixmap};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, LoadCursorW, RegisterClassExW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{wndproc, App, Island, IslandKind};
use crate::model::{
    now_unix, ClipItem, FocusState, Mode, Note, Phase, ShelfItem, ThemeId,
};
use crate::platform::wide;
use crate::render::{Icon, WIN_H, WIN_W};
use crate::worker::{MediaState, Snapshot, WorkerCmd};

pub fn run(dir: &str) {
    let out_dir = PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&out_dir);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let class_w = wide("NotchPillDumpWindow");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance.into(),
            hIcon: Default::default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hIconSm: Default::default(),
        };
        RegisterClassExW(&wc);
        let scale = 1.0f32;
        let pw = (WIN_W * scale) as i32;
        let ph = (WIN_H * scale) as i32;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(wide("Notch Marl dump").as_ptr()),
            WS_POPUP,
            0,
            0,
            pw,
            ph,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };
        let (cmd_tx, _cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (_snap_tx, snap_rx) = mpsc::channel::<Snapshot>();
        let mut app = App::new(hwnd, cmd_tx, snap_rx, scale, 0, 0);

        // ----- Datos de ejemplo -----
        app.settings.theme = ThemeId::Obsidian;
        app.settings.mode = Mode::Notch;
        app.settings.focus_minutes = 25;
        app.data.next_id = 100;

        let now = now_unix();
        app.data.notes = vec![
            Note {
                id: 1,
                text: "Preparar la demo del viernes".into(),
                created: now - 600,
            },
            Note {
                id: 2,
                text: "Responder el correo de Marina".into(),
                created: now - 60,
            },
        ];
        app.data.clips = vec![
            ClipItem { id: 3, text: "https://github.com/Navneet035/NotchX".into(), pinned: true, created: now - 7200 },
            ClipItem { id: 4, text: "cargo build --release".into(), pinned: true, created: now - 900 },
            ClipItem { id: 5, text: "Línea uno\nLínea dos con un texto bastante más largo para probar el recorte y los estilos de la fila".into(), pinned: false, created: now - 40 },
            ClipItem { id: 6, text: "Q4 2026".into(), pinned: false, created: now - 180 },
            ClipItem { id: 7, text: "Reunión de equipo — martes 10:30, sala 3".into(), pinned: false, created: now - 400 },
            ClipItem { id: 8, text: "git commit -am \"Isla dinámica en Rust\"".into(), pinned: false, created: now - 1500 },
            ClipItem { id: 9, text: "Gracias por venir 😊".into(), pinned: false, created: now - 4000 },
            ClipItem { id: 10, text: "C:\\Users\\marin\\Documents\\informe.pdf".into(), pinned: false, created: now - 90_000 },
        ];
        app.data.shelf = vec![
            ShelfItem { path: "C:\\Windows\\System32\\notepad.exe".into(), added: now },
            ShelfItem { path: "C:\\Users\\marin\\source\\repos\\notch-marl-rs\\Cargo.toml".into(), added: now },
            ShelfItem { path: "C:\\Users\\marin\\Documents\\presupuesto-2026.xlsx".into(), added: now },
            ShelfItem { path: "C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg".into(), added: now },
            ShelfItem { path: "C:\\Users\\marin\\source\\repos\\notch-marl-rs\\README.md".into(), added: now },
            ShelfItem { path: "C:\\Users\\marin\\Downloads\\captura.png".into(), added: now },
        ];
        app.data.focus = FocusState {
            phase: Phase::Focus,
            running: true,
            remaining_ms: 18 * 60_000 + 42_000,
            total_ms: 25 * 60_000,
            completed_today: 3,
            day: String::new(),
        };

        let art = make_sample_art();
        let mut snap = Snapshot::default();
        snap.media = MediaState {
            has_session: true,
            title: "Ver Mairimashita! Iruma-kun 4th Season".into(),
            artist: "Banda sonora original".into(),
            album: "Temporada 4".into(),
            app: "Spotify".into(),
            playing: true,
            position_ms: 212_000,
            duration_ms: 1_500_000,
            can_next: true,
            can_prev: true,
            can_seek: true,
            art_id: 7,
        };
        snap.art = Some(Arc::new(crate::worker::ArtImage { w: 256, h: 256, pixels: Vec::new() }));
        snap.volume = 0.64;
        snap.muted = false;
        snap.battery_percent = Some(74);
        snap.battery_ac = true;
        snap.cpu = 0.37;
        snap.mem_used_gb = 9.8;
        snap.mem_total_gb = 15.3;
        snap.fullscreen = false;
        snap.perf = crate::worker::PerfSnapshot { target_name: "eldenring.exe".into(), running: true, cpu_pct: 42.3, mem_mb: 2048.0, fps: None };
        snap.weather = crate::worker::WeatherSnapshot {
            temp_c: 24,
            condition: "Parcialmente nublado".into(),
            location: "Ciudad de México".into(),
            updated_at: 1,
        };
        app.snap = snap;
        app.art = Some((7, Arc::new(art)));
        app.cpu_hist.clear();
        app.ram_hist.clear();
        for i in 0..40 {
            let t = i as f32;
            app.cpu_hist.push_back((0.32 + 0.18 * (t * 0.55).sin() + 0.10 * (t * 1.7).cos()).clamp(0.02, 0.98));
            app.ram_hist.push_back((0.58 + 0.04 * (t * 0.2).sin() + 0.008 * t).clamp(0.0, 1.0));
        }

        let save = |app: &mut App, name: &str| {
            app.render();
            let path = out_dir.join(format!("{name}.png"));
            let _ = app.pix.save_png(&path);
            println!("{}", path.display());
        };

        // ----- Escenarios -----
        // Pill colapsada (notch)
        app.expanded = false;
        app.open_x = 0.0;
        app.island = None;
        app.island_x = 0.0;
        save(&mut app, "01_collapsed_notch");

        // Pill colapsada con batería baja y sin música
        app.snap.battery_percent = Some(17);
        app.snap.battery_ac = false;
        app.snap.media.playing = false;
        save(&mut app, "02_collapsed_lowbattery");
        app.snap.battery_percent = Some(74);
        app.snap.battery_ac = true;
        app.snap.media.playing = true;

        // Panel expandido: todas las pestañas
        app.expanded = true;
        app.open_x = 1.0;
        let tabs = [
            (0usize, "03_tab_home"),
            (1, "04_tab_music"),
            (2, "05_tab_clipboard"),
            (3, "06_tab_shelf"),
            (4, "06b_tab_launcher"),
            (5, "06c_tab_perf"),
            (6, "07_tab_focus"),
            (7, "08_tab_settings"),
        ];
        for (i, name) in tabs {
            app.tab = i;
            save(&mut app, name);
        }

        // Estados vacíos
        app.tab = 1;
        app.snap.media.has_session = false;
        app.snap.media.playing = false;
        app.art = None;
        save(&mut app, "09_tab_music_empty");
        app.tab = 2;
        app.data.clips.clear();
        save(&mut app, "10_tab_clipboard_empty");
        app.tab = 3;
        app.data.shelf.clear();
        save(&mut app, "11_tab_shelf_empty");
        app.tab = 4;
        app.data.launcher.clear();
        save(&mut app, "11b_tab_launcher_empty");

        // Islas
        app.expanded = false;
        app.open_x = 0.0;
        app.island = Some(Island {
            kind: IslandKind::Volume,
            icon: Icon::Volume,
            title: "Volumen".into(),
            body: "62%".into(),
            progress: Some(0.62),
            width: 300.0,
        });
        app.island_x = 1.0;
        save(&mut app, "12_island_volume");

        app.island = Some(Island {
            kind: IslandKind::BatteryLow,
            icon: Icon::Battery,
            title: "Batería baja".into(),
            body: "Queda 12% — conecta el cargador".into(),
            progress: None,
            width: 420.0,
        });
        save(&mut app, "13_island_battery_low");

        app.island = Some(Island {
            kind: IslandKind::Caps,
            icon: Icon::Keyboard,
            title: "Bloq Mayús".into(),
            body: "Activado".into(),
            progress: None,
            width: 300.0,
        });
        save(&mut app, "14_island_caps");

        app.island = Some(Island {
            kind: IslandKind::Clipboard,
            icon: Icon::Clipboard,
            title: "Copiado al portapapeles".into(),
            body: "Línea uno Línea dos con un texto bastante más…".into(),
            progress: None,
            width: 400.0,
        });
        save(&mut app, "15_island_clipboard");

        app.island = Some(Island {
            kind: IslandKind::Focus,
            icon: Icon::Timer,
            title: "Enfoque completado".into(),
            body: "Descanso de 5 min".into(),
            progress: None,
            width: 400.0,
        });
        save(&mut app, "16_island_focus");

        app.island = Some(Island {
            kind: IslandKind::Battery,
            icon: Icon::Bolt,
            title: "Cargador conectado".into(),
            body: "Batería al 74%".into(),
            progress: None,
            width: 380.0,
        });
        save(&mut app, "17_island_battery");

        // Modo isla flotante (Aurora)
        app.settings.mode = Mode::Island;
        app.settings.theme = ThemeId::Aurora;
        app.island = None;
        app.island_x = 0.0;
        app.snap.media.has_session = true;
        app.snap.media.playing = true;
        app.art = Some((7, Arc::new(make_sample_art())));
        app.expanded = false;
        app.open_x = 0.0;
        save(&mut app, "18_island_mode_collapsed");

        app.expanded = true;
        app.open_x = 1.0;
        app.tab = 0;
        save(&mut app, "19_island_mode_home");
        app.tab = 4;
        save(&mut app, "20_island_mode_focus");

        app.expanded = false;
        app.open_x = 0.0;
        app.island = Some(Island {
            kind: IslandKind::Volume,
            icon: Icon::VolumeMute,
            title: "Volumen".into(),
            body: "Silenciado".into(),
            progress: Some(0.0),
            width: 300.0,
        });
        app.island_x = 1.0;
        save(&mut app, "21_island_mode_volume_mute");
        app.island = None;

        // Temas (pestaña Inicio, modo notch)
        app.settings.mode = Mode::Notch;
        app.expanded = true;
        app.open_x = 1.0;
        app.tab = 0;
        for (id, name) in [
            (ThemeId::Graphite, "22_theme_graphite"),
            (ThemeId::Midnight, "23_theme_midnight"),
            (ThemeId::Ember, "24_theme_ember"),
            (ThemeId::Rose, "25_theme_rose"),
            (ThemeId::Oled, "26_theme_oled"),
            (ThemeId::Obsidian, "27_theme_obsidian"),
        ] {
            app.settings.theme = id;
            save(&mut app, name);
        }

        // Hairline (pantalla completa)
        app.expanded = false;
        app.open_x = 0.0;
        app.snap.fullscreen = true;
        app.settings.fullscreen_autohide = true;
        save(&mut app, "28_fullscreen_hairline");
    }
}

fn make_sample_art() -> Pixmap {
    let n = 256usize;
    let mut data = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let fx = x as f32 / n as f32;
            let fy = y as f32 / n as f32;
            let mut r = 40.0 + 190.0 * fx;
            let mut g = 30.0 + 70.0 * fy + 40.0 * fx;
            let mut b = 120.0 + 100.0 * (1.0 - fy);
            // Círculo tipo sol
            let dx = fx - 0.62;
            let dy = fy - 0.36;
            let d = (dx * dx + dy * dy).sqrt();
            if d < 0.2 {
                let k = (1.0 - d / 0.2).clamp(0.0, 1.0);
                r = r * (1.0 - k) + 255.0 * k;
                g = g * (1.0 - k) + 214.0 * k;
                b = b * (1.0 - k) + 120.0 * k;
            }
            // Ondas oscuras en la parte inferior
            let wave = ((fx * 9.0 + fy * 5.0).sin() * 0.5 + 0.5) * (fy * 1.4).clamp(0.0, 1.0);
            r *= 1.0 - 0.35 * wave;
            g *= 1.0 - 0.35 * wave;
            b *= 1.0 - 0.25 * wave;
            let idx = (y * n + x) * 4;
            data[idx] = r.clamp(0.0, 255.0) as u8;
            data[idx + 1] = g.clamp(0.0, 255.0) as u8;
            data[idx + 2] = b.clamp(0.0, 255.0) as u8;
            data[idx + 3] = 255;
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(n as u32, n as u32).unwrap()).unwrap()
}
