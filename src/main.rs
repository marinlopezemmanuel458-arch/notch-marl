//! Notch Marl (Rust): notch / isla dinámica nativa para Windows.
//!
//! Uso:
//!   notch-marl                         Inicia la aplicación.
//!   notch-marl notify "Título" "Texto" Muestra una notificación personalizada.
//!   notch-marl quit                    Cierra la instancia en ejecución.

// Sin ventana de consola al iniciar la app (el modo CLI se conecta a la consola padre).
#![windows_subsystem = "windows"]

mod app;
#[cfg(debug_assertions)]
mod dump;
mod gpu;
mod model;
mod platform;
mod render;
mod worker;

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, FindWindowW, GetMessageW, LoadCursorW, RegisterClassExW,
    SendMessageW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, MSG,
    SW_SHOWNOACTIVATE, WNDCLASSEXW, WM_COPYDATA, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use app::{wndproc, App};
use render::{WIN_H, WIN_W};
use worker::Snapshot;

const CLASS_NAME: &str = "NotchPillRsWindow";
const COPYDATA_NOTIFY: usize = 0x4E50;
const COPYDATA_QUIT: usize = 0x4E51;

fn print_help() {
    println!("Notch Marl (Rust) — notch / isla dinámica para Windows\n");
    println!("Uso:");
    println!("  notch-marl                              Inicia la aplicación");
    println!("  notch-marl notify \"Título\" \"Mensaje\"   Muestra una notificación en la isla");
    println!("  notch-marl quit                         Cierra la instancia en ejecución\n");
    println!("Atajos:");
    println!("  Ctrl+Shift+N   Abrir / cerrar el panel");
    println!("  Rueda del ratón sobre la notch colapsada: volumen");
    println!("  Rueda del ratón con el panel abierto: cambia de pestaña");
    println!("  Clic derecho   Menú contextual (modo, tema, salir)");
    println!("\nDatos y ajustes: %APPDATA%\\NotchPill");
}

fn find_running() -> Option<HWND> {
    let class_w = platform::wide(CLASS_NAME);
    unsafe { FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()).ok() }
}

fn send_copydata(hwnd: HWND, dw_data: usize, bytes: &mut [u16]) -> bool {
    let cds = COPYDATASTRUCT {
        dwData: dw_data,
        cbData: (bytes.len() * 2) as u32,
        lpData: bytes.as_mut_ptr() as *mut c_void,
    };
    unsafe {
        SendMessageW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
        );
    }
    true
}

fn cli_notify(args: &[String]) -> i32 {
    let Some(hwnd) = find_running() else {
        eprintln!("Notch Marl no está en ejecución. Inícialo primero con: notch-marl");
        return 1;
    };
    let title = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "Notificación".to_string());
    let body = args.get(3).cloned().unwrap_or_default();
    let mut units: Vec<u16> = Vec::new();
    units.extend(title.encode_utf16());
    units.push(0);
    units.extend(body.encode_utf16());
    units.push(0);
    send_copydata(hwnd, COPYDATA_NOTIFY, &mut units);
    0
}

fn cli_quit() -> i32 {
    match find_running() {
        Some(hwnd) => {
            let mut empty: Vec<u16> = Vec::new();
            send_copydata(hwnd, COPYDATA_QUIT, &mut empty);
            println!("Notch Marl cerrándose…");
            0
        }
        None => {
            println!("Notch Marl no está en ejecución.");
            0
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        // Modo CLI: usar la consola del proceso padre para mostrar la salida.
        unsafe {
            let _ = windows::Win32::System::Console::AttachConsole(
                windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
    }
    #[cfg(debug_assertions)]
    if args.get(1).map(|s| s.as_str()) == Some("--dump-frames") {
        let dir = args
            .get(2)
            .cloned()
            .unwrap_or_else(|| "frames".to_string());
        dump::run(&dir);
        return;
    }
    if let Some(cmd) = args.get(1) {
        match cmd.as_str() {
            "notify" => std::process::exit(cli_notify(&args)),
            "quit" | "exit" => std::process::exit(cli_quit()),
            "help" | "--help" | "-h" | "/?" => {
                print_help();
                return;
            }
            other => {
                eprintln!("Comando desconocido: {other}\n");
                print_help();
                std::process::exit(2);
            }
        }
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    if find_running().is_some() {
        println!("Notch Marl ya está en ejecución.");
        return;
    }

    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            eprintln!("No se pudo obtener el módulo actual.");
            return;
        };
        let class_w = platform::wide(CLASS_NAME);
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

        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32;
        let scale = (dpi / 96.0).clamp(1.0, 4.0);
        let (mx, my, mw, _mh) = platform::primary_monitor_rect();
        let pw = (WIN_W * scale).round() as i32;
        let ph = (WIN_H * scale).round() as i32;
        let wx = mx + (mw - pw) / 2;
        let wy = my;

        let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = match CreateWindowExW(
            ex_style,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(platform::wide("Notch Marl").as_ptr()),
            WS_POPUP,
            wx,
            wy,
            pw,
            ph,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("No se pudo crear la ventana: {e}");
                return;
            }
        };

        let (cmd_tx, cmd_rx) = mpsc::channel::<worker::WorkerCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<Snapshot>();
        let app = App::new(hwnd, cmd_tx, snap_rx, scale, wx, wy);
        let app_ptr = Box::into_raw(Box::new(app));
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            app_ptr as isize,
        );

        // Hilo trabajador (medios, audio, batería, CPU/RAM, pantalla completa…)
        let worker_handle = worker::spawn(hwnd.0 as isize, cmd_rx, snap_tx);

        // Aceptar archivos arrastrados y mostrar sin activar.
        DragAcceptFiles(hwnd, true);
        let app = &mut *app_ptr;
        app.init_window();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Bucle de mensajes
        let mut msg = MSG::default();
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Esperar brevemente al trabajador para que cierre limpio.
        let _ = app.cmd_tx.send(worker::WorkerCmd::Shutdown);
        drop(worker_handle);
    }
}
