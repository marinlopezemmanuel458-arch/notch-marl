//! Utilidades de plataforma: presentación por capas, portapapeles, rutas, etc.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::slice;
use std::time::Duration;

use tiny_skia::Pixmap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HANDLE, HGLOBAL, HWND, POINT, SIZE, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, AC_SRC_ALPHA,
    AC_SRC_OVER, BLENDFUNCTION,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, SetWindowDisplayAffinity, UpdateLayeredWindow, SW_SHOWNORMAL,
    ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

const CF_UNICODETEXT: u32 = 13;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Presentación de la ventana por capas (UpdateLayeredWindow)
// ---------------------------------------------------------------------------

pub struct Presenter {
    hwnd: HWND,
    screen_dc: HDC,
    mem_dc: HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pt_dst: POINT,
    size: SIZE,
    blend: BLENDFUNCTION,
    w: usize,
    h: usize,
}

impl Presenter {
    pub fn new(hwnd: HWND, x: i32, y: i32, w: u32, h: u32) -> Result<Self, String> {
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.0.is_null() {
                return Err("GetDC falló".into());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.0.is_null() {
                ReleaseDC(None, screen_dc);
                return Err("CreateCompatibleDC falló".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = null_mut();
            let hbmp = match CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                    return Err(format!("CreateDIBSection falló: {e}"));
                }
            };
            let old = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
            Ok(Self {
                hwnd,
                screen_dc,
                mem_dc,
                hbmp,
                old,
                bits: bits as *mut u8,
                pt_dst: POINT { x, y },
                size: SIZE {
                    cx: w as i32,
                    cy: h as i32,
                },
                blend: BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                },
                w: w as usize,
                h: h as usize,
            })
        }
    }

    pub fn present(&mut self, pix: &Pixmap) {
        let src = pix.data();
        let len = (self.w * self.h * 4).min(src.len());
        unsafe {
            let dst = slice::from_raw_parts_mut(self.bits, len);
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
            let pt_src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                self.hwnd,
                self.screen_dc,
                Some(&self.pt_dst),
                Some(&self.size),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&self.blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

// ---------------------------------------------------------------------------
// Monitor principal
// ---------------------------------------------------------------------------

/// Rectángulo del monitor principal en píxeles físicos: (x, y, ancho, alto).
pub fn primary_monitor_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let pt = POINT { x: 0, y: 0 };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            (
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right - mi.rcMonitor.left,
                mi.rcMonitor.bottom - mi.rcMonitor.top,
            )
        } else {
            (0, 0, 1920, 1080)
        }
    }
}

pub fn set_capture_hidden(hwnd: HWND, hidden: bool) {
    unsafe {
        let _ = SetWindowDisplayAffinity(
            hwnd,
            if hidden { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE },
        );
    }
}

// ---------------------------------------------------------------------------
// Inicio con Windows
// ---------------------------------------------------------------------------

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "NotchMarl";

fn package_family_name() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
    unsafe {
        let mut len = 0u32;
        let _ = GetCurrentPackageFamilyName(&mut len, PWSTR::null());
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if GetCurrentPackageFamilyName(&mut len, PWSTR(buf.as_mut_ptr())).0 != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

fn autostart_command() -> String {
    // Si la app corre con identidad de paquete, iniciar por el paquete
    // (así conserva el permiso de notificaciones al arrancar con Windows).
    if let Some(family) = package_family_name() {
        return format!("explorer.exe \"shell:AppsFolder\\{}!NotchPill\"", family);
    }
    match std::env::current_exe() {
        Ok(p) => format!("\"{}\"", p.display()),
        Err(_) => String::new(),
    }
}

fn wait_op<T: windows::core::RuntimeType + 'static>(
    op: windows::Foundation::IAsyncOperation<T>,
) -> Option<T> {
    use windows::Foundation::AsyncStatus;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    loop {
        match op.Status() {
            Ok(s) if s == AsyncStatus::Completed => return op.GetResults().ok(),
            Ok(s) if s == AsyncStatus::Error || s == AsyncStatus::Canceled => return None,
            _ => {}
        }
        if std::time::Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

fn startup_task() -> Option<windows::ApplicationModel::StartupTask> {
    use windows::core::HSTRING;
    package_family_name()?;
    let op = windows::ApplicationModel::StartupTask::GetAsync(&HSTRING::from("NotchMarlStartup")).ok()?;
    wait_op(op)
}

pub fn autostart_enabled() -> bool {
    use windows::ApplicationModel::StartupTaskState;
    if let Some(task) = startup_task() {
        if let Ok(state) = task.State() {
            return state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy;
        }
    }
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(wide(RUN_KEY).as_ptr()), 0, KEY_READ, &mut key).0 != 0 {
            return false;
        }
        let mut size = 0u32;
        let res = RegQueryValueExW(
            key,
            PCWSTR(wide(RUN_VALUE).as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        res.0 == 0
    }
}

pub fn set_autostart(enable: bool) {
    if let Some(task) = startup_task() {
        unsafe {
            if enable {
                if let Ok(op) = task.RequestEnableAsync() {
                    let _ = wait_op(op);
                }
            } else {
                let _ = task.Disable();
            }
        }
        return;
    }
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(RUN_KEY).as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
        .0 != 0
        {
            return;
        }
        if enable {
            let cmd = autostart_command();
            let data: Vec<u8> = cmd
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(|c| c.to_le_bytes())
                .collect();
            let _ = RegSetValueExW(
                key,
                PCWSTR(wide(RUN_VALUE).as_ptr()),
                0,
                REG_SZ,
                Some(&data),
            );
        } else {
            let _ = RegDeleteValueW(key, PCWSTR(wide(RUN_VALUE).as_ptr()));
        }
        let _ = RegCloseKey(key);
    }
}

// ---------------------------------------------------------------------------
// Desenfoque del fondo (tema Glass)
// ---------------------------------------------------------------------------

/// Activa/desactiva el desenfoque del escritorio detrás de la ventana.
pub fn set_blur_behind(hwnd: HWND, enable: bool) {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Graphics::Dwm::{DwmEnableBlurBehindWindow, DWM_BLURBEHIND, DWM_BB_ENABLE};
    unsafe {
        let bb = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE,
            fEnable: BOOL::from(enable),
            ..Default::default()
        };
        let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
    }
}

/// Limita la ventana a un rectángulo redondeado (para el desenfoque del tema Glass).
pub fn set_window_region(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, radius: i32, round_top: bool) {
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, SetWindowRgn, HRGN, RGN_OR,
    };
    unsafe {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = radius.max(0).min(w / 2).min(h / 2);
        let rgn = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, r * 2, r * 2);
        if rgn.is_invalid() {
            return;
        }
        if !round_top && r > 0 {
            // Esquinas superiores rectas (notch pegada al borde).
            let top = CreateRectRgn(x, y, x + w, y + r);
            if !top.is_invalid() {
                let _ = CombineRgn(rgn, rgn, top, RGN_OR);
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(top);
            }
        }
        // SetWindowRgn toma posesión de la región si tiene éxito.
        let _ = SetWindowRgn(hwnd, rgn, true);
    }
}

pub fn clear_window_region(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(
            hwnd,
            windows::Win32::Graphics::Gdi::HRGN::default(),
            true,
        );
    }
}

#[allow(dead_code)]
pub fn is_capture_hidden(hwnd: HWND) -> bool {
    unsafe {
        let mut aff: u32 = 0;
        if GetWindowDisplayAffinity(hwnd, &mut aff).is_ok() {
            aff == WDA_EXCLUDEFROMCAPTURE.0
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Portapapeles
// ---------------------------------------------------------------------------

fn clipboard_format(name: &str) -> u32 {
    let w = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

/// Lee texto del portapapeles respetando los formatos de exclusión que usan
/// los gestores de contraseñas y el propio Windows.
pub fn clipboard_read_text() -> Option<String> {
    let exclude_fmt = clipboard_format("ExcludeClipboardContentFromMonitorProcessing");
    let history_fmt = clipboard_format("CanIncludeInClipboardHistory");
    unsafe {
        for _ in 0..6 {
            if OpenClipboard(None).is_ok() {
                let result = (|| -> Option<String> {
                    if exclude_fmt != 0 && IsClipboardFormatAvailable(exclude_fmt).is_ok() {
                        return None;
                    }
                    if history_fmt != 0 && IsClipboardFormatAvailable(history_fmt).is_ok() {
                        if let Ok(h) = GetClipboardData(history_fmt) {
                            let hg = HGLOBAL(h.0);
                            let p = GlobalLock(hg) as *const u32;
                            if !p.is_null() {
                                let v = *p;
                                let _ = GlobalUnlock(hg);
                                if v == 0 {
                                    return None;
                                }
                            }
                        }
                    }
                    if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                        return None;
                    }
                    let h = GetClipboardData(CF_UNICODETEXT).ok()?;
                    let hg = HGLOBAL(h.0);
                    let p = GlobalLock(hg) as *const u16;
                    if p.is_null() {
                        return None;
                    }
                    let bytes = GlobalSize(hg);
                    let max_units = bytes / 2;
                    let mut len = 0usize;
                    while len < max_units {
                        if *p.add(len) == 0 {
                            break;
                        }
                        len += 1;
                    }
                    let text = String::from_utf16_lossy(slice::from_raw_parts(p, len));
                    let _ = GlobalUnlock(hg);
                    if text.is_empty() {
                        None
                    } else {
                        Some(text)
                    }
                })();
                let _ = CloseClipboard();
                return result;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        None
    }
}

pub fn clipboard_write_text(text: &str) -> bool {
    unsafe {
        for _ in 0..6 {
            if OpenClipboard(None).is_ok() {
                let ok = (|| -> bool {
                    let _ = EmptyClipboard();
                    let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                    let bytes = w.len() * 2;
                    let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
                        return false;
                    };
                    let p = GlobalLock(h) as *mut u16;
                    if p.is_null() {
                        return false;
                    }
                    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                    let _ = GlobalUnlock(h);
                    SetClipboardData(CF_UNICODETEXT, HANDLE(h.0)).is_ok()
                })();
                let _ = CloseClipboard();
                if ok {
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Explorer / rutas
// ---------------------------------------------------------------------------

pub fn shell_open(path: &str) {
    let w = wide(path);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn reveal_in_explorer(path: &str) {
    let params = wide(&format!("/select,\"{}\"", path));
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wide("open").as_ptr()),
            PCWSTR(wide("explorer.exe").as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("NotchPill");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn file_name_of(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

pub fn parent_dir_of(path: &str) -> String {
    std::path::Path::new(path)
        .parent()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Fecha y hora local
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct LocalNow {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

pub fn local_now() -> LocalNow {
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    LocalNow {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
        weekday: st.wDayOfWeek,
        hour: st.wHour,
        minute: st.wMinute,
        second: st.wSecond,
    }
}

impl LocalNow {
    pub fn date_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn date_long(&self) -> String {
        const WD: [&str; 7] = ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"];
        const MONTHS: [&str; 13] = [
            "", "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ];
        let wd = WD[(self.weekday as usize) % 7];
        let mon = MONTHS[(self.month as usize).min(12)];
        format!("{}, {} {}", wd, self.day, mon)
    }

    /// Devuelve (hora principal, sufijo AM/PM).
    pub fn clock(&self, h24: bool, seconds: bool) -> (String, String) {
        if h24 {
            let main = if seconds {
                format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
            } else {
                format!("{:02}:{:02}", self.hour, self.minute)
            };
            (main, String::new())
        } else {
            let h = self.hour % 12;
            let h = if h == 0 { 12 } else { h };
            let main = if seconds {
                format!("{}:{:02}:{:02}", h, self.minute, self.second)
            } else {
                format!("{}:{:02}", h, self.minute)
            };
            (main, if self.hour < 12 { "AM".into() } else { "PM".into() })
        }
    }
}
