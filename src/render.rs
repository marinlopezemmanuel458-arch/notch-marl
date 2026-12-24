//! Renderizado con tiny-skia + ab_glyph: pill, isla, panel expandido y pestañas.

use std::collections::VecDeque;
use std::sync::Arc;

use ab_glyph::{point, Font, FontVec, Glyph, GlyphId, PxScale, ScaleFont};
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LinearGradient, LineCap, LineJoin, Mask, Paint,
    Path, PathBuilder, Pixmap, PixmapPaint, Point, SpreadMode, Stroke, Transform,
};

use crate::app::{Action, App, Hot, Island, IslandKind, QuickPanel, Rect, RenderOut, ToggleKey};
use crate::model::{
    format_ago, format_mmss, format_media_time, now_unix, Mode, NotificationKind, Phase, Theme,
    ThemeId,
};
use crate::worker::QuickKind;

// ---------------------------------------------------------------------------
// Geometría lógica (px a 96 DPI)
// ---------------------------------------------------------------------------

pub const WIN_W: f32 = 560.0;
pub const WIN_H: f32 = 432.0;
pub const PANEL_W: f32 = 500.0;
pub const PANEL_H: f32 = 384.0;

fn panel_h_for_tab(tab: usize) -> f32 {
    match tab {
        0 => 330.0, // Home compacto
        8 => 410.0, // Ajustes (más espacio + scroll interno)
        _ => PANEL_H,
    }
}
pub const FLOAT_TOP: f32 = 10.0;
pub const COLLAPSED_H: f32 = 36.0;
pub const ISLAND_H: f32 = 64.0;

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------
// Colores
// ---------------------------------------------------------------------------

pub fn c(rgb: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(rgb[0], rgb[1], rgb[2], (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn white(a: f32) -> Color {
    Color::from_rgba8(255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn black(a: f32) -> Color {
    Color::from_rgba8(0, 0, 0, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

fn with_alpha(mut color: Color, a: f32) -> Color {
    color.set_alpha(color.alpha() * a.clamp(0.0, 1.0));
    color
}

// ---------------------------------------------------------------------------
// Fuentes
// ---------------------------------------------------------------------------

pub struct Fonts {
    pub regular: FontVec,
    pub semibold: FontVec,
    pub bold: FontVec,
}

impl Fonts {
    pub fn load() -> Self {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let load = |names: &[&str]| -> FontVec {
            for n in names {
                let path = format!("{}\\Fonts\\{}", dir, n);
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Ok(f) = FontVec::try_from_vec(bytes) {
                        return f;
                    }
                }
            }
            // Último recurso: Arial.
            let fallback = format!("{}\\Fonts\\arial.ttf", dir);
            let bytes = std::fs::read(&fallback).expect("no se encontró ninguna fuente del sistema");
            FontVec::try_from_vec(bytes).expect("fuente inválida")
        };
        Self {
            regular: load(&["segoeui.ttf"]),
            semibold: load(&["seguisb.ttf", "segoeuib.ttf"]),
            bold: load(&["segoeuib.ttf", "seguisb.ttf"]),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FontKind {
    Regular,
    Semibold,
    Bold,
}

// ---------------------------------------------------------------------------
// Iconos vectoriales
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Home,
    Music,
    Clipboard,
    Folder,
    Timer,
    Sliders,
    Play,
    Pause,
    Prev,
    Next,
    Plus,
    Close,
    Check,
    ChevronUp,
    Trash,
    Star,
    StarFilled,
    Refresh,
    Volume,
    VolumeMute,
    Battery,
    Bolt,
    Keyboard,
    Bell,
    Apps,
    WeatherSun,
    WeatherCloud,
    WeatherRain,
    Gauge,
    Wifi,
    Bluetooth,
    Airplane,
    Projector,
    Lock,
}

// ---------------------------------------------------------------------------
// Pintor
// ---------------------------------------------------------------------------

pub struct Painter<'a> {
    pub pix: &'a mut Pixmap,
    pub scale: f32,
    pub ui_scale: f32,
    pub text_scale: f32,
    pub fonts: &'a Fonts,
}

impl<'a> Painter<'a> {
    fn s(&self, v: f32) -> f32 {
        v * self.scale * self.ui_scale
    }

    pub fn rrect_path(&self, x: f32, y: f32, w: f32, h: f32, r: [f32; 4]) -> Option<Path> {
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let x = self.s(x);
        let y = self.s(y);
        let w = self.s(w);
        let h = self.s(h);
        let m = w.min(h) * 0.5;
        let tl = self.s(r[0]).clamp(0.0, m);
        let tr = self.s(r[1]).clamp(0.0, m);
        let br = self.s(r[2]).clamp(0.0, m);
        let bl = self.s(r[3]).clamp(0.0, m);
        let k = 0.5522848;
        let mut pb = PathBuilder::new();
        pb.move_to(x + tl, y);
        pb.line_to(x + w - tr, y);
        if tr > 0.0 {
            pb.cubic_to(x + w - tr + k * tr, y, x + w, y + tr - k * tr, x + w, y + tr);
        }
        pb.line_to(x + w, y + h - br);
        if br > 0.0 {
            pb.cubic_to(x + w, y + h - br + k * br, x + w - br + k * br, y + h, x + w - br, y + h);
        }
        pb.line_to(x + bl, y + h);
        if bl > 0.0 {
            pb.cubic_to(x + bl - k * bl, y + h, x, y + h - bl + k * bl, x, y + h - bl);
        }
        pb.line_to(x, y + tl);
        if tl > 0.0 {
            pb.cubic_to(x, y + tl - k * tl, x + tl - k * tl, y, x + tl, y);
        }
        pb.close();
        pb.finish()
    }

    pub fn fill_rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: [f32; 4], color: Color) {
        if let Some(path) = self.rrect_path(x, y, w, h, r) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            self.pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    pub fn fill_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        self.fill_rrect(x, y, w, h, [r, r, r, r], color);
    }

    pub fn fill_rrect_grad(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: [f32; 4],
        top: Color,
        bottom: Color,
    ) {
        let Some(path) = self.rrect_path(x, y, w, h, r) else {
            return;
        };
        let shader = LinearGradient::new(
            Point::from_xy(self.s(x), self.s(y)),
            Point::from_xy(self.s(x), self.s(y + h)),
            vec![GradientStop::new(0.0, top), GradientStop::new(1.0, bottom)],
            SpreadMode::Pad,
            Transform::identity(),
        );
        let mut paint = Paint::default();
        paint.anti_alias = true;
        if let Some(sh) = shader {
            paint.shader = sh;
        } else {
            paint.set_color(top);
        }
        self.pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    pub fn stroke_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color, width: f32) {
        if let Some(path) = self.rrect_path(x, y, w, h, [r, r, r, r]) {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: self.s(width),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            self.pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: Color) {
        let Some(rect) = tiny_skia::Rect::from_ltrb(self.s(cx - r), self.s(cy - r), self.s(cx + r), self.s(cy + r)) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_oval(rect);
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        self.pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, color: Color, width: f32) {
        let Some(rect) = tiny_skia::Rect::from_ltrb(self.s(cx - r), self.s(cy - r), self.s(cx + r), self.s(cy + r)) else {
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_oval(rect);
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: self.s(width),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        self.pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    pub fn stroke_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        self.stroke_poly(&[(x1, y1), (x2, y2)], color, width);
    }

    pub fn stroke_poly(&mut self, pts: &[(f32, f32)], color: Color, width: f32) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(self.s(pts[0].0), self.s(pts[0].1));
        for (x, y) in &pts[1..] {
            pb.line_to(self.s(*x), self.s(*y));
        }
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: self.s(width),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    pub fn fill_poly(&mut self, pts: &[(f32, f32)], color: Color) {
        if pts.len() < 3 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(self.s(pts[0].0), self.s(pts[0].1));
        for (x, y) in &pts[1..] {
            pb.line_to(self.s(*x), self.s(*y));
        }
        pb.close();
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        self.pix.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    /// Arco en radianes; ángulos crecientes = sentido horario en pantalla.
    pub fn stroke_arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        start: f32,
        sweep: f32,
        color: Color,
        width: f32,
    ) {
        if sweep.abs() < 0.0001 || r <= 0.0 {
            return;
        }
        let segs = (((sweep.abs() * r * self.scale) / 3.0).ceil() as usize).clamp(8, 240);
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let a = start + sweep * (i as f32 / segs as f32);
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
        self.stroke_poly(&pts, color, width);
    }

    pub fn stroke_arc_butt(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        start: f32,
        sweep: f32,
        color: Color,
        width: f32,
    ) {
        if sweep.abs() < 0.0001 || r <= 0.0 {
            return;
        }
        let segs = (((sweep.abs() * r * self.scale) / 3.0).ceil() as usize).clamp(8, 240);
        let mut pb = PathBuilder::new();
        for i in 0..=segs {
            let a = start + sweep * (i as f32 / segs as f32);
            let x = self.s(cx + r * a.cos());
            let y = self.s(cy + r * a.sin());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        let Some(path) = pb.finish() else { return };
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: self.s(width),
            line_cap: LineCap::Round,
            ..Default::default()
        };
        self.pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    fn font(&self, kind: FontKind) -> &FontVec {
        match kind {
            FontKind::Regular => &self.fonts.regular,
            FontKind::Semibold => &self.fonts.semibold,
            FontKind::Bold => &self.fonts.bold,
        }
    }

    pub fn measure(&self, text: &str, size: f32, kind: FontKind) -> f32 {
        let size = size * self.text_scale;
        let font = self.font(kind);
        let scaled = font.as_scaled(PxScale::from(self.s(size)));
        let mut width = 0.0f32;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                width += scaled.kern(p, gid);
            }
            width += scaled.h_advance(gid);
            prev = Some(gid);
        }
        width / self.scale
    }

    fn draw_glyphs(
        &mut self,
        font: &FontVec,
        text: &str,
        pen_x: f32,
        baseline: f32,
        size_px: f32,
        color: Color,
    ) -> f32 {
        let scaled = font.as_scaled(PxScale::from(size_px));
        let mut caret = pen_x;
        let mut prev: Option<GlyphId> = None;
        let (cr, cg, cb, ca) = (color.red(), color.green(), color.blue(), color.alpha());
        let w = self.pix.width() as i32;
        let h = self.pix.height() as i32;
        let data = self.pix.data_mut();
        for ch in text.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                caret += scaled.kern(p, gid);
            }
            let glyph = Glyph {
                id: gid,
                scale: PxScale::from(size_px),
                position: point(0.0, 0.0),
            };
            if let Some(outline) = scaled.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                let ox = caret + bounds.min.x;
                let oy = baseline + bounds.min.y;
                outline.draw(|gx, gy, cov| {
                    let px = ox as i32 + gx as i32;
                    let py = oy as i32 + gy as i32;
                    if px < 0 || py < 0 || px >= w || py >= h {
                        return;
                    }
                    let sa = cov * ca;
                    if sa <= 0.0 {
                        return;
                    }
                    let idx = ((py * w + px) * 4) as usize;
                    let inv = 1.0 - sa;
                    data[idx] = (cr * sa * 255.0 + data[idx] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                    data[idx + 1] = (cg * sa * 255.0 + data[idx + 1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                    data[idx + 2] = (cb * sa * 255.0 + data[idx + 2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                    data[idx + 3] = (sa * 255.0 + data[idx + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                });
            }
            caret += scaled.h_advance(gid);
            prev = Some(gid);
        }
        (caret - pen_x) / self.scale
    }

    /// Dibuja texto con la línea base en `baseline` (coordenadas lógicas).
    pub fn text(
        &mut self,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        color: Color,
        kind: FontKind,
    ) -> f32 {
        if text.is_empty() || color.alpha() <= 0.0 {
            return 0.0;
        }
        let size = size * self.text_scale;
        let font = match kind {
            FontKind::Regular => &self.fonts.regular,
            FontKind::Semibold => &self.fonts.semibold,
            FontKind::Bold => &self.fonts.bold,
        };
        let size_px = self.s(size);
        let pen = self.s(x);
        let base = self.s(baseline);
        let adv = self.draw_glyphs(font, text, pen, base, size_px, color);
        adv / self.scale
    }

    /// Texto centrado horizontal y verticalmente (aproximación por altura de mayúsculas).
    pub fn text_center(
        &mut self,
        text: &str,
        cx: f32,
        cy: f32,
        size: f32,
        color: Color,
        kind: FontKind,
    ) {
        let w = self.measure(text, size, kind);
        let scaled = size * self.text_scale;
        self.text(text, cx - w * 0.5, cy + scaled * 0.355, size, color, kind);
    }

    pub fn text_right(
        &mut self,
        text: &str,
        right: f32,
        baseline: f32,
        size: f32,
        color: Color,
        kind: FontKind,
    ) -> f32 {
        let w = self.measure(text, size, kind);
        self.text(text, right - w, baseline, size, color, kind);
        w
    }

    pub fn fit(&self, text: &str, max_w: f32, size: f32, kind: FontKind) -> String {
        if max_w <= 0.0 {
            return String::new();
        }
        if self.measure(text, size, kind) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let mut s: String = chars[..mid].iter().collect();
            s.push('…');
            if self.measure(&s, size, kind) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let mut s: String = chars[..lo].iter().collect();
        s = s.trim_end().to_string();
        s.push('…');
        s
    }

    pub fn wrap(
        &self,
        text: &str,
        max_w: f32,
        size: f32,
        kind: FontKind,
        max_lines: usize,
    ) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in text.split_whitespace() {
            let candidate = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{} {}", cur, word)
            };
            if self.measure(&candidate, size, kind) <= max_w {
                cur = candidate;
            } else {
                if !cur.is_empty() {
                    lines.push(cur);
                    cur = String::new();
                    if lines.len() >= max_lines {
                        break;
                    }
                }
                cur = if self.measure(word, size, kind) > max_w {
                    self.fit(word, max_w, size, kind)
                } else {
                    word.to_string()
                };
            }
        }
        if lines.len() < max_lines && !cur.is_empty() {
            lines.push(cur);
        }
        lines.truncate(max_lines);
        lines
    }

    /// Dibuja un icono vectorial centrado en (cx, cy) con un tamaño nominal `size`.
    pub fn icon(&mut self, icon: Icon, cx: f32, cy: f32, size: f32, color: Color) {
        let u = size * 0.5;
        let sw = (size * 0.095).max(1.3);
        let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
        match icon {
            Icon::Home => {
                self.stroke_poly(&[p(-0.94, 0.04), p(0.0, -0.86), p(0.94, 0.04)], color, sw);
                self.stroke_poly(
                    &[p(-0.66, -0.18), p(-0.66, 0.82), p(0.66, 0.82), p(0.66, -0.18)],
                    color,
                    sw,
                );
                self.fill_round(cx - 0.2 * u, cy + 0.3 * u, 0.4 * u, 0.52 * u, 0.06 * u, color);
            }
            Icon::Music => {
                self.fill_circle(cx - 0.2 * u, cy + 0.5 * u, 0.37 * u, color);
                self.fill_round(cx + 0.07 * u, cy - 0.86 * u, 0.16 * u, 1.38 * u, 0.07 * u, color);
                self.stroke_poly(&[p(0.15, -0.82), p(0.6, -0.56), p(0.74, -0.16)], color, sw * 0.9);
            }
            Icon::Clipboard => {
                self.stroke_round(cx - 0.68 * u, cy - 0.48 * u, 1.36 * u, 1.34 * u, 0.22 * u, color, sw);
                self.fill_round(cx - 0.34 * u, cy - 0.86 * u, 0.68 * u, 0.44 * u, 0.15 * u, color);
                for yy in [-0.08f32, 0.25, 0.56] {
                    self.stroke_line(cx - 0.36 * u, cy + yy * u, cx + 0.36 * u, cy + yy * u, color, sw * 0.75);
                }
            }
            Icon::Folder => {
                self.stroke_poly(
                    &[
                        p(-0.9, 0.68),
                        p(-0.9, -0.58),
                        p(-0.22, -0.58),
                        p(0.04, -0.3),
                        p(0.9, -0.3),
                        p(0.9, 0.68),
                        p(-0.9, 0.68),
                    ],
                    color,
                    sw,
                );
            }
            Icon::Timer => {
                self.stroke_circle(cx, cy + 0.14 * u, 0.72 * u, color, sw);
                self.stroke_line(cx, cy - 0.86 * u, cx, cy - 0.6 * u, color, sw);
                self.stroke_poly(&[p(0.0, 0.14), p(0.0, -0.28), p(0.3, 0.14)], color, sw);
            }
            Icon::Sliders => {
                for (yy, kx) in [(-0.56f32, -0.28f32), (0.0, 0.32), (0.56, -0.06)] {
                    self.stroke_line(cx - 0.86 * u, cy + yy * u, cx + 0.86 * u, cy + yy * u, color, sw * 0.85);
                    self.fill_circle(cx + kx * u, cy + yy * u, 0.22 * u, color);
                }
            }
            Icon::Play => {
                self.fill_poly(&[p(-0.5, -0.78), p(0.82, 0.0), p(-0.5, 0.78)], color);
            }
            Icon::Pause => {
                self.fill_round(cx - 0.58 * u, cy - 0.78 * u, 0.4 * u, 1.56 * u, 0.12 * u, color);
                self.fill_round(cx + 0.18 * u, cy - 0.78 * u, 0.4 * u, 1.56 * u, 0.12 * u, color);
            }
            Icon::Prev => {
                self.fill_poly(&[p(0.42, -0.72), p(-0.62, 0.0), p(0.42, 0.72)], color);
                self.fill_round(cx - 0.88 * u, cy - 0.72 * u, 0.26 * u, 1.44 * u, 0.08 * u, color);
            }
            Icon::Next => {
                self.fill_poly(&[p(-0.42, -0.72), p(0.62, 0.0), p(-0.42, 0.72)], color);
                self.fill_round(cx + 0.62 * u, cy - 0.72 * u, 0.26 * u, 1.44 * u, 0.08 * u, color);
            }
            Icon::Plus => {
                self.stroke_line(cx - 0.72 * u, cy, cx + 0.72 * u, cy, color, sw);
                self.stroke_line(cx, cy - 0.72 * u, cx, cy + 0.72 * u, color, sw);
            }
            Icon::Close => {
                self.stroke_line(cx - 0.6 * u, cy - 0.6 * u, cx + 0.6 * u, cy + 0.6 * u, color, sw);
                self.stroke_line(cx + 0.6 * u, cy - 0.6 * u, cx - 0.6 * u, cy + 0.6 * u, color, sw);
            }
            Icon::Check => {
                self.stroke_poly(&[p(-0.74, 0.06), p(-0.22, 0.58), p(0.78, -0.54)], color, sw);
            }
            Icon::ChevronUp => {
                self.stroke_poly(&[p(-0.62, 0.28), p(0.0, -0.34), p(0.62, 0.28)], color, sw);
            }
            Icon::Trash => {
                self.stroke_line(cx - 0.82 * u, cy - 0.52 * u, cx + 0.82 * u, cy - 0.52 * u, color, sw);
                self.stroke_poly(&[p(-0.28, -0.52), p(-0.28, -0.8), p(0.28, -0.8), p(0.28, -0.52)], color, sw * 0.9);
                self.stroke_poly(&[p(-0.58, -0.38), p(-0.48, 0.82), p(0.48, 0.82), p(0.58, -0.38)], color, sw);
                self.stroke_line(cx - 0.18 * u, cy - 0.1 * u, cx - 0.15 * u, cy + 0.56 * u, color, sw * 0.75);
                self.stroke_line(cx + 0.18 * u, cy - 0.1 * u, cx + 0.15 * u, cy + 0.56 * u, color, sw * 0.75);
            }
            Icon::Star | Icon::StarFilled => {
                let mut pts = Vec::with_capacity(10);
                for i in 0..10 {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let rr = if i % 2 == 0 { 0.92 } else { 0.42 };
                    pts.push((cx + rr * u * a.cos(), cy + rr * u * a.sin()));
                }
                if icon == Icon::StarFilled {
                    self.fill_poly(&pts, color);
                } else {
                    let mut closed = pts.clone();
                    closed.push(pts[0]);
                    self.stroke_poly(&closed, color, sw * 0.85);
                }
            }
            Icon::Refresh => {
                let start = -0.7f32;
                let end = 4.36f32;
                let r = 0.66 * u;
                self.stroke_arc_butt(cx, cy, r, start, end - start, color, sw);
                let ex = cx + r * end.cos();
                let ey = cy + r * end.sin();
                let len = 0.4 * u;
                for sign in [-1.0f32, 1.0] {
                    let a = end + std::f32::consts::PI + sign * 0.62;
                    self.stroke_poly(&[(ex, ey), (ex + len * a.cos(), ey + len * a.sin())], color, sw);
                }
            }
            Icon::Volume | Icon::VolumeMute => {
                self.fill_poly(
                    &[
                        p(-0.86, -0.24),
                        p(-0.5, -0.24),
                        p(-0.04, -0.68),
                        p(-0.04, 0.68),
                        p(-0.5, 0.24),
                        p(-0.86, 0.24),
                    ],
                    color,
                );
                if icon == Icon::Volume {
                    self.stroke_arc_butt(cx + 0.02 * u, cy, 0.4 * u, -0.85, 1.7, color, sw * 0.85);
                    self.stroke_arc_butt(cx + 0.02 * u, cy, 0.7 * u, -0.85, 1.7, color, sw * 0.85);
                } else {
                    self.stroke_line(cx + 0.3 * u, cy - 0.28 * u, cx + 0.8 * u, cy + 0.28 * u, color, sw * 0.9);
                    self.stroke_line(cx + 0.8 * u, cy - 0.28 * u, cx + 0.3 * u, cy + 0.28 * u, color, sw * 0.9);
                }
            }
            Icon::Battery => {
                self.stroke_round(cx - 0.86 * u, cy - 0.36 * u, 1.52 * u, 0.72 * u, 0.2 * u, color, sw * 0.85);
                self.fill_round(cx + 0.72 * u, cy - 0.15 * u, 0.16 * u, 0.3 * u, 0.06 * u, color);
                self.fill_round(cx - 0.68 * u, cy - 0.18 * u, 0.9 * u, 0.36 * u, 0.1 * u, color);
            }
            Icon::Bolt => {
                self.fill_poly(
                    &[
                        p(0.14, -0.92),
                        p(-0.52, 0.08),
                        p(-0.06, 0.08),
                        p(-0.2, 0.92),
                        p(0.52, -0.14),
                        p(0.04, -0.14),
                    ],
                    color,
                );
            }
            Icon::Keyboard => {
                self.stroke_round(cx - 0.9 * u, cy - 0.52 * u, 1.8 * u, 1.04 * u, 0.2 * u, color, sw * 0.9);
                for xx in [-0.5f32, -0.17, 0.17, 0.5] {
                    self.fill_circle(cx + xx * u, cy - 0.17 * u, 0.085 * u, color);
                }
                self.fill_round(cx - 0.42 * u, cy + 0.14 * u, 0.84 * u, 0.13 * u, 0.06 * u, color);
            }
            Icon::Bell => {
                self.stroke_arc_butt(cx, cy + 0.08 * u, 0.62 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_poly(&[p(-0.62, 0.08), p(-0.82, 0.52), p(0.82, 0.52), p(0.62, 0.08)], color, sw);
                self.stroke_line(cx, cy - 0.8 * u, cx, cy - 0.54 * u, color, sw);
                self.fill_circle(cx, cy + 0.74 * u, 0.13 * u, color);
            }
            Icon::Apps => {
                let s = 0.32 * u;
                let gap = 0.18 * u;
                for row in 0..2 {
                    for col in 0..2 {
                        let px = cx - gap / 2.0 - s + col as f32 * (s + gap);
                        let py = cy - gap / 2.0 - s + row as f32 * (s + gap);
                        self.stroke_round(px, py, s, s, 0.08 * u, color, sw);
                    }
                }
            }
            Icon::WeatherSun => {
                self.stroke_circle(cx, cy, 0.34 * u, color, sw);
                for i in 0..8 {
                    let a = (i as f32) * std::f32::consts::TAU / 8.0;
                    let (sn, cs) = a.sin_cos();
                    self.stroke_line(cx + cs * 0.58 * u, cy + sn * 0.58 * u, cx + cs * 0.86 * u, cy + sn * 0.86 * u, color, sw);
                }
            }
            Icon::WeatherCloud => {
                self.stroke_arc_butt(cx - 0.18 * u, cy + 0.02 * u, 0.34 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_arc_butt(cx + 0.24 * u, cy + 0.12 * u, 0.24 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_line(cx - 0.52 * u, cy + 0.36 * u, cx + 0.48 * u, cy + 0.36 * u, color, sw);
            }
            Icon::WeatherRain => {
                self.stroke_arc_butt(cx - 0.18 * u, cy - 0.12 * u, 0.30 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_arc_butt(cx + 0.20 * u, cy - 0.04 * u, 0.20 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_line(cx - 0.48 * u, cy + 0.18 * u, cx + 0.40 * u, cy + 0.18 * u, color, sw);
                for dx in [-0.22_f32, 0.0, 0.22] {
                    self.stroke_line(cx + dx * u, cy + 0.34 * u, cx + (dx - 0.08) * u, cy + 0.72 * u, color, sw * 0.9);
                }
            }
            Icon::Gauge => {
                self.stroke_arc_butt(cx, cy + 0.1 * u, 0.72 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw);
                self.stroke_line(cx - 0.72 * u, cy + 0.1 * u, cx + 0.72 * u, cy + 0.1 * u, color, sw);
                self.stroke_line(cx, cy + 0.1 * u, cx + 0.38 * u, cy - 0.32 * u, color, sw);
                self.fill_circle(cx, cy + 0.1 * u, 0.08 * u, color);
            }
            Icon::Wifi => {
                for rr in [0.32f32, 0.62, 0.92] {
                    self.stroke_arc_butt(cx, cy + 0.45 * u, rr * u, 3.44, 2.54, color, sw * 0.9);
                }
                self.fill_circle(cx, cy + 0.48 * u, 0.1 * u, color);
            }
            Icon::Bluetooth => {
                self.stroke_line(cx, cy - 0.55 * u, cx, cy + 0.55 * u, color, sw * 0.9);
                self.stroke_line(cx, cy - 0.55 * u, cx + 0.34 * u, cy - 0.26 * u, color, sw * 0.9);
                self.stroke_line(cx + 0.34 * u, cy - 0.26 * u, cx - 0.32 * u, cy + 0.16 * u, color, sw * 0.9);
                self.stroke_line(cx - 0.32 * u, cy - 0.16 * u, cx + 0.34 * u, cy + 0.26 * u, color, sw * 0.9);
                self.stroke_line(cx + 0.34 * u, cy + 0.26 * u, cx, cy + 0.55 * u, color, sw * 0.9);
            }
            Icon::Airplane => {
                self.fill_poly(
                    &[
                        p(0.0, -0.9),
                        p(0.16, -0.35),
                        p(0.85, 0.05),
                        p(0.85, 0.25),
                        p(0.16, 0.12),
                        p(0.12, 0.55),
                        p(0.4, 0.78),
                        p(0.4, 0.92),
                        p(0.0, 0.82),
                        p(-0.4, 0.92),
                        p(-0.4, 0.78),
                        p(-0.12, 0.55),
                        p(-0.16, 0.12),
                        p(-0.85, 0.25),
                        p(-0.85, 0.05),
                        p(-0.16, -0.35),
                    ],
                    color,
                );
            }
            Icon::Projector => {
                self.stroke_round(cx - 0.9 * u, cy - 0.62 * u, 1.8 * u, 1.12 * u, 0.18 * u, color, sw * 0.9);
                self.stroke_line(cx - 0.3 * u, cy + 0.62 * u, cx + 0.3 * u, cy + 0.62 * u, color, sw * 0.9);
                self.stroke_line(cx, cy + 0.5 * u, cx, cy + 0.62 * u, color, sw * 0.9);
                self.fill_circle(cx + 0.44 * u, cy - 0.06 * u, 0.12 * u, color);
            }
            Icon::Lock => {
                self.stroke_round(cx - 0.55 * u, cy - 0.05 * u, 1.1 * u, 0.85 * u, 0.18 * u, color, sw * 0.9);
                self.stroke_arc_butt(cx, cy - 0.08 * u, 0.34 * u, std::f32::consts::PI, std::f32::consts::PI, color, sw * 0.9);
                self.fill_circle(cx, cy + 0.32 * u, 0.1 * u, color);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Piezas de dibujo reutilizables
// ---------------------------------------------------------------------------

fn draw_battery_glyph(
    p: &mut Painter,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pct: u8,
    color: Color,
    fill: Color,
) {
    p.stroke_round(x, y, w, h, h * 0.32, color, 1.25);
    p.fill_round(x + w + 1.4, y + h * 0.28, 2.2, h * 0.44, 1.0, color);
    let pad = 2.0;
    let fw = ((w - pad * 2.0) * pct.min(100) as f32 / 100.0).max(0.0);
    if fw > 0.5 {
        p.fill_round(x + pad, y + pad, fw, h - pad * 2.0, (h - pad * 2.0) * 0.3, fill);
    }
}

fn draw_panel_bg(
    p: &mut Painter,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radii: [f32; 4],
    theme: &Theme,
    floating: bool,
) {
    if floating {
        for i in 1..=4 {
            let g = i as f32 * 1.15;
            let r = [
                radii[0] + g,
                radii[1] + g,
                radii[2] + g,
                radii[3] + g,
            ];
            p.fill_rrect(x - g, y - g + 2.2, w + 2.0 * g, h + 2.0 * g, r, black(0.05));
        }
    }
    let glass = theme.panel_alpha < 0.999;
    let top = c(theme.bg_top, theme.panel_alpha);
    let bottom = c(theme.bg_bot, theme.panel_alpha);
    p.fill_rrect_grad(x, y, w, h, radii, top, bottom);

    if glass {
        // Liquid glass: brillo especular diagonal.
        if let Some(path) = p.rrect_path(x, y, w, h, radii) {
            let shader = LinearGradient::new(
                Point::from_xy(p.s(x), p.s(y)),
                Point::from_xy(p.s(x + w), p.s(y + h)),
                vec![
                    GradientStop::new(0.0, white(0.18)),
                    GradientStop::new(0.30, white(0.06)),
                    GradientStop::new(0.55, white(0.0)),
                    GradientStop::new(1.0, white(0.03)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            );
            let mut paint = Paint::default();
            paint.anti_alias = true;
            if let Some(sh) = shader {
                paint.shader = sh;
                p.pix
                    .fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // Borde interior
    if let Some(path) = p.rrect_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, radii) {
        let mut paint = Paint::default();
        paint.set_color(white(if glass { 0.22 } else { 0.09 }));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: p.s(1.0),
            ..Default::default()
        };
        p.pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        if !glass {
            // Quitar la línea superior del contorno (mantener laterales e inferior)
            let top_cover = c(theme.bg_top, theme.panel_alpha);
            p.fill_round(x + 1.5, y + 0.5, w - 3.0, 2.0, 0.0, top_cover);
        }
    }
    if glass {
        // Filo superior brillante (rim light).
        p.fill_round(x + 16.0, y + 1.0, w - 32.0, 1.2, 0.6, white(0.32));
    } else if floating {
        p.fill_round(x + 18.0, y + 1.0, w - 36.0, 1.0, 0.5, white(0.10));
    }
}

fn draw_card(p: &mut Painter, r: Rect, theme: &Theme) {
    let glass = theme.panel_alpha < 0.999;
    let a = if glass { 0.40 } else { 1.0 };
    p.fill_round(r.x, r.y, r.w, r.h, 18.0, c(theme.card, a));
    p.stroke_round(
        r.x,
        r.y,
        r.w,
        r.h,
        18.0,
        white(if glass { 0.12 } else { 0.045 }),
        1.0,
    );
}

fn draw_sparkline(
    p: &mut Painter,
    hist: &VecDeque<f32>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: Color,
) {
    p.fill_round(x, y + h - 0.75, w, 1.0, 0.5, white(0.07));
    if hist.len() < 2 {
        p.stroke_line(x, y + h - 1.0, x + w, y + h - 1.0, color, 1.5);
        return;
    }
    let n = hist.len();
    let mut pts = Vec::with_capacity(n);
    for (i, v) in hist.iter().enumerate() {
        let px = x + w * (i as f32 / (n - 1) as f32);
        let py = y + h - 1.0 - (h - 3.0) * v.clamp(0.0, 1.0);
        pts.push((px, py));
    }
    p.stroke_poly(&pts, color, 1.6);
}

fn draw_album_art(
    p: &mut Painter,
    art: Option<&(u64, Arc<Pixmap>)>,
    art_id: u64,
    has_session: bool,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    theme: &Theme,
) {
    // Fondo (placeholder o respaldo)
    let top = c(mix(theme.accent, [0, 0, 0], 0.45), 1.0);
    let bottom = c(theme.card_hi, 1.0);
    p.fill_rrect_grad(x, y, w, h, [radius; 4], top, bottom);

    let mut drew = false;
    if let Some((id, art_pix)) = art {
        if *id == art_id && has_session {
            drew = blit_art_rounded(p, art_pix.as_ref(), x, y, w, h, radius);
        }
    }
    if !drew {
        let size = w.min(h) * 0.42;
        p.icon(Icon::Music, x + w * 0.5, y + h * 0.5, size, white(0.82));
    }
}

/// Dibuja la portada (RGBA premultiplicado) escalada y recortada con esquinas
/// redondeadas directamente sobre el búfer de destino.
fn blit_art_rounded(
    p: &mut Painter,
    art: &Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
) -> bool {
    let dx0 = p.s(x).round() as i32;
    let dy0 = p.s(y).round() as i32;
    let dw = p.s(w).round() as i32;
    let dh = p.s(h).round() as i32;
    if dw <= 0 || dh <= 0 {
        return false;
    }
    let dst_w = p.pix.width() as i32;
    let dst_h = p.pix.height() as i32;
    let sw = art.width() as i32;
    let sh = art.height() as i32;
    if sw <= 0 || sh <= 0 {
        return false;
    }
    let r = p.s(radius).clamp(0.0, dw as f32 * 0.5).min(dh as f32 * 0.5);
    let src = art.data();
    let dst = p.pix.data_mut();
    let at = |xx: i32, yy: i32, c: usize| src[((yy * sw + xx) * 4) as usize + c] as f32;
    let sample = |u: f32, v: f32| -> [f32; 4] {
        let u = u.clamp(0.0, (sw - 1) as f32);
        let v = v.clamp(0.0, (sh - 1) as f32);
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let x1 = (x0 + 1).min(sw - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let fx = u - x0 as f32;
        let fy = v - y0 as f32;
        let mut out = [0.0f32; 4];
        for c in 0..4 {
            let p00 = at(x0, y0, c);
            let p10 = at(x1, y0, c);
            let p01 = at(x0, y1, c);
            let p11 = at(x1, y1, c);
            let top = p00 + (p10 - p00) * fx;
            let bot = p01 + (p11 - p01) * fx;
            out[c] = top + (bot - top) * fy;
        }
        out
    };
    for py in 0..dh {
        let gy = dy0 + py;
        if gy < 0 || gy >= dst_h {
            continue;
        }
        for px in 0..dw {
            let gx = dx0 + px;
            if gx < 0 || gx >= dst_w {
                continue;
            }
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let mut cov = 1.0f32;
            if r > 0.0 {
                let cx = if fx < r {
                    r - fx
                } else if fx > dw as f32 - r {
                    fx - (dw as f32 - r)
                } else {
                    0.0
                };
                let cy = if fy < r {
                    r - fy
                } else if fy > dh as f32 - r {
                    fy - (dh as f32 - r)
                } else {
                    0.0
                };
                if cx > 0.0 && cy > 0.0 {
                    let d = (cx * cx + cy * cy).sqrt();
                    cov = (r - d + 0.5).clamp(0.0, 1.0);
                }
            }
            if cov <= 0.0 {
                continue;
            }
            let u = ((px as f32 + 0.5) / dw as f32) * sw as f32 - 0.5;
            let v = ((py as f32 + 0.5) / dh as f32) * sh as f32 - 0.5;
            let s = sample(u, v);
            let inv = 1.0 - (s[3] / 255.0).clamp(0.0, 1.0) * cov;
            let idx = ((gy * dst_w + gx) * 4) as usize;
            dst[idx] = (s[0] * cov + dst[idx] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            dst[idx + 1] = (s[1] * cov + dst[idx + 1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            dst[idx + 2] = (s[2] * cov + dst[idx + 2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            dst[idx + 3] = (s[3] * cov + dst[idx + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        }
    }
    true
}

fn push_hot(hot: &mut Vec<Hot>, x: f32, y: f32, w: f32, h: f32, action: Action) {
    hot.push(Hot {
        rect: Rect { x, y, w, h },
        action,
    });
}

// ---------------------------------------------------------------------------
// Pill colapsada
// ---------------------------------------------------------------------------

/// Datos que necesita la pill colapsada (para no tomar prestado todo `App`
/// mientras el pintor usa `pix`).
struct CollapsedCtx<'a> {
    snap: &'a crate::worker::Snapshot,
    settings: &'a crate::model::Settings,
    data: &'a crate::model::AppData,
    now: crate::platform::LocalNow,
    focus_remaining: u64,
    art: Option<&'a (u64, Arc<Pixmap>)>,
}

fn draw_collapsed(
    p: &mut Painter,
    app: &CollapsedCtx,
    cw: f32,
    ch: f32,
    center_x: f32,
    top: f32,
    alpha: f32,
    theme: &Theme,
) {
    let x0 = center_x - cw * 0.5;
    let cy = top + ch * 0.5;
    let text_col = with_alpha(c(theme.text, 1.0), alpha);
    let muted = with_alpha(c(theme.muted, 1.0), alpha);
    let accent = with_alpha(c(theme.accent, 1.0), alpha);
    let right_edge = x0 + cw - 16.0;

    let media_playing = app.snap.media.has_session && app.snap.media.playing;
    let mut cursor = right_edge;

    if !media_playing {
        // --- Batería ---
        if let Some(pct) = app.snap.battery_percent {
            let pct_text = format!("{}%", pct);
            let tw = p.measure(&pct_text, 11.5, FontKind::Semibold);
            let col = if app.snap.battery_ac {
                with_alpha(c(theme.ok, 1.0), alpha)
            } else if pct <= 20 {
                with_alpha(c(theme.danger, 1.0), alpha)
            } else if pct <= 40 {
                with_alpha(c(theme.warn, 1.0), alpha)
            } else {
                muted
            };
            p.text_right(&pct_text, cursor, cy + 4.1, 11.5, col, FontKind::Semibold);
            cursor -= tw + 6.0;
            draw_battery_glyph(p, cursor - 22.0, cy - 5.5, 20.0, 11.0, pct, col, col);
            cursor -= 22.0 + 10.0;
        }

        // --- Clima ---
        if app.snap.weather.updated_at > 0 {
            let wtxt = format!("{}°", app.snap.weather.temp_c);
            let tw = p.measure(&wtxt, 10.5, FontKind::Semibold);
            p.text_right(&wtxt, cursor, cy + 4.1, 10.5, text_col, FontKind::Semibold);
            cursor -= tw + 4.0;
            let (icon, icol) = weather_icon(&app.snap.weather.condition, theme);
            p.icon(icon, cursor - 6.0, cy, 12.0, with_alpha(icol, alpha));
            cursor -= 16.0;
        }

        // --- Focus en curso ---
        if app.data.focus.running {
            let txt = format_mmss(app.focus_remaining);
            let tw = p.measure(&txt, 11.5, FontKind::Semibold);
            p.text_right(&txt, cursor, cy + 4.1, 11.5, accent, FontKind::Semibold);
            cursor -= tw + 6.0;
            p.fill_circle(cursor - 3.0, cy, 3.0, accent);
            cursor -= 6.0 + 12.0;
        }
    }

    // --- Izquierda: música o reloj ---
    let left = x0 + 14.0;
    let media = &app.snap.media;
    if media_playing {
        // Centrar contenido: portada + ecualizador + título
        let art_size = 22.0;
        let bars_w = 2.6 * 3.0 + 1.4 * 2.0; // 10.6
        let gap1 = 7.0;
        let gap2 = 8.0;
        let max_title_w = (cw - 28.0 - art_size - gap1 - bars_w - gap2).max(40.0);
        let title = p.fit(&media.title, max_title_w, 12.0, FontKind::Semibold);
        let title_w = p.measure(&title, 12.0, FontKind::Semibold);
        let total_w = art_size + gap1 + bars_w + gap2 + title_w;
        let start_x = center_x - total_w * 0.5;

        // Portada
        let art_y = cy - art_size * 0.5;
        draw_album_art(p, app.art, app.snap.media.art_id, app.snap.media.has_session, start_x, art_y, art_size, art_size, 6.0, theme);

        // Ecualizador animado (reacciona al audio)
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f32)
            .unwrap_or(0.0);
        let level = app.snap.audio_peak.clamp(0.0, 1.0);
        let p1 = (level * 0.85 + 0.15 * ((t / 140.0) * 1.4).sin().abs()).clamp(0.05, 1.0);
        let p2 = (level * 1.00 + 0.10 * ((t / 140.0) * 2.1 + 0.7).sin().abs()).clamp(0.05, 1.0);
        let p3 = (level * 0.75 + 0.20 * ((t / 140.0) * 1.1 + 1.5).sin().abs()).clamp(0.05, 1.0);
        let bars = [4.0 + 10.0 * p1, 4.0 + 12.0 * p2, 4.0 + 10.0 * p3];
        let bx = start_x + art_size + gap1;
        for (i, bh) in bars.iter().enumerate() {
            p.fill_round(bx + i as f32 * 4.0, cy - bh * 0.5, 2.6, *bh, 1.3, accent);
        }

        let tx = bx + bars_w + gap2;
        p.text(&title, tx, cy + 4.2, 12.0, text_col, FontKind::Semibold);
    } else {
        let (main, suffix) = app.now.clock(app.settings.clock_24h, app.settings.clock_seconds);
        let size = if app.settings.clock_seconds { 12.5 } else { 13.0 };
        let w = p.text(&main, left + 2.0, cy + 4.5, size, text_col, FontKind::Semibold);
        if !suffix.is_empty() {
            p.text(&suffix, left + 2.0 + w + 3.0, cy + 4.5, 9.5, muted, FontKind::Semibold);
        }
    }
}

// ---------------------------------------------------------------------------
// Isla (notificación / HUD)
// ---------------------------------------------------------------------------

fn draw_island(p: &mut Painter, isl: &Island, center_x: f32, top: f32, theme: &Theme, alpha: f32) {
    let w = isl.width;
    let x = center_x - w * 0.5;
    let h = ISLAND_H;
    let accent = with_alpha(c(theme.accent, 1.0), alpha);
    let text_col = with_alpha(c(theme.text, 1.0), alpha);
    let muted = with_alpha(c(theme.muted, 1.0), alpha);

    // Círculo del icono
    let icx = x + 34.0;
    let icy = top + h * 0.5;
    let icon_rgb = match isl.kind {
        IslandKind::BatteryLow => theme.danger,
        IslandKind::Battery => theme.accent,
        _ => theme.accent,
    };
    let ic_col = with_alpha(c(icon_rgb, 1.0), alpha);
    // Pequeña animación de entrada: el icono crece y un anillo se expande.
    let pop = 0.82 + 0.18 * alpha;
    p.fill_circle(icx, icy, 18.0 * pop, with_alpha(c(icon_rgb, 1.0), 0.17 * alpha));
    p.icon(isl.icon, icx, icy, 19.0 * pop, ic_col);
    if alpha < 0.99 {
        p.stroke_circle(
            icx,
            icy,
            18.0 + (1.0 - alpha) * 12.0,
            with_alpha(c(icon_rgb, 1.0), 0.30 * (1.0 - alpha)),
            1.4,
        );
    }

    let tx = x + 64.0;
    let maxw = w - 64.0 - 18.0;
    if let Some(prog) = isl.progress {
        p.text(&p.fit(&isl.title, maxw - 50.0, 12.5, FontKind::Semibold), tx, top + 27.0, 12.5, text_col, FontKind::Semibold);
        p.text_right(&isl.body, x + w - 18.0, top + 27.0, 11.5, ic_col, FontKind::Semibold);
        let bar_x = tx;
        let bar_y = top + 37.0;
        let bar_w = x + w - 18.0 - tx;
        p.fill_round(bar_x, bar_y, bar_w, 6.0, 3.0, with_alpha(white(1.0), 0.12 * alpha));
        let fw = (bar_w * prog.clamp(0.0, 1.0)).max(0.0);
        if fw > 1.0 {
            p.fill_round(bar_x, bar_y, fw, 6.0, 3.0, accent);
        }
    } else {
        let title = p.fit(&isl.title, maxw, 13.0, FontKind::Semibold);
        p.text(&title, tx, top + 28.0, 13.0, text_col, FontKind::Semibold);
        let body = p.fit(&isl.body, maxw, 11.5, FontKind::Regular);
        p.text(&body, tx, top + 46.0, 11.5, muted, FontKind::Regular);
    }
}

fn draw_hairline(p: &mut Painter, center_x: f32, theme: &Theme) {
    p.fill_rrect(
        center_x - 70.0,
        0.0,
        140.0,
        5.0,
        [0.0, 0.0, 2.5, 2.5],
        c(mix(theme.muted, theme.bg_top, 0.25), 0.8),
    );
}

// ---------------------------------------------------------------------------
// Panel expandido: cabecera + pestañas
// ---------------------------------------------------------------------------

fn draw_expanded(p: &mut Painter, app: &App, x0: f32, y0: f32, panel_w: f32, theme: &Theme, hot: &mut Vec<Hot>, out: &mut RenderOut) {
    draw_header(p, app, x0, y0, panel_w, theme, hot);
    let cx0 = x0 + 16.0;
    let cy0 = y0 + 62.0;
    match app.tab {
        0 => draw_tab_home(p, app, cx0, cy0, theme, hot, out),
        1 => draw_tab_music(p, app, cx0, cy0, theme, hot, out),
        2 => draw_tab_clipboard(p, app, cx0, cy0, theme, hot, out),
        3 => draw_tab_quick_actions(p, app, cx0, cy0, theme, hot, out),
        4 => draw_tab_launcher(p, app, cx0, cy0, theme, hot),
        5 => draw_tab_perf(p, app, cx0, cy0, theme, hot),
        6 => draw_tab_focus(p, app, cx0, cy0, theme, hot),
        7 => draw_tab_notifications(p, app, cx0, cy0, theme, hot),
        8 => draw_tab_settings(p, app, cx0, cy0, theme, hot),
        _ => {}
    }
}

fn draw_header(p: &mut Painter, app: &App, x0: f32, y0: f32, panel_w: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    // Mini logo: una pequeña notch
    p.fill_round(x0 + 20.0, y0 + 25.0, 18.0, 8.0, 4.0, accent);
    p.fill_circle(x0 + 42.0, y0 + 29.0, 2.2, c(theme.accent, 0.45));

    let icons = [
        Icon::Home,
        Icon::Music,
        Icon::Clipboard,
        Icon::Bolt,
        Icon::Apps,
        Icon::Gauge,
        Icon::Timer,
        Icon::Bell,
        Icon::Sliders,
    ];
    let center_x = x0 + panel_w * 0.5;
    for (i, icon) in icons.iter().enumerate() {
        let cx = center_x - 176.0 + i as f32 * 44.0;
        let cy = y0 + 30.0;
        let active = app.tab == i;
        if active {
            p.fill_round(cx - 19.0, y0 + 12.0, 38.0, 36.0, 12.0, c(theme.accent, 0.17));
            p.icon(*icon, cx, cy, 18.0, accent);
        } else {
            p.icon(*icon, cx, cy, 18.0, with_alpha(muted, 0.9));
        }
        push_hot(hot, cx - 20.0, y0 + 10.0, 40.0, 40.0, Action::Tab(i));
    }

    // Botón cerrar/colapsar
    let bx = x0 + PANEL_W - 28.0;
    let by = y0 + 30.0;
    p.fill_circle(bx, by, 15.0, white(0.055));
    p.icon(Icon::ChevronUp, bx, by, 13.0, muted);
    push_hot(hot, bx - 17.0, by - 17.0, 34.0, 34.0, Action::Collapse);

    // Divisor
    p.fill_round(x0 + 18.0, y0 + 53.0, PANEL_W - 36.0, 1.0, 0.5, white(0.06));
}

// ---------------------------------------------------------------------------
// Pestaña: Inicio
// ---------------------------------------------------------------------------

fn weather_icon(condition: &str, theme: &Theme) -> (Icon, Color) {
    let cnd = condition.to_lowercase();
    if cnd.contains("lluv")
        || cnd.contains("rain")
        || cnd.contains("chubasc")
        || cnd.contains("drizzle")
        || cnd.contains("torment")
        || cnd.contains("thunder")
    {
        (Icon::WeatherRain, c(theme.accent, 1.0))
    } else if cnd.contains("nubl")
        || cnd.contains("cloud")
        || cnd.contains("cubierto")
        || cnd.contains("overcast")
        || cnd.contains("niebla")
        || cnd.contains("fog")
        || cnd.contains("mist")
    {
        (Icon::WeatherCloud, c(theme.muted, 1.0))
    } else {
        (Icon::WeatherSun, c(theme.warn, 1.0))
    }
}
fn draw_tab_home(
    p: &mut Painter,
    app: &App,
    x: f32,
    y: f32,
    theme: &Theme,
    hot: &mut Vec<Hot>,
    _out: &mut RenderOut,
) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    let media = &app.snap.media;

    // ---------------- Card A: Reloj + clima ----------------
    let a = Rect { x, y, w: 228.0, h: 118.0 };
    draw_card(p, a, theme);
    p.text("HORA LOCAL", a.x + 16.0, a.y + 23.0, 9.5, muted, FontKind::Semibold);
    let (main, suffix) = app.now.clock(app.settings.clock_24h, app.settings.clock_seconds);
    let big_size = if main.len() > 5 { 32.0 } else { 36.0 };
    let mw = p.text(&main, a.x + 14.0, a.y + 62.0, big_size, text, FontKind::Bold);
    if !suffix.is_empty() {
        p.text(&suffix, a.x + 14.0 + mw + 5.0, a.y + 62.0, 12.5, muted, FontKind::Semibold);
    }
    p.text(&app.now.date_long(), a.x + 16.0, a.y + 84.0, 12.0, muted, FontKind::Regular);
    if let Some(pct) = app.snap.battery_percent {
        let col = if app.snap.battery_ac {
            c(theme.ok, 1.0)
        } else if pct <= 20 {
            c(theme.danger, 1.0)
        } else if pct <= 40 {
            c(theme.warn, 1.0)
        } else {
            muted
        };
        let label = format!("{}%", pct);
        let tw = p.measure(&label, 11.5, FontKind::Semibold);
        let rx = a.x + a.w - 16.0;
        p.text_right(&label, rx, a.y + 84.0, 11.5, col, FontKind::Semibold);
        draw_battery_glyph(p, rx - tw - 6.0 - 22.0, a.y + 74.5, 20.0, 11.0, pct, col, col);
    }
    // Clima
    let w = &app.snap.weather;
    if w.updated_at > 0 {
        let (icon, icol) = weather_icon(&w.condition, theme);
        p.icon(icon, a.x + 24.0, a.y + 103.0, 13.0, icol);
        let temp = format!("{}°C", w.temp_c);
        p.text(&temp, a.x + 36.0, a.y + 107.0, 12.0, text, FontKind::Semibold);
        let twt = p.measure(&temp, 12.0, FontKind::Semibold);
        let desc = if w.location.is_empty() { w.condition.clone() } else { format!("{} · {}", w.condition, w.location) };
        let desc = p.fit(&desc, a.w - 40.0 - twt - 8.0, 10.5, FontKind::Regular);
        p.text(&desc, a.x + 36.0 + twt + 6.0, a.y + 107.0, 10.5, muted, FontKind::Regular);
        push_hot(hot, a.x, a.y + 92.0, a.w, 24.0, Action::RefreshWeather);
    } else {
        p.icon(Icon::WeatherCloud, a.x + 24.0, a.y + 103.0, 13.0, muted);
        p.text("Clima: tocá para cargar", a.x + 36.0, a.y + 107.0, 10.5, muted, FontKind::Regular);
        push_hot(hot, a.x, a.y + 92.0, a.w, 24.0, Action::RefreshWeather);
    }

    // ---------------- Card B: Ahora suena ----------------
    let b = Rect { x: x + 238.0, y, w: 230.0, h: 118.0 };
    push_hot(hot, b.x, b.y, b.w, b.h, Action::Tab(1));
    draw_card(p, b, theme);
    if media.has_session {
        draw_album_art(p, app.art.as_ref(), app.snap.media.art_id, app.snap.media.has_session, b.x + 14.0, b.y + 18.0, 68.0, 68.0, 14.0, theme);
        let tx = b.x + 92.0;
        let maxw = b.w - 92.0 - 12.0 - if media.playing { 16.0 } else { 0.0 };
        let title = p.fit(&media.title, maxw, 13.0, FontKind::Semibold);
        p.text(&title, tx, b.y + 37.0, 13.0, text, FontKind::Semibold);
        let artist_raw = if media.artist.trim().is_empty() { "Artista desconocido" } else { media.artist.as_str() };
        let artist = p.fit(artist_raw, maxw, 11.5, FontKind::Regular);
        p.text(&artist, tx, b.y + 55.0, 11.5, muted, FontKind::Regular);

        // Ecualizador si está sonando
        if media.playing {
            let bars = [6.0f32, 10.0, 7.0];
            for (i, bh) in bars.iter().enumerate() {
                p.fill_round(b.x + b.w - 26.0 + i as f32 * 4.2, b.y + 26.0 - bh * 0.5, 2.8, *bh, 1.4, accent);
            }
        }

        // Controles
        let cy = b.y + 81.0;
        let prev_x = tx + 9.0;
        let play_x = tx + 38.0;
        let next_x = tx + 67.0;
        p.icon(Icon::Prev, prev_x, cy, 13.0, if media.can_prev { text } else { with_alpha(muted, 0.4) });
        p.fill_circle(play_x, cy, 15.0, accent);
        p.icon(if media.playing { Icon::Pause } else { Icon::Play }, play_x + if media.playing { 0.0 } else { 1.0 }, cy, 12.0, on_accent);
        p.icon(Icon::Next, next_x, cy, 13.0, if media.can_next { text } else { with_alpha(muted, 0.4) });
        push_hot(hot, prev_x - 13.0, cy - 13.0, 26.0, 26.0, Action::MediaPrev);
        push_hot(hot, play_x - 15.0, cy - 15.0, 30.0, 30.0, Action::MediaPlayPause);
        push_hot(hot, next_x - 13.0, cy - 13.0, 26.0, 26.0, Action::MediaNext);
    } else {
        p.fill_circle(b.x + 44.0, b.y + 52.0, 22.0, white(0.055));
        p.icon(Icon::Music, b.x + 44.0, b.y + 52.0, 22.0, muted);
        p.text("Sin reproducción", b.x + 78.0, b.y + 49.0, 13.0, text, FontKind::Semibold);
        p.text("Abre Spotify, YouTube…", b.x + 78.0, b.y + 67.0, 11.0, muted, FontKind::Regular);
    }

    // ---------------- Card C: Rendimiento (CPU / RAM) ----------------
    let cc = Rect { x, y: y + 126.0, w: 228.0, h: 124.0 };
    draw_card(p, cc, theme);
    p.text("RENDIMIENTO", cc.x + 16.0, cc.y + 21.0, 9.5, muted, FontKind::Semibold);

    let cpu_pct = (app.snap.cpu.clamp(0.0, 1.0) * 100.0).round() as i32;
    let ram_ratio = if app.snap.mem_total_gb > 0.0 { (app.snap.mem_used_gb / app.snap.mem_total_gb).clamp(0.0, 1.0) } else { 0.0 };
    let ram_pct = (ram_ratio * 100.0).round() as i32;

    // CPU
    p.text("CPU", cc.x + 16.0, cc.y + 44.0, 10.0, muted, FontKind::Semibold);
    p.text(&format!("{}%", cpu_pct), cc.x + 16.0, cc.y + 62.0, 18.0, text, FontKind::Bold);
    draw_sparkline(p, &app.cpu_hist, cc.x + 78.0, cc.y + 40.0, 134.0, 28.0, c(theme.accent, 0.85));

    // RAM
    p.text("RAM", cc.x + 16.0, cc.y + 86.0, 10.0, muted, FontKind::Semibold);
    p.text(&format!("{}%", ram_pct), cc.x + 16.0, cc.y + 104.0, 18.0, text, FontKind::Bold);
    let ram_text = format!("{:.1}/{:.0} GB", app.snap.mem_used_gb, app.snap.mem_total_gb);
    let rtw = p.measure(&ram_text, 9.5, FontKind::Regular);
    p.text(&ram_text, cc.x + cc.w - 16.0 - rtw, cc.y + 86.0, 9.5, muted, FontKind::Regular);
    draw_sparkline(p, &app.ram_hist, cc.x + 78.0, cc.y + 82.0, 134.0, 28.0, c(theme.ok, 0.85));

    // ---------------- Card D: Enfoque ----------------
    let d = Rect { x: x + 238.0, y: y + 126.0, w: 230.0, h: 124.0 };
    push_hot(hot, d.x, d.y, d.w, d.h, Action::Tab(6));
    draw_card(p, d, theme);
    p.text("ENFOQUE", d.x + 16.0, d.y + 21.0, 9.5, muted, FontKind::Semibold);
    let sessions = format!("Sesiones hoy: {}", app.data.focus.completed_today);
    p.text_right(&sessions, d.x + d.w - 16.0, d.y + 21.0, 9.5, muted, FontKind::Semibold);

    let fs = &app.data.focus;
    let remaining = app.focus_remaining_ms();
    let frac = if fs.total_ms > 0 { (remaining as f32 / fs.total_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    let rcx = d.x + 48.0;
    let rcy = d.y + 74.0;
    let rr = 26.0;
    p.stroke_circle(rcx, rcy, rr, white(0.08), 6.0);
    if frac > 0.001 {
        let start = -std::f32::consts::FRAC_PI_2;
        p.stroke_arc(rcx, rcy, rr, start, std::f32::consts::TAU * frac, accent, 6.0);
    }
    p.text_center(&format_mmss(remaining), rcx, rcy, 12.0, text, FontKind::Semibold);

    let phase_label = match fs.phase {
        Phase::Focus => "Enfoque",
        Phase::Break => "Descanso",
    };
    p.text(phase_label, d.x + 88.0, d.y + 57.0, 13.5, text, FontKind::Semibold);
    let status = if fs.running { "En curso" } else if remaining >= fs.total_ms { "Listo" } else { "En pausa" };
    p.text(status, d.x + 88.0, d.y + 74.0, 11.0, muted, FontKind::Regular);

    let primary = Rect { x: d.x + 88.0, y: d.y + 85.0, w: 84.0, h: 27.0 };
    p.fill_round(primary.x, primary.y, primary.w, primary.h, 13.5, accent);
    p.text_center(if fs.running { "Pausar" } else { "Iniciar" }, primary.x + primary.w * 0.5, primary.y + primary.h * 0.5, 11.5, on_accent, FontKind::Semibold);
    push_hot(hot, primary.x, primary.y, primary.w, primary.h, Action::FocusStartPause);

    let reset = Rect { x: d.x + 178.0, y: d.y + 85.0, w: 27.0, h: 27.0 };
    p.fill_circle(reset.x + 13.5, reset.y + 13.5, 13.5, white(0.07));
    p.icon(Icon::Refresh, reset.x + 13.5, reset.y + 13.5, 13.0, text);
    push_hot(hot, reset.x, reset.y, reset.w, reset.h, Action::FocusReset);

}

// ---------------------------------------------------------------------------
// Pestaña: Música
// ---------------------------------------------------------------------------

fn draw_tab_music(
    p: &mut Painter,
    app: &App,
    x: f32,
    y: f32,
    theme: &Theme,
    hot: &mut Vec<Hot>,
    out: &mut RenderOut,
) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    let media = &app.snap.media;

    if !media.has_session {
        let cx = x + 234.0;
        p.fill_circle(cx, y + 98.0, 40.0, white(0.055));
        p.icon(Icon::Music, cx, y + 98.0, 38.0, muted);
        p.text_center("Nada reproduciendo", cx, y + 166.0, 17.0, text, FontKind::Semibold);
        p.text_center("Reproduce algo en Spotify, YouTube o Edge…", cx, y + 192.0, 12.0, muted, FontKind::Regular);
        p.text_center("y aparecerá aquí con controles.", cx, y + 210.0, 12.0, muted, FontKind::Regular);
        return;
    }

    // Portada
    let art = Rect { x: x + 6.0, y: y + 8.0, w: 164.0, h: 164.0 };
    draw_album_art(p, app.art.as_ref(), app.snap.media.art_id, app.snap.media.has_session, art.x, art.y, art.w, art.h, 24.0, theme);
    p.stroke_round(art.x, art.y, art.w, art.h, 24.0, white(0.08), 1.0);

    let rx = x + 190.0;
    let rw = 276.0;

    // Chip de app
    let app_label = media.app.to_uppercase();
    let chip_text = p.fit(&app_label, 180.0, 9.5, FontKind::Semibold);
    let chip_w = p.measure(&chip_text, 9.5, FontKind::Semibold) + 18.0;
    p.fill_round(rx, y + 10.0, chip_w, 20.0, 10.0, c(theme.accent, 0.15));
    p.text(&chip_text, rx + 9.0, y + 23.5, 9.5, accent, FontKind::Semibold);

    // Títulos
    let title = p.fit(&media.title, rw, 18.0, FontKind::Bold);
    p.text(&title, rx, y + 58.0, 18.0, text, FontKind::Bold);
    let artist_raw = if media.artist.trim().is_empty() { "Artista desconocido" } else { media.artist.as_str() };
    let artist = p.fit(artist_raw, rw, 13.5, FontKind::Regular);
    p.text(&artist, rx, y + 82.0, 13.5, with_alpha(text, 0.86), FontKind::Regular);
    if !media.album.trim().is_empty() {
        let album = p.fit(&media.album, rw, 11.5, FontKind::Regular);
        p.text(&album, rx, y + 101.0, 11.5, muted, FontKind::Regular);
    }

    // Progreso
    let frac = if media.duration_ms > 0 {
        (media.position_ms as f32 / media.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bar = Rect { x: rx, y: y + 132.0, w: rw, h: 6.0 };
    p.fill_round(bar.x, bar.y, bar.w, bar.h, 3.0, white(0.10));
    let fw = bar.w * frac;
    if fw > 1.0 {
        p.fill_round(bar.x, bar.y, fw, bar.h, 3.0, accent);
    }
    p.fill_circle(bar.x + fw, bar.y + 3.0, 5.0, accent);
    let seek_hit = Rect { x: rx - 6.0, y: bar.y - 12.0, w: rw + 12.0, h: 30.0 };
    push_hot(hot, seek_hit.x, seek_hit.y, seek_hit.w, seek_hit.h, Action::MediaSeekBar);
    out.seek_bar = Some(bar);

    p.text(&format_media_time(media.position_ms), rx, y + 158.0, 10.5, muted, FontKind::Regular);
    p.text_right(&format_media_time(media.duration_ms), rx + rw, y + 158.0, 10.5, muted, FontKind::Regular);

    // Controles
    let cy = y + 204.0;
    let pcx = rx + rw * 0.5;
    let prev_x = pcx - 62.0;
    let next_x = pcx + 62.0;
    p.icon(Icon::Prev, prev_x, cy, 22.0, if media.can_prev { text } else { with_alpha(muted, 0.4) });
    p.fill_circle(pcx, cy, 25.0, accent);
    p.icon(if media.playing { Icon::Pause } else { Icon::Play }, pcx + if media.playing { 0.0 } else { 1.5 }, cy, 19.0, on_accent);
    p.icon(Icon::Next, next_x, cy, 22.0, if media.can_next { text } else { with_alpha(muted, 0.4) });
    push_hot(hot, prev_x - 21.0, cy - 21.0, 42.0, 42.0, Action::MediaPrev);
    push_hot(hot, pcx - 27.0, cy - 27.0, 54.0, 54.0, Action::MediaPlayPause);
    push_hot(hot, next_x - 21.0, cy - 21.0, 42.0, 42.0, Action::MediaNext);

    // Volumen
    let vy = y + 262.0;
    p.text("Volumen", rx, vy + 4.0, 10.5, muted, FontKind::Regular);
    p.icon(if app.snap.muted { Icon::VolumeMute } else { Icon::Volume }, rx + 68.0, vy, 15.0, muted);
    let vbar = Rect { x: rx + 84.0, y: vy - 3.0, w: rw - 84.0 - 40.0, h: 6.0 };
    p.fill_round(vbar.x, vbar.y, vbar.w, vbar.h, 3.0, white(0.10));
    let vw = if app.snap.muted { 0.0 } else { vbar.w * app.snap.volume.clamp(0.0, 1.0) };
    if vw > 1.0 {
        p.fill_round(vbar.x, vbar.y, vw, vbar.h, 3.0, accent);
    }
    p.fill_circle(vbar.x + vw, vbar.y + 3.0, 5.0, accent);
    let vlabel = if app.snap.muted { "Silenciado".to_string() } else { format!("{:.0}%", app.snap.volume * 100.0) };
    p.text_right(&vlabel, rx + rw, vy + 4.0, 10.5, text, FontKind::Semibold);
    let vhit = Rect { x: vbar.x - 8.0, y: vbar.y - 11.0, w: vbar.w + 16.0, h: 28.0 };
    push_hot(hot, vhit.x, vhit.y, vhit.w, vhit.h, Action::VolumeBar);
    push_hot(hot, rx + 58.0, vy - 12.0, 22.0, 28.0, Action::ToggleMute);
    out.volume_bar = Some(vbar);
}

// ---------------------------------------------------------------------------
// Pestaña: Portapapeles
// ---------------------------------------------------------------------------

fn draw_tab_clipboard(
    p: &mut Painter,
    app: &App,
    x: f32,
    y: f32,
    theme: &Theme,
    hot: &mut Vec<Hot>,
    out: &mut RenderOut,
) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let sorted = app.data.sorted_clips();
    let total = sorted.len();

    let tw = p.text("Portapapeles", x + 2.0, y + 18.0, 14.0, text, FontKind::Semibold);
    p.text(&format!("{} {}", total, if total == 1 { "elemento" } else { "elementos" }), x + 2.0 + tw + 10.0, y + 18.0, 10.5, muted, FontKind::Regular);

    let clear = Rect { x: x + 468.0 - 72.0, y: y + 2.0, w: 72.0, h: 26.0 };
    p.fill_round(clear.x, clear.y, clear.w, clear.h, 13.0, white(if total > 0 { 0.07 } else { 0.035 }));
    p.text_center("Limpiar", clear.x + clear.w * 0.5, clear.y + clear.h * 0.5, 11.0, if total > 0 { text } else { with_alpha(muted, 0.5) }, FontKind::Semibold);
    if total > 0 {
        push_hot(hot, clear.x, clear.y, clear.w, clear.h, Action::ClipClear);
    }

    let list_y = y + 38.0;
    let list = Rect { x, y: list_y, w: 468.0, h: 264.0 };
    out.clip_list_rect = Some(list);
    let visible = 5usize;
    let max_scroll = total.saturating_sub(visible);
    let scroll = app.clip_scroll.min(max_scroll);

    if total == 0 {
        p.fill_circle(x + 234.0, y + 122.0, 30.0, white(0.055));
        p.icon(Icon::Clipboard, x + 234.0, y + 122.0, 28.0, muted);
        p.text_center("Aún no hay nada copiado", x + 234.0, y + 172.0, 14.0, text, FontKind::Semibold);
        p.text_center("Copia texto y aparecerá aquí.", x + 234.0, y + 194.0, 11.5, muted, FontKind::Regular);
        return;
    }

    let now = now_unix();
    for i in 0..visible {
        let Some(item) = sorted.get(scroll + i) else { break };
        let row = Rect { x, y: list_y + i as f32 * 50.0, w: 468.0, h: 44.0 };
        p.fill_round(row.x, row.y, row.w, row.h, 14.0, if item.pinned { c(mix(theme.card, theme.accent, 0.10), 1.0) } else { c(theme.card, 1.0) });
        p.stroke_round(row.x, row.y, row.w, row.h, 14.0, if item.pinned { c(theme.accent, 0.25) } else { white(0.04) }, 1.0);
        if item.pinned {
            p.fill_round(row.x + 6.0, row.y + 12.0, 3.0, 20.0, 1.5, accent);
        }
        push_hot(hot, row.x, row.y, row.w - 72.0, row.h, Action::ClipCopy(item.id));

        let preview = one_line(&item.text);
        let txt = p.fit(&preview, row.w - 16.0 - 78.0, 12.5, FontKind::Regular);
        p.text(&txt, row.x + 16.0, row.y + 19.0, 12.5, text, FontKind::Regular);
        p.text(&format_ago(item.created, now), row.x + 16.0, row.y + 35.0, 10.0, muted, FontKind::Regular);

        let pin_cx = row.x + row.w - 50.0;
        let del_cx = row.x + row.w - 20.0;
        p.icon(if item.pinned { Icon::StarFilled } else { Icon::Star }, pin_cx, row.y + 22.0, 15.0, if item.pinned { accent } else { muted });
        p.icon(Icon::Trash, del_cx, row.y + 22.0, 14.0, muted);
        push_hot(hot, pin_cx - 15.0, row.y + 6.0, 30.0, 32.0, Action::ClipPin(item.id));
        push_hot(hot, del_cx - 14.0, row.y + 6.0, 28.0, 32.0, Action::ClipDelete(item.id));
    }

    if max_scroll > 0 {
        let note = format!("{}-{} de {}", scroll + 1, (scroll + visible).min(total), total);
        p.text_right(&note, x + 468.0, y + 306.0, 9.5, muted, FontKind::Regular);
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------
// Pestaña: Bandeja de archivos
// ---------------------------------------------------------------------------

fn quick_panel_for(item: &crate::model::QuickAction) -> Option<QuickPanel> {
    let s = item.command.to_lowercase();
    if s.contains("network-wifi") {
        Some(QuickPanel::Wifi)
    } else if s.contains("bluetooth") {
        Some(QuickPanel::Bluetooth)
    } else if s.contains("project") || s.contains("proyect") {
        Some(QuickPanel::Project)
    } else if s.contains("display") || s.contains("pantalla") {
        Some(QuickPanel::Display)
    } else if s.contains("sound") || s.contains("sonido") {
        Some(QuickPanel::Sound)
    } else {
        None
    }
}

fn quick_toggle_kind(item: &crate::model::QuickAction) -> Option<QuickKind> {
    let s = item.command.to_lowercase();
    if s.contains("network-wifi") {
        Some(QuickKind::Wifi)
    } else if s.contains("airplanemode") {
        Some(QuickKind::Airplane)
    } else if s.contains("bluetooth") {
        Some(QuickKind::Bluetooth)
    } else if s.contains("batterysaver") {
        Some(QuickKind::BatterySaver)
    } else if s.contains("notification") {
        Some(QuickKind::Notifications)
    } else if s.contains("hotspot") || s.contains("punto de acceso") {
        Some(QuickKind::Hotspot)
    } else {
        None
    }
}

fn quick_active(item: &crate::model::QuickAction, q: &crate::worker::QuickSnapshot) -> bool {
    match quick_toggle_kind(item) {
        Some(QuickKind::Wifi) => q.wifi_on,
        Some(QuickKind::Bluetooth) => q.bt_on,
        Some(QuickKind::Airplane) => q.airplane_on,
        Some(QuickKind::BatterySaver) => q.battery_saver,
        Some(QuickKind::Notifications) => q.notifications_on,
        Some(QuickKind::Hotspot) => q.hotspot_on,
        None => false,
    }
}

fn quick_icon(item: &crate::model::QuickAction) -> Icon {
    let s = format!("{} {}", item.name, item.command).to_lowercase();
    if s.contains("wifi") || s.contains("wi-fi") || s.contains("hotspot") {
        Icon::Wifi
    } else if s.contains("bluetooth") {
        Icon::Bluetooth
    } else if s.contains("avión") || s.contains("avion") || s.contains("airplane") {
        Icon::Airplane
    } else if s.contains("proyect") || s.contains("project") || s.contains("pantalla") || s.contains("display") {
        Icon::Projector
    } else if s.contains("bater") || s.contains("energ") || s.contains("battery") {
        Icon::Battery
    } else if s.contains("sonido") || s.contains("sound") || s.contains("volumen") {
        Icon::Volume
    } else if s.contains("notific") {
        Icon::Bell
    } else if s.contains("acces") {
        Icon::Apps
    } else {
        Icon::Bolt
    }
}

fn draw_chevron(p: &mut Painter, cx: f32, cy: f32, color: Color) {
    p.stroke_poly(&[(cx - 2.5, cy - 5.0), (cx + 2.5, cy), (cx - 2.5, cy + 5.0)], color, 1.6);
}

fn panel_header(
    p: &mut Painter,
    x: f32,
    y: f32,
    title: &str,
    theme: &Theme,
    hot: &mut Vec<Hot>,
    toggle: Option<(bool, Action)>,
) {
    let text = c(theme.text, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    p.stroke_poly(&[(x + 14.0, y + 9.0), (x + 8.0, y + 15.0), (x + 14.0, y + 21.0)], text, 1.6);
    push_hot(hot, x, y, 26.0, 26.0, Action::PanelClose);
    p.text(title, x + 30.0, y + 19.0, 14.0, text, FontKind::Semibold);
    if let Some((on, action)) = toggle {
        let sw = Rect { x: x + 468.0 - 44.0, y: y + 6.0, w: 44.0, h: 22.0 };
        p.fill_round(sw.x, sw.y, sw.w, sw.h, 11.0, if on { accent } else { white(0.14) });
        let kx = if on { sw.x + sw.w - 11.0 } else { sw.x + 11.0 };
        p.fill_circle(kx, sw.y + 11.0, 8.0, if on { on_accent } else { white(0.85) });
        push_hot(hot, sw.x, sw.y, sw.w, sw.h, action);
    }
    p.fill_round(x + 8.0, y + 32.0, 452.0, 1.0, 0.5, white(0.06));
}

fn draw_wifi_panel(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let wifi = &app.snap.wifi;
    let on = app.snap.quick.wifi_on;

    panel_header(p, x, y, "Wi-Fi", theme, hot, Some((on, Action::QuickToggle(QuickKind::Wifi))));

    if !on {
        p.text("Wi‑Fi desactivado", x + 10.0, y + 60.0, 12.5, muted, FontKind::Regular);
        return;
    }

    let mut list_y = y + 40.0;
    if wifi.connected {
        let card = Rect { x: x + 8.0, y: y + 40.0, w: 452.0, h: 62.0 };
        p.fill_round(card.x, card.y, card.w, card.h, 14.0, c(theme.card, 1.0));
        p.stroke_round(card.x, card.y, card.w, card.h, 14.0, white(0.05), 1.0);
        p.icon(Icon::Wifi, card.x + 26.0, card.y + 22.0, 18.0, accent);
        let ssid = p.fit(&wifi.ssid, card.w - 140.0, 13.0, FontKind::Semibold);
        p.text(&ssid, card.x + 48.0, card.y + 20.0, 13.0, text, FontKind::Semibold);
        p.text("Conectada", card.x + 48.0, card.y + 36.0, 10.5, muted, FontKind::Regular);
        let btn = Rect { x: card.x + card.w - 112.0, y: card.y + 32.0, w: 98.0, h: 22.0 };
        p.fill_round(btn.x, btn.y, btn.w, btn.h, 11.0, white(0.09));
        p.text_center("Desconectar", btn.x + btn.w * 0.5, btn.y + btn.h * 0.5, 10.5, text, FontKind::Semibold);
        push_hot(hot, btn.x, btn.y, btn.w, btn.h, Action::WifiDisconnect);
        list_y = y + 110.0;
    }

    // Contraseña de una red nueva
    if app.is_wifi_password_typing() {
        let field = Rect { x: x + 8.0, y: list_y, w: 452.0, h: 30.0 };
        p.fill_round(field.x, field.y, field.w, field.h, 10.0, c(theme.accent, 0.16));
        p.stroke_round(field.x, field.y, field.w, field.h, 10.0, c(theme.accent, 0.55), 1.0);
        let ssid = app.wifi_pending_ssid().unwrap_or("");
        let shown = format!("{}: {}|", ssid, app.input.as_deref().unwrap_or(""));
        let txt = p.fit(&shown, field.w - 24.0, 11.5, FontKind::Regular);
        p.text(&txt, field.x + 12.0, field.y + 19.5, 11.5, text, FontKind::Regular);
        push_hot(hot, field.x, field.y, field.w, field.h, Action::WifiPasswordInput);
        list_y += 38.0;
    }

    // Lista de redes
    let row_h = 40.0f32;
    let visible = if app.is_wifi_password_typing() { 3usize } else { 4usize };
    let max_scroll = wifi.networks.len().saturating_sub(visible);
    let scroll = app.wifi_scroll.min(max_scroll);
    if wifi.networks.is_empty() {
        p.text("Buscando redes… (pulsa actualizar)", x + 12.0, list_y + 18.0, 11.0, muted, FontKind::Regular);
    } else {
        for (row_i, net) in wifi.networks.iter().skip(scroll).take(visible).enumerate() {
            let i = scroll + row_i;
            let ry = list_y + row_i as f32 * row_h;
            let rr = Rect { x: x + 8.0, y: ry, w: 452.0, h: row_h - 6.0 };
            let current = wifi.connected && net.ssid.eq_ignore_ascii_case(&wifi.ssid);
            p.fill_round(rr.x, rr.y, rr.w, rr.h, 10.0, if current { c(theme.accent, 0.13) } else { white(0.035) });
            p.icon(if net.secured { Icon::Lock } else { Icon::Wifi }, rr.x + 22.0, rr.y + 17.0, 14.0, if current { accent } else { text });
            let label = p.fit(&net.ssid, rr.w - 150.0, 12.0, FontKind::Regular);
            p.text(&label, rr.x + 42.0, rr.y + 20.0, 12.0, text, FontKind::Regular);
            let right = if current {
                "Conectada".to_string()
            } else if net.saved {
                "Guardada".to_string()
            } else if net.signal > 0 {
                format!("{}%", net.signal)
            } else {
                String::new()
            };
            if !right.is_empty() {
                p.text_right(&right, rr.x + rr.w - 14.0, rr.y + 20.0, 9.5, muted, FontKind::Regular);
            }
            push_hot(hot, rr.x, rr.y, rr.w, rr.h, Action::WifiConnect(i));
        }
        if max_scroll > 0 {
            let note = format!("{}-{} de {}", scroll + 1, (scroll + visible).min(wifi.networks.len()), wifi.networks.len());
            p.text_right(&note, x + 452.0, list_y + visible as f32 * row_h + 6.0, 9.5, muted, FontKind::Regular);
        }
    }

    // Pie
    let fy = y + 296.0;
    p.text("Más opciones de configuración Wi‑Fi", x + 8.0, fy, 10.5, muted, FontKind::Regular);
    push_hot(hot, x + 4.0, fy - 12.0, 240.0, 24.0, Action::WifiSettings);
    p.icon(Icon::Refresh, x + 444.0, fy - 4.0, 14.0, muted);
    push_hot(hot, x + 428.0, fy - 18.0, 32.0, 30.0, Action::WifiRescan);
}

fn draw_bluetooth_panel(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let on = app.snap.quick.bt_on;
    panel_header(p, x, y, "Bluetooth", theme, hot, Some((on, Action::QuickToggle(QuickKind::Bluetooth))));
    if !on {
        p.text("Bluetooth desactivado", x + 10.0, y + 60.0, 12.5, muted, FontKind::Regular);
        return;
    }
    p.text("Dispositivos vinculados", x + 10.0, y + 54.0, 10.5, muted, FontKind::Semibold);
    let row_h = 36.0f32;
    let visible = 5usize;
    let devices = &app.snap.bt.devices;
    let max_scroll = devices.len().saturating_sub(visible);
    let scroll = app.wifi_scroll.min(max_scroll);
    if devices.is_empty() {
        p.text("Sin dispositivos vinculados.", x + 10.0, y + 78.0, 11.5, muted, FontKind::Regular);
    } else {
        for (row_i, name) in devices.iter().skip(scroll).take(visible).enumerate() {
            let ry = y + 66.0 + row_i as f32 * row_h;
            let rr = Rect { x: x + 8.0, y: ry, w: 452.0, h: row_h - 6.0 };
            p.fill_round(rr.x, rr.y, rr.w, rr.h, 10.0, white(0.035));
            p.icon(Icon::Bluetooth, rr.x + 22.0, rr.y + 15.0, 14.0, text);
            let label = p.fit(name, rr.w - 44.0, 12.0, FontKind::Regular);
            p.text(&label, rr.x + 42.0, rr.y + 18.0, 12.0, text, FontKind::Regular);
        }
        if max_scroll > 0 {
            let note = format!("{}-{} de {}", scroll + 1, (scroll + visible).min(devices.len()), devices.len());
            p.text_right(&note, x + 452.0, y + 66.0 + visible as f32 * row_h + 4.0, 9.5, muted, FontKind::Regular);
        }
    }
    let fy = y + 296.0;
    p.text("Más opciones de Bluetooth", x + 8.0, fy, 10.5, muted, FontKind::Regular);
    push_hot(hot, x + 4.0, fy - 12.0, 220.0, 24.0, Action::BtSettings);
    p.icon(Icon::Refresh, x + 444.0, fy - 4.0, 14.0, muted);
    push_hot(hot, x + 428.0, fy - 18.0, 32.0, 30.0, Action::BtScan);
}

fn draw_project_panel(p: &mut Painter, _app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    panel_header(p, x, y, "Proyectar", theme, hot, None);
    p.text("Elige cómo mostrar la pantalla:", x + 10.0, y + 54.0, 11.0, muted, FontKind::Regular);
    let modes = ["Solo PC", "Duplicar", "Extender", "Solo 2.ª pantalla"];
    for (i, label) in modes.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let bw = 220.0f32;
        let bh = 74.0f32;
        let bx = x + 8.0 + col as f32 * (bw + 8.0);
        let by = y + 70.0 + row as f32 * (bh + 10.0);
        p.fill_round(bx, by, bw, bh, 14.0, white(0.045));
        p.stroke_round(bx, by, bw, bh, 14.0, white(0.05), 1.0);
        p.icon(Icon::Projector, bx + bw * 0.5, by + 28.0, 24.0, text);
        p.text_center(label, bx + bw * 0.5, by + 56.0, 11.5, text, FontKind::Semibold);
        push_hot(hot, bx, by, bw, bh, Action::ProjectMode(i as u8));
    }
    p.text("Usa DisplaySwitch de Windows. Algunos equipos tardan unos segundos.", x + 10.0, y + 250.0, 9.5, muted, FontKind::Regular);
}

fn draw_display_panel(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>, out: &mut RenderOut) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    panel_header(p, x, y, "Pantalla", theme, hot, None);
    p.text("Brillo", x + 10.0, y + 56.0, 11.5, text, FontKind::Semibold);
    let pct = app.snap.brightness.unwrap_or(100) as f32;
    p.text_right(&format!("{:.0}%", pct), x + 452.0, y + 56.0, 11.0, muted, FontKind::Regular);
    let bar = Rect { x: x + 10.0, y: y + 72.0, w: 444.0, h: 10.0 };
    p.fill_round(bar.x, bar.y, bar.w, bar.h, 5.0, white(0.10));
    let fw = bar.w * (pct / 100.0).clamp(0.0, 1.0);
    if fw > 1.0 {
        p.fill_round(bar.x, bar.y, fw, bar.h, 5.0, accent);
    }
    p.fill_circle(bar.x + fw, bar.y + 5.0, 7.0, accent);
    push_hot(hot, bar.x, bar.y - 12.0, bar.w, bar.h + 24.0, Action::BrightnessBar);
    out.brightness_bar = Some(bar);
    if app.snap.brightness.is_none() {
        p.text("El brillo no se puede controlar en este monitor.", x + 10.0, y + 100.0, 10.5, muted, FontKind::Regular);
    }
    p.text("Arrastra la barra para ajustar el brillo.", x + 10.0, y + 116.0, 10.0, muted, FontKind::Regular);
}

fn draw_sound_panel(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>, out: &mut RenderOut) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    panel_header(p, x, y, "Sonido", theme, hot, None);
    p.text("Volumen", x + 10.0, y + 56.0, 11.5, text, FontKind::Semibold);
    let label = if app.snap.muted {
        "Silenciado".to_string()
    } else {
        format!("{:.0}%", app.snap.volume * 100.0)
    };
    p.text_right(&label, x + 452.0, y + 56.0, 11.0, muted, FontKind::Regular);
    let bar = Rect { x: x + 10.0, y: y + 72.0, w: 380.0, h: 10.0 };
    p.fill_round(bar.x, bar.y, bar.w, bar.h, 5.0, white(0.10));
    let fw = if app.snap.muted { 0.0 } else { bar.w * app.snap.volume.clamp(0.0, 1.0) };
    if fw > 1.0 {
        p.fill_round(bar.x, bar.y, fw, bar.h, 5.0, accent);
    }
    p.fill_circle(bar.x + fw, bar.y + 5.0, 7.0, accent);
    push_hot(hot, bar.x, bar.y - 12.0, bar.w, bar.h + 24.0, Action::VolumeBar);
    out.volume_bar = Some(bar);

    let mb = Rect { x: x + 404.0, y: y + 58.0, w: 48.0, h: 34.0 };
    p.fill_round(mb.x, mb.y, mb.w, mb.h, 10.0, white(0.07));
    p.icon(if app.snap.muted { Icon::VolumeMute } else { Icon::Volume }, mb.x + 24.0, mb.y + 17.0, 16.0, text);
    push_hot(hot, mb.x, mb.y, mb.w, mb.h, Action::ToggleMute);

    if app.snap.media.has_session {
        let t = p.fit(&app.snap.media.title, 440.0, 11.0, FontKind::Regular);
        p.text(&t, x + 10.0, y + 116.0, 11.0, muted, FontKind::Regular);
    }
}

fn draw_tab_quick_actions(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>, out: &mut RenderOut) {
    if let Some(panel) = app.quick_panel {
        match panel {
            QuickPanel::Wifi => draw_wifi_panel(p, app, x, y, theme, hot),
            QuickPanel::Bluetooth => draw_bluetooth_panel(p, app, x, y, theme, hot),
            QuickPanel::Project => draw_project_panel(p, app, x, y, theme, hot),
            QuickPanel::Display => draw_display_panel(p, app, x, y, theme, hot, out),
            QuickPanel::Sound => draw_sound_panel(p, app, x, y, theme, hot, out),
        }
        return;
    }
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    let typing = app.is_quick_action_typing();

    p.text("ACCESOS RÁPIDOS", x + 8.0, y + 16.0, 10.0, muted, FontKind::Semibold);
    if !typing {
        p.text("clic para activar · rueda para desplazar", x + 140.0, y + 16.0, 9.5, muted, FontKind::Regular);
    }

    let mut grid_y = y + 28.0;
    if typing {
        let field = Rect { x: x + 8.0, y: y + 26.0, w: 452.0, h: 30.0 };
        p.fill_round(field.x, field.y, field.w, field.h, 10.0, c(theme.accent, 0.16));
        p.stroke_round(field.x, field.y, field.w, field.h, 10.0, c(theme.accent, 0.55), 1.0);
        let shown = format!("{}|", app.input.as_deref().unwrap_or(""));
        let txt = p.fit(&shown, field.w - 28.0, 12.0, FontKind::Regular);
        p.text(&txt, field.x + 12.0, field.y + 19.5, 12.0, text, FontKind::Regular);
        p.icon(Icon::Plus, field.x + field.w - 16.0, field.y + 15.0, 12.0, accent);
        push_hot(hot, field.x, field.y, field.w, field.h, Action::QuickActionInput);
        grid_y = y + 68.0;
    }

    let cols = 3usize;
    let gap = 8.0f32;
    let grid_w = 452.0f32;
    let tile_w = (grid_w - gap * (cols as f32 - 1.0)) / cols as f32;
    let tile_h = 54.0f32;
    let label_h = 24.0f32;
    let cell_h = tile_h + label_h + 6.0;
    let visible_rows = 3usize;

    let items = &app.data.quick_actions;
    if items.is_empty() {
        p.text("No hay accesos. Clic derecho para agregar uno.", x + 12.0, grid_y + 18.0, 11.5, muted, FontKind::Regular);
        return;
    }
    let cells = items.len();
    let total_rows = (cells + cols - 1) / cols;
    let max_scroll = total_rows.saturating_sub(visible_rows);
    let scroll = app.quick_actions_scroll.min(max_scroll);
    let first = scroll * cols;
    let last = ((scroll + visible_rows) * cols).min(cells);

    for cell_idx in first..last {
        let pos = cell_idx - first;
        let col = pos % cols;
        let row = pos / cols;
        let tx = x + 8.0 + col as f32 * (tile_w + gap);
        let ty = grid_y + row as f32 * cell_h;

        {
            let item = &items[cell_idx];
            let active = quick_active(item, &app.snap.quick);
            p.fill_round(tx, ty, tile_w, tile_h, 12.0, if active { accent } else { c(theme.card, 1.0) });
            if !active {
                p.stroke_round(tx, ty, tile_w, tile_h, 12.0, white(0.07), 1.0);
            }
            let fg = if active { on_accent } else { text };
            p.icon(quick_icon(item), tx + 26.0, ty + tile_h * 0.5, 22.0, fg);
            draw_chevron(p, tx + tile_w - 20.0, ty + tile_h * 0.5, if active { with_alpha(on_accent, 0.8) } else { with_alpha(muted, 0.9) });

            // Etiqueta debajo (máx. 2 líneas)
            let lines = p.wrap(&item.name, tile_w, 10.5, FontKind::Regular, 2);
            for (li, line) in lines.iter().enumerate() {
                p.text_center(line, tx + tile_w * 0.5, ty + tile_h + 13.0 + li as f32 * 12.0, 10.5, text, FontKind::Regular);
            }

            // Zona principal: activa/desactiva si se puede; si no, abre el panel.
            let panel = quick_panel_for(item);
            let act_main = if let Some(k) = quick_toggle_kind(item) {
                Action::QuickToggle(k)
            } else if let Some(panel) = panel {
                Action::PanelOpen(panel)
            } else {
                Action::QuickActionRun(cell_idx)
            };
            // El chevron abre el subpanel si existe; si no, los ajustes/comando.
            let act_chevron = if let Some(panel) = panel {
                Action::PanelOpen(panel)
            } else {
                Action::QuickActionRun(cell_idx)
            };
            push_hot(hot, tx, ty, tile_w - 34.0, tile_h + label_h, act_main);
            push_hot(hot, tx + tile_w - 34.0, ty, 34.0, tile_h + label_h, act_chevron);
            out.quick_tiles.push((cell_idx, Rect { x: tx, y: ty, w: tile_w, h: tile_h + label_h }));
        }
    }

    // Barra de desplazamiento
    if max_scroll > 0 {
        let track_x = x + 464.0;
        let track_y = grid_y;
        let track_h = visible_rows as f32 * cell_h - label_h;
        p.fill_round(track_x, track_y, 3.0, track_h, 1.5, white(0.10));
        let total_h = total_rows as f32 * cell_h;
        let thumb_h = (track_h * track_h / total_h).max(20.0).min(track_h);
        let frac = scroll as f32 / max_scroll as f32;
        let thumb_y = track_y + (track_h - thumb_h) * frac;
        p.fill_round(track_x, thumb_y, 3.0, thumb_h, 1.5, with_alpha(text, 0.55));
    }
}

// ---------------------------------------------------------------------------
// Pestaña: Enfoque
// ---------------------------------------------------------------------------

fn draw_tab_launcher(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);

    p.text("LANZADOR DE APPS", x + 8.0, y + 16.0, 10.0, muted, FontKind::Semibold);
    p.text("Enter para agregar · formato: Nombre | ruta/comando", x + 140.0, y + 16.0, 9.5, muted, FontKind::Regular);

    // Campo para agregar
    let field = Rect { x: x + 8.0, y: y + 28.0, w: 452.0, h: 30.0 };
    let typing = app.is_launcher_typing();
    p.fill_round(field.x, field.y, field.w, field.h, 10.0, if typing { c(theme.accent, 0.16) } else { white(0.055) });
    if typing {
        p.stroke_round(field.x, field.y, field.w, field.h, 10.0, c(theme.accent, 0.55), 1.0);
    }
    if typing {
        if let Some(input) = &app.input {
            let shown = format!("{}|", input);
            let txt = p.fit(&shown, field.w - 28.0, 12.0, FontKind::Regular);
            p.text(&txt, field.x + 12.0, field.y + 19.5, 12.0, text, FontKind::Regular);
        }
    } else {
        p.text("Agregar app o URL… (ej. Notion | https://notion.so)", field.x + 12.0, field.y + 19.5, 11.5, muted, FontKind::Regular);
    }
    p.icon(Icon::Plus, field.x + field.w - 16.0, field.y + 15.0, 12.0, if typing { accent } else { muted });
    push_hot(hot, field.x, field.y, field.w, field.h, Action::NoteInput);

    // Lista de apps (2 columnas) con scroll
    let items = &app.data.launcher;
    if items.is_empty() {
        p.text("No hay apps. Agregá una arriba.", x + 18.0, y + 96.0, 12.5, muted, FontKind::Regular);
        return;
    }

    let cols = 2usize;
    let col_w = 226.0f32;
    let row_h = 40.0f32;
    let top = y + 68.0;
    let max_rows = 6usize;
    let visible = cols * max_rows;
    let max_scroll = items.len().saturating_sub(visible);
    let scroll = app.launcher_scroll.min(max_scroll);
    for (row_i, item) in items.iter().skip(scroll).take(visible).enumerate() {
        let i = scroll + row_i;
        let col = row_i % cols;
        let row = row_i / cols;
        let rx = x + 8.0 + col as f32 * col_w;
        let ry = top + row as f32 * row_h;
        p.fill_round(rx, ry, col_w - 8.0, row_h - 6.0, 10.0, white(0.045));
        p.stroke_round(rx, ry, col_w - 8.0, row_h - 6.0, 10.0, white(0.05), 1.0);
        p.fill_round(rx + 8.0, ry + 7.0, 20.0, 20.0, 6.0, c(theme.accent, 0.18));
        p.icon(Icon::Apps, rx + 18.0, ry + 17.0, 12.0, accent);
        let name = p.fit(&item.name, col_w - 8.0 - 64.0, 12.5, FontKind::Semibold);
        p.text(&name, rx + 36.0, ry + 16.0, 12.5, text, FontKind::Semibold);
        let path = p.fit(&item.path, col_w - 8.0 - 64.0, 9.5, FontKind::Regular);
        p.text(&path, rx + 36.0, ry + 29.0, 9.5, muted, FontKind::Regular);

        let del = Rect { x: rx + col_w - 8.0 - 26.0, y: ry + 7.0, w: 20.0, h: 20.0 };
        p.icon(Icon::Close, del.x + 10.0, del.y + 10.0, 10.0, muted);
        push_hot(hot, del.x, del.y, del.w, del.h, Action::LauncherRemove(i));

        push_hot(hot, rx, ry, col_w - 8.0 - 30.0, row_h - 6.0, Action::LaunchApp(i));
    }
    if max_scroll > 0 {
        let note = format!("{}-{} de {}", scroll + 1, (scroll + visible).min(items.len()), items.len());
        p.text(&note, x + 10.0, top + max_rows as f32 * row_h + 6.0, 10.0, muted, FontKind::Regular);
        p.text("rueda para ver más", x + 330.0, top + max_rows as f32 * row_h + 6.0, 10.0, muted, FontKind::Regular);
    }
}
fn draw_tab_perf(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);

    p.text("RENDIMIENTO (JUEGO / APP)", x + 8.0, y + 16.0, 10.0, muted, FontKind::Semibold);
    let target = app.data.perf_target.as_ref();
    let perf = &app.snap.perf;

    // Card estado
    let card = Rect { x: x + 8.0, y: y + 28.0, w: 452.0, h: 64.0 };
    draw_card(p, card, theme);

    let name = target.map(|t| t.name.as_str()).unwrap_or("Ninguna app seleccionada");
    let name_fit = p.fit(name, 250.0, 14.0, FontKind::Semibold);
    p.text(&name_fit, card.x + 14.0, card.y + 22.0, 14.0, text, FontKind::Semibold);

    let (status, scol) = if target.is_none() {
        ("Elegí una app o buscá un .exe para monitorear".to_string(), muted)
    } else if perf.running {
        ("En ejecución".to_string(), c(theme.ok, 1.0))
    } else {
        ("No detectada (se monitorea cuando se abra)".to_string(), c(theme.warn, 1.0))
    };
    p.text(&status, card.x + 14.0, card.y + 40.0, 10.5, scol, FontKind::Regular);

    let cpu = if perf.running { format!("{:.1}%", perf.cpu_pct) } else { "--".to_string() };
    let mem = if perf.running { format!("{:.0} MB", perf.mem_mb) } else { "--".to_string() };
    let m1x = card.x + 280.0;
    p.text("CPU", m1x, card.y + 18.0, 9.0, muted, FontKind::Semibold);
    p.text(&cpu, m1x, card.y + 36.0, 15.0, text, FontKind::Bold);
    p.text("RAM", m1x + 60.0, card.y + 18.0, 9.0, muted, FontKind::Semibold);
    p.text(&mem, m1x + 60.0, card.y + 36.0, 15.0, text, FontKind::Bold);
    // GPU (uso máximo de las GPUs, si el equipo tiene una)
    if let Some(g) = app.snap.gpu_util {
        // El contador `\\GPU Engine(*)\Utilization Percentage` ya devuelve el
        // porcentaje (0-100), así que solo se muestra el %.
        p.text("GPU", m1x + 110.0, card.y + 18.0, 9.0, muted, FontKind::Semibold);
        p.text(&format!("{}%", g.round() as i32), m1x + 110.0, card.y + 36.0, 15.0, text, FontKind::Bold);
    }

    // Búsqueda + botones
    let search = Rect { x: x + 8.0, y: y + 100.0, w: 220.0, h: 28.0 };
    let typing = app.is_perf_search_typing();
    p.fill_round(search.x, search.y, search.w, search.h, 10.0, if typing { c(theme.accent, 0.16) } else { white(0.055) });
    if typing { p.stroke_round(search.x, search.y, search.w, search.h, 10.0, c(theme.accent, 0.55), 1.0); }
    let search_text = if typing {
        format!("{}|", app.input.as_deref().unwrap_or(&app.perf_filter))
    } else if !app.perf_filter.is_empty() {
        app.perf_filter.clone()
    } else {
        String::new()
    };
    if search_text.is_empty() {
        p.text("Buscar o escribir nombre.exe…", search.x + 10.0, search.y + 18.0, 10.5, muted, FontKind::Regular);
    } else {
        let shown = p.fit(&search_text, search.w - 20.0, 11.0, FontKind::Regular);
        p.text(&shown, search.x + 10.0, search.y + 18.0, 11.0, text, FontKind::Regular);
    }
    push_hot(hot, search.x, search.y, search.w, search.h, Action::PerfSearchInput);

    let browse = Rect { x: x + 234.0, y: y + 100.0, w: 86.0, h: 28.0 };
    p.fill_round(browse.x, browse.y, browse.w, browse.h, 14.0, c(theme.accent, 0.18));
    p.stroke_round(browse.x, browse.y, browse.w, browse.h, 14.0, c(theme.accent, 0.35), 1.0);
    p.text_center("Buscar .exe", browse.x + browse.w * 0.5, browse.y + browse.h * 0.5, 10.5, text, FontKind::Semibold);
    push_hot(hot, browse.x, browse.y, browse.w, browse.h, Action::PerfBrowseExe);

    let refresh = Rect { x: x + 326.0, y: y + 100.0, w: 72.0, h: 28.0 };
    p.fill_round(refresh.x, refresh.y, refresh.w, refresh.h, 14.0, accent);
    p.text_center("Actualizar", refresh.x + refresh.w * 0.5, refresh.y + refresh.h * 0.5, 10.5, on_accent, FontKind::Semibold);
    push_hot(hot, refresh.x, refresh.y, refresh.w, refresh.h, Action::PerfRefresh);

    let clear = Rect { x: x + 404.0, y: y + 100.0, w: 56.0, h: 28.0 };
    p.fill_round(clear.x, clear.y, clear.w, clear.h, 14.0, white(0.08));
    p.text_center("Quitar", clear.x + clear.w * 0.5, clear.y + clear.h * 0.5, 10.5, text, FontKind::Semibold);
    push_hot(hot, clear.x, clear.y, clear.w, clear.h, Action::PerfClear);

    // Lista de candidatos (filtrada) con scroll
    let list_y = y + 136.0;
    let row_h = 24.0f32;
    let max = 6usize;
    let candidates = app.filtered_perf_candidates();
    let max_scroll = candidates.len().saturating_sub(max);
    let scroll = app.perf_scroll.min(max_scroll);
    if app.perf_candidates.is_empty() {
        p.text("Pulsa “Actualizar” para ver apps/juegos en ejecución, o usa “Buscar .exe”.", x + 14.0, list_y + 18.0, 11.0, muted, FontKind::Regular);
        p.text("También podés escribir el nombre (ej. juego.exe) y Enter.", x + 14.0, list_y + 36.0, 10.5, muted, FontKind::Regular);
    } else if candidates.is_empty() {
        p.text("No hay coincidencias. Enter para usar el nombre escrito manualmente.", x + 14.0, list_y + 18.0, 11.0, muted, FontKind::Regular);
    } else {
        for (i, (name, _)) in candidates.iter().skip(scroll).take(max).enumerate() {
            let ry = list_y + i as f32 * row_h;
            let rr = Rect { x: x + 8.0, y: ry, w: 452.0, h: row_h - 4.0 };
            let selected = target.map(|t| t.name.eq_ignore_ascii_case(name)).unwrap_or(false);
            p.fill_round(rr.x, rr.y, rr.w, rr.h, 8.0, if selected { c(theme.accent, 0.18) } else { white(0.04) });
            if selected {
                p.stroke_round(rr.x, rr.y, rr.w, rr.h, 8.0, c(theme.accent, 0.45), 1.0);
            }
            let label = p.fit(name, rr.w - 24.0, 11.5, FontKind::Regular);
            p.text(&label, rr.x + 12.0, rr.y + 14.0, 11.5, if selected { text } else { c(theme.text, 0.88) }, if selected { FontKind::Semibold } else { FontKind::Regular });
            // mapear al índice real en perf_candidates
            if let Some(real_idx) = app.perf_candidates.iter().position(|(n, _)| n == name) {
                push_hot(hot, rr.x, rr.y, rr.w, rr.h, Action::PerfSelect(real_idx));
            }
        }
        if max_scroll > 0 {
            let note = format!("{}-{} de {}  (rueda para ver más)", scroll + 1, (scroll + max).min(candidates.len()), candidates.len());
            p.text(&note, x + 16.0, list_y + max as f32 * row_h + 10.0, 10.0, muted, FontKind::Regular);
        }
    }
}
fn draw_tab_focus(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    let fs = &app.data.focus;
    let remaining = app.focus_remaining_ms();
    let frac = if fs.total_ms > 0 { (remaining as f32 / fs.total_ms as f32).clamp(0.0, 1.0) } else { 0.0 };

    // Anillo grande
    let rcx = x + 104.0;
    let rcy = y + 132.0;
    let rr = 76.0;
    p.stroke_circle(rcx, rcy, rr, white(0.075), 11.0);
    if frac > 0.001 {
        let start = -std::f32::consts::FRAC_PI_2;
        p.stroke_arc(rcx, rcy, rr, start, std::f32::consts::TAU * frac, accent, 11.0);
    }
    p.text_center(&format_mmss(remaining), rcx, rcy - 8.0, 30.0, text, FontKind::Bold);
    let phase_label = match fs.phase {
        Phase::Focus => "ENFOQUE",
        Phase::Break => "DESCANSO",
    };
    p.text_center(phase_label, rcx, rcy + 24.0, 9.5, muted, FontKind::Semibold);

    // Columna derecha
    let rx = x + 226.0;
    let rw = 242.0;
    p.text("Modo enfoque", rx, y + 26.0, 15.0, text, FontKind::Semibold);
    let lines = p.wrap("Pomodoro con descansos automáticos. Cada sesión completada suma al contador de hoy.", rw, 11.5, FontKind::Regular, 2);
    for (i, line) in lines.iter().enumerate() {
        p.text(line, rx, y + 46.0 + i as f32 * 16.0, 11.5, muted, FontKind::Regular);
    }

    p.text("DURACIÓN DEL ENFOQUE", rx, y + 94.0, 9.5, muted, FontKind::Semibold);
    for (i, mins) in [15u32, 25, 50].iter().enumerate() {
        let chip = Rect { x: rx + i as f32 * 70.0, y: y + 103.0, w: 64.0, h: 28.0 };
        let selected = app.settings.focus_minutes == *mins;
        if selected {
            p.fill_round(chip.x, chip.y, chip.w, chip.h, 14.0, accent);
        } else {
            p.fill_round(chip.x, chip.y, chip.w, chip.h, 14.0, white(0.06));
        }
        p.text_center(&format!("{} min", mins), chip.x + chip.w * 0.5, chip.y + chip.h * 0.5, 11.0, if selected { on_accent } else { text }, FontKind::Semibold);
        push_hot(hot, chip.x, chip.y, chip.w, chip.h, Action::FocusMinutes(*mins));
    }

    // Botones
    let by = y + 150.0;
    let primary = Rect { x: rx, y: by, w: 100.0, h: 36.0 };
    p.fill_round(primary.x, primary.y, primary.w, primary.h, 18.0, accent);
    p.text_center(if fs.running { "Pausar" } else { "Iniciar" }, primary.x + primary.w * 0.5, primary.y + primary.h * 0.5, 12.0, on_accent, FontKind::Semibold);
    push_hot(hot, primary.x, primary.y, primary.w, primary.h, Action::FocusStartPause);

    let secondary = Rect { x: rx + 108.0, y: by, w: 86.0, h: 36.0 };
    p.fill_round(secondary.x, secondary.y, secondary.w, secondary.h, 18.0, white(0.07));
    p.text_center("Reiniciar", secondary.x + secondary.w * 0.5, secondary.y + secondary.h * 0.5, 11.5, text, FontKind::Semibold);
    push_hot(hot, secondary.x, secondary.y, secondary.w, secondary.h, Action::FocusReset);

    let skip = Rect { x: rx + 202.0, y: by, w: 36.0, h: 36.0 };
    p.fill_round(skip.x, skip.y, skip.w, skip.h, 18.0, white(0.07));
    p.icon(Icon::Next, skip.x + 18.0, skip.y + 18.0, 14.0, text);
    push_hot(hot, skip.x, skip.y, skip.w, skip.h, Action::FocusSkip);

    // Estadísticas
    let stats = Rect { x: rx, y: y + 204.0, w: rw, h: 62.0 };
    draw_card(p, stats, theme);
    p.text("SESIONES HOY", stats.x + 16.0, stats.y + 19.0, 9.0, muted, FontKind::Semibold);
    p.text(&format!("{}", fs.completed_today), stats.x + 16.0, stats.y + 45.0, 19.0, accent, FontKind::Semibold);
    p.text("DESCANSO", stats.x + 124.0, stats.y + 19.0, 9.0, muted, FontKind::Semibold);
    p.text(&format!("{} min", app.settings.break_minutes), stats.x + 124.0, stats.y + 44.0, 13.5, text, FontKind::Semibold);

    p.text("Al terminar el enfoque empieza el descanso automáticamente.", rx, y + 292.0, 10.5, muted, FontKind::Regular);
}

// ---------------------------------------------------------------------------
// Pestaña: Notificaciones
// ---------------------------------------------------------------------------

fn notif_icon(kind: NotificationKind) -> Icon {
    match kind {
        NotificationKind::Clipboard => Icon::Clipboard,
        NotificationKind::Media => Icon::Music,
        NotificationKind::Battery => Icon::Battery,
        NotificationKind::Focus => Icon::Timer,
        NotificationKind::Note => Icon::Folder,
        NotificationKind::Weather => Icon::WeatherSun,
        NotificationKind::Perf => Icon::Gauge,
        NotificationKind::Wifi => Icon::Wifi,
        NotificationKind::Info => Icon::Bell,
    }
}

fn draw_tab_notifications(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let items = &app.data.notifications;

    let tw = p.text("Notificaciones", x + 2.0, y + 18.0, 14.0, text, FontKind::Semibold);
    p.text(&format!("{}", items.len()), x + 2.0 + tw + 10.0, y + 18.0, 10.5, muted, FontKind::Regular);
    let clear = Rect { x: x + 468.0 - 78.0, y: y + 2.0, w: 78.0, h: 26.0 };
    p.fill_round(clear.x, clear.y, clear.w, clear.h, 13.0, white(if items.is_empty() { 0.035 } else { 0.07 }));
    p.text_center(
        "Limpiar",
        clear.x + clear.w * 0.5,
        clear.y + clear.h * 0.5,
        11.0,
        if items.is_empty() { with_alpha(muted, 0.5) } else { text },
        FontKind::Semibold,
    );
    if !items.is_empty() {
        push_hot(hot, clear.x, clear.y, clear.w, clear.h, Action::NotifClear);
    }
    p.text("Historial de avisos de la notch.", x + 2.0, y + 38.0, 10.0, muted, FontKind::Regular);
    let mut list_y = y + 50.0;
    if !app.snap.toast_allowed {
        p.text(
            "Avisos de otras apps: activa el permiso con el paquete MSIX.",
            x + 2.0,
            y + 52.0,
            9.5,
            with_alpha(muted, 0.85),
            FontKind::Regular,
        );
        list_y = y + 64.0;
    }
    if items.is_empty() {
        p.fill_circle(x + 234.0, y + 130.0, 30.0, white(0.055));
        p.icon(Icon::Bell, x + 234.0, y + 130.0, 28.0, muted);
        p.text_center("Sin notificaciones", x + 234.0, y + 180.0, 14.0, text, FontKind::Semibold);
        p.text_center("Aquí aparecerán los avisos de la notch.", x + 234.0, y + 202.0, 11.5, muted, FontKind::Regular);
        return;
    }

    let row_h = 54.0f32;
    let visible = 4usize;
    let max_scroll = items.len().saturating_sub(visible);
    let scroll = app.notif_scroll.min(max_scroll);
    let now = now_unix();
    for (row_i, n) in items.iter().skip(scroll).take(visible).enumerate() {
        let ry = list_y + row_i as f32 * row_h;
        let row = Rect { x, y: ry, w: 468.0, h: row_h - 6.0 };
        p.fill_round(row.x, row.y, row.w, row.h, 12.0, c(theme.card, 1.0));
        p.stroke_round(row.x, row.y, row.w, row.h, 12.0, white(0.04), 1.0);
        p.fill_circle(row.x + 24.0, row.y + 24.0, 14.0, c(theme.accent, 0.14));
        p.icon(notif_icon(n.kind), row.x + 24.0, row.y + 24.0, 14.0, accent);
        let title = p.fit(&n.title, row.w - 48.0 - 96.0, 12.0, FontKind::Semibold);
        p.text(&title, row.x + 46.0, row.y + 20.0, 12.0, text, FontKind::Semibold);
        let body = p.fit(&n.body, row.w - 48.0 - 96.0, 10.5, FontKind::Regular);
        p.text(&body, row.x + 46.0, row.y + 35.0, 10.5, muted, FontKind::Regular);
        let ago = format_ago(n.created, now);
        p.text_right(&ago, row.x + row.w - 34.0, row.y + 20.0, 9.5, muted, FontKind::Regular);
        let del = Rect { x: row.x + row.w - 22.0, y: row.y + 12.0, w: 16.0, h: 16.0 };
        p.icon(Icon::Close, del.x + 8.0, del.y + 8.0, 8.0, muted);
        push_hot(hot, del.x, del.y, del.w, del.h, Action::NotifRemove(n.id));
    }
    if max_scroll > 0 {
        let note = format!("{}-{} de {}", scroll + 1, (scroll + visible).min(items.len()), items.len());
        p.text_right(&note, x + 468.0, y + 300.0, 9.5, muted, FontKind::Regular);
    }
}

// ---------------------------------------------------------------------------
// Pestaña: Ajustes
// ---------------------------------------------------------------------------

fn draw_tab_settings(p: &mut Painter, app: &App, x: f32, y: f32, theme: &Theme, hot: &mut Vec<Hot>) {
    let y = y - app.settings_scroll;
    let text = c(theme.text, 1.0);
    let muted = c(theme.muted, 1.0);
    let accent = c(theme.accent, 1.0);
    let on_accent = c(theme.on_accent, 1.0);
    let s = &app.settings;

    // --- Forma ---
    p.text("Forma", x + 2.0, y + 20.0, 12.5, text, FontKind::Semibold);
    p.text("Notch pegada al borde o isla flotante", x + 2.0, y + 36.0, 10.5, muted, FontKind::Regular);
    let seg = Rect { x: x + 468.0 - 132.0, y: y + 10.0, w: 132.0, h: 30.0 };
    p.fill_round(seg.x, seg.y, seg.w, seg.h, 15.0, white(0.055));
    for (i, (mode, label)) in [(Mode::Notch, "Notch"), (Mode::Island, "Isla")].iter().enumerate() {
        let half = Rect { x: seg.x + 2.0 + i as f32 * 64.0, y: seg.y + 2.0, w: 64.0, h: 26.0 };
        let selected = s.mode == *mode;
        if selected {
            p.fill_round(half.x, half.y, half.w, half.h, 13.0, accent);
        }
        p.text_center(label, half.x + half.w * 0.5, half.y + half.h * 0.5, 11.0, if selected { on_accent } else { text }, FontKind::Semibold);
        push_hot(hot, half.x, half.y, half.w, half.h, Action::SetMode(*mode));
    }

    // --- Tema ---
    p.text("Tema", x + 2.0, y + 66.0, 12.5, text, FontKind::Semibold);
    p.text("Paleta de colores de la notch", x + 2.0, y + 82.0, 10.5, muted, FontKind::Regular);
    let sw_start = x + 468.0 - (ThemeId::ALL.len() as f32 * 27.0) + 13.5;
    let sw_y = y + 62.0;
    for (i, id) in ThemeId::ALL.iter().enumerate() {
        let t = id.theme();
        let cx = sw_start + i as f32 * 27.0;
        let selected = s.theme == *id;
        let dot = if *id == ThemeId::Oled { [235u8, 235, 240] } else { t.accent };
        p.fill_circle(cx, sw_y, 10.5, c(dot, 1.0));
        if selected {
            p.stroke_circle(cx, sw_y, 14.0, white(0.92), 1.8);
        } else {
            p.stroke_circle(cx, sw_y, 10.5, white(0.18), 1.0);
        }
        push_hot(hot, cx - 13.5, sw_y - 14.0, 27.0, 28.0, Action::SetTheme(*id));
    }

    // --- Tamaño de texto ---
    p.text("Tamaño de texto", x + 2.0, y + 106.0, 12.0, text, FontKind::Semibold);
    let sizes: [(u16, &str); 4] = [(90, "90%"), (100, "100%"), (110, "110%"), (125, "125%")];
    let start_x = x + 468.0 - (4.0 * 42.0 + 3.0 * 4.0);
    for (i, (pct, label)) in sizes.iter().enumerate() {
        let bx = start_x + i as f32 * 46.0;
        let by = y + 94.0;
        let bw = 42.0; let bh = 22.0;
        let selected = s.text_scale_pct == *pct;
        p.fill_round(bx, by, bw, bh, 11.0, if selected { accent } else { white(0.06) });
        p.text_center(label, bx + bw * 0.5, by + bh * 0.5, 10.0, if selected { on_accent } else { text }, FontKind::Semibold);
        push_hot(hot, bx, by, bw, bh, Action::SetTextScale(*pct));
    }

    // --- Tamaño minimizada / expandida ---
    p.text("Tamaño minimizada", x + 2.0, y + 132.0, 12.0, text, FontKind::Semibold);
    let csizes: [(u16, &str); 3] = [(85, "85%"), (100, "100%"), (115, "115%")];
    let start_x2 = x + 230.0;
    for (i, (pct, label)) in csizes.iter().enumerate() {
        let bx = start_x2 + i as f32 * 46.0;
        let by = y + 120.0; let bw = 42.0; let bh = 22.0;
        let selected = s.collapsed_scale_pct == *pct;
        p.fill_round(bx, by, bw, bh, 11.0, if selected { accent } else { white(0.06) });
        p.text_center(label, bx + bw * 0.5, by + bh * 0.5, 10.0, if selected { on_accent } else { text }, FontKind::Semibold);
        push_hot(hot, bx, by, bw, bh, Action::SetCollapsedScale(*pct));
    }
    p.text("Tamaño expandida", x + 2.0, y + 156.0, 12.0, text, FontKind::Semibold);
    let esizes: [(u16, &str); 3] = [(90, "90%"), (100, "100%"), (110, "110%")];
    for (i, (pct, label)) in esizes.iter().enumerate() {
        let bx = start_x2 + i as f32 * 46.0;
        let by = y + 144.0; let bw = 42.0; let bh = 22.0;
        let selected = s.expanded_scale_pct == *pct;
        p.fill_round(bx, by, bw, bh, 11.0, if selected { accent } else { white(0.06) });
        p.text_center(label, bx + bw * 0.5, by + bh * 0.5, 10.0, if selected { on_accent } else { text }, FontKind::Semibold);
        push_hot(hot, bx, by, bw, bh, Action::SetExpandedScale(*pct));
    }

    p.fill_round(x + 2.0, y + 174.0, 464.0, 1.0, 0.5, white(0.06));

    // --- Interruptores ---
    let toggles: [(&str, ToggleKey, bool); 7] = [
        ("Iniciar con Windows", ToggleKey::Autostart, app.autostart),
        ("Abrir al pasar el ratón", ToggleKey::Hover, s.open_on_hover),
        ("Animaciones", ToggleKey::Animations, s.animations),
        ("Oculto en capturas de pantalla", ToggleKey::Capture, s.hide_from_capture),
        ("Auto-ocultar en pantalla completa", ToggleKey::Fullscreen, s.fullscreen_autohide),
        ("Reloj en formato 24 h", ToggleKey::Clock24, s.clock_24h),
        ("Mostrar segundos en el reloj", ToggleKey::Seconds, s.clock_seconds),
    ];
    for (i, (label, key, on)) in toggles.iter().enumerate() {
        let cy = y + 192.0 + i as f32 * 24.0;
        p.text(label, x + 2.0, cy + 4.0, 11.5, text, FontKind::Regular);
        let sw = Rect { x: x + 468.0 - 40.0, y: cy - 10.0, w: 40.0, h: 20.0 };
        p.fill_round(sw.x, sw.y, sw.w, sw.h, 10.0, if *on { accent } else { white(0.14) });
        let kx = if *on { sw.x + sw.w - 10.0 } else { sw.x + 10.0 };
        p.fill_circle(kx, cy, 7.0, if *on { on_accent } else { white(0.85) });
        push_hot(hot, x, cy - 12.0, 468.0, 24.0, Action::Toggle(*key));
    }
}

// ---------------------------------------------------------------------------
// Render principal
// ---------------------------------------------------------------------------

impl App {
    pub fn render(&mut self) {
        self.dirty = false;
        self.pix.fill(Color::TRANSPARENT);

        let scale = self.scale;
        let text_scale = (self.settings.text_scale_pct as f32 / 100.0).clamp(0.8, 1.4);
        let c_scale = (self.settings.collapsed_scale_pct as f32 / 100.0).clamp(0.8, 1.3);
        let e_scale = (self.settings.expanded_scale_pct as f32 / 100.0).clamp(0.85, 1.15);
        let theme = self.settings.theme.theme();
        // Desenfoque del escritorio detrás de la ventana (solo tema Glass).
        let want_blur = self.settings.theme == ThemeId::Glass;
        if want_blur != self.blur {
            self.blur = want_blur;
            crate::platform::set_blur_behind(self.hwnd, want_blur);
        }
        // Región de la ventana (recorta el desenfoque a la forma dibujada).
        let mut region_req: Option<(f32, f32, f32, f32, f32, bool)> = None;
        let mode = self.settings.mode;
        let top = if mode == Mode::Notch { 0.0 } else { FLOAT_TOP };
        let cw = (if mode == Mode::Notch { 256.0 } else { 236.0 }) * c_scale;
        let ch = COLLAPSED_H * c_scale;
        let target_panel_h = panel_h_for_tab(self.tab);
        // No escalar más de lo que cabe en la ventana.
        let e_scale = e_scale
            .min((WIN_W - 8.0) / PANEL_W)
            .min(WIN_H / target_panel_h);
        let center_x = WIN_W * 0.5;
        let open_raw = self.open_x.clamp(0.0, 1.0);
        let open_e = ease_out_cubic(open_raw);
        let isl_raw = self.island_x.clamp(0.0, 1.0);
        let isl_e = ease_out_cubic(isl_raw);
        let expanded_vis = self.open_x > 0.001;
        let island_vis = self.island_x > 0.001 && self.island.is_some();
        // Ocultar la notch mientras se usa un navegador; el ratón la revela.
        let browser_hide = self.snap.browser_active
            && !self.hover_reveal
            && !self.expanded
            && self.island.is_none();
        let hairline = !expanded_vis
            && !island_vis
            && ((self.settings.fullscreen_autohide && self.snap.fullscreen) || browser_hide);

        let mut hot: Vec<Hot> = Vec::new();
        let mut out = RenderOut::default();
        let collapsed_ctx = CollapsedCtx {
            snap: &self.snap,
            settings: &self.settings,
            data: &self.data,
            now: self.now,
            focus_remaining: self.focus_remaining_ms(),
            art: self.art.as_ref(),
        };

        if expanded_vis && !island_vis {
            let cw0 = if mode == Mode::Notch { 256.0 } else { 236.0 };
            let ch0 = COLLAPSED_H;
            let pw0 = PANEL_W;
            let ph0 = target_panel_h;
            let ew = lerp(cw0, pw0, open_e);
            let eh = lerp(ch0, ph0, open_e);
            // El pintor escala las coordenadas por e_scale; dividimos el origen
            // para que el escalado quede centrado en la notch y pegado arriba.
            let ox = center_x / e_scale - ew * 0.5;
            let oy = top / e_scale;
            let rb = lerp(18.0, 28.0, open_e).min(eh * 0.5);
            let radii = if mode == Mode::Notch {
                [0.0, 0.0, rb, rb]
            } else {
                let r = lerp(17.0, 26.0, open_e).min(eh * 0.5);
                [r, r, r, r]
            };
            region_req = Some((
                ox * e_scale,
                oy * e_scale,
                ew * e_scale,
                eh * e_scale,
                rb * e_scale,
                mode == Mode::Island,
            ));

            // Fondo del panel (escala expandida)
            {
                let mut p = Painter { pix: &mut self.pix, scale, ui_scale: e_scale, text_scale, fonts: &self.fonts };
                draw_panel_bg(&mut p, ox, oy, ew, eh, radii, &theme, mode == Mode::Island);
            }
            // Contenido colapsado que se desvanece (sin escalar)
            {
                let collapsed_alpha = 1.0 - smoothstep(0.04, 0.32, open_raw);
                if collapsed_alpha > 0.01 {
                    let mut p = Painter { pix: &mut self.pix, scale, ui_scale: 1.0, text_scale, fonts: &self.fonts };
                    draw_collapsed(&mut p, &collapsed_ctx, cw0, ch0, center_x, top, collapsed_alpha, &theme);
                }
            }

            // Contenido expandido en una capa, recortado al panel
            let exp_alpha = smoothstep(0.68, 0.97, open_raw);
            if exp_alpha > 0.004 {
                let mut layer = std::mem::replace(&mut self.layer, Pixmap::new(1, 1).unwrap());
                layer.fill(Color::TRANSPARENT);
                let mut exp_hot: Vec<Hot> = Vec::new();
                {
                    let mut lp = Painter { pix: &mut layer, scale, ui_scale: e_scale, text_scale, fonts: &self.fonts };
                    let ox0 = center_x / e_scale - pw0 * 0.5;
                    let oy0 = top / e_scale;
                    draw_expanded(&mut lp, self, ox0, oy0, pw0, &theme, &mut exp_hot, &mut out);
                }
                if self.expanded {
                    if (e_scale - 1.0).abs() > 0.001 {
                        for h in &mut exp_hot {
                            h.rect.x *= e_scale;
                            h.rect.y *= e_scale;
                            h.rect.w *= e_scale;
                            h.rect.h *= e_scale;
                        }
                    }
                    hot = exp_hot;
                }
                let clip_path = {
                    let p = Painter { pix: &mut self.pix, scale, ui_scale: e_scale, text_scale, fonts: &self.fonts };
                    p.rrect_path(ox, oy, ew, eh, radii)
                };
                if let (Some(mut mask), Some(path)) = (
                    Mask::new(self.pix.width(), self.pix.height()),
                    clip_path,
                ) {
                    {
                        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                        let paint = PixmapPaint {
                            opacity: exp_alpha,
                            blend_mode: tiny_skia::BlendMode::SourceOver,
                            quality: FilterQuality::Bilinear,
                        };
                        self.pix.draw_pixmap(
                            0,
                            0,
                            layer.as_ref(),
                            &paint,
                            Transform::identity(),
                            Some(&mask),
                        );
                    }
                }
                self.layer = layer;
            }
        } else if island_vis {
            let isl = self.island.as_ref().unwrap();
            let iw = lerp(cw, isl.width, isl_e);
            let ih = lerp(ch, ISLAND_H, isl_e);
            let ix = center_x - iw * 0.5;
            let r = lerp(18.0, 24.0, isl_e).min(ih * 0.5);
            let radii = if mode == Mode::Notch {
                [0.0, 0.0, r, r]
            } else {
                [r, r, r, r]
            };
            region_req = Some((ix, top, iw, ih, r, mode == Mode::Island));
            {
                let mut p = Painter { pix: &mut self.pix, scale, ui_scale: 1.0, text_scale, fonts: &self.fonts };
                draw_panel_bg(&mut p, ix, top, iw, ih, radii, &theme, mode == Mode::Island);
                let c_alpha = 1.0 - smoothstep(0.08, 0.5, isl_raw);
                if c_alpha > 0.01 {
                    draw_collapsed(&mut p, &collapsed_ctx, cw, ch, center_x, top, c_alpha, &theme);
                }
                let i_alpha = smoothstep(0.52, 0.94, isl_raw);
                if i_alpha > 0.01 {
                    draw_island(&mut p, isl, center_x, top, &theme, i_alpha);
                }
            }
            hot.push(Hot {
                rect: Rect { x: ix, y: top, w: iw, h: ih },
                action: Action::DismissIsland,
            });
        } else {
            if hairline {
                let mut p = Painter { pix: &mut self.pix, scale, ui_scale: 1.0, text_scale, fonts: &self.fonts };
                draw_hairline(&mut p, center_x, &theme);
                region_req = Some((center_x - 70.0, 0.0, 140.0, 9.0, 4.5, false));
                hot.push(Hot {
                    rect: Rect { x: center_x - 70.0, y: 0.0, w: 140.0, h: 9.0 },
                    action: Action::PillClick,
                });
            } else {
                let ix = center_x - cw * 0.5;
                let r = if mode == Mode::Notch { 18.0 } else { 17.0 };
                let radii = if mode == Mode::Notch {
                    [0.0, 0.0, r, r]
                } else {
                    [r, r, r, r]
                };
                region_req = Some((ix, top, cw, ch, r, mode == Mode::Island));
                {
                    let mut p = Painter { pix: &mut self.pix, scale, ui_scale: 1.0, text_scale, fonts: &self.fonts };
                    draw_panel_bg(&mut p, ix, top, cw, ch, radii, &theme, mode == Mode::Island);
                    draw_collapsed(&mut p, &collapsed_ctx, cw, ch, center_x, top, 1.0, &theme);
                }
                hot.push(Hot {
                    rect: Rect { x: ix, y: top, w: cw, h: ch },
                    action: Action::PillClick,
                });
            }
        }

        self.hot = hot;
        self.seek_bar = out.seek_bar;
        self.volume_bar = out.volume_bar;
        self.brightness_bar = out.brightness_bar;
        self.clip_list_rect = out.clip_list_rect;
        self.shelf_list_rect = out.shelf_list_rect;
        self.quick_tile_rects = std::mem::take(&mut out.quick_tiles);

        // Aplicar la región de la ventana solo si cambió. Se usa para el
        // desenfoque (Glass) y para no bloquear clics con la notch oculta.
        if self.blur || self.snap.browser_active {
            if let Some((rx, ry, rw, rh, rr, rt)) = region_req {
                let phys = (
                    (rx * scale).round() as i32,
                    (ry * scale).round() as i32,
                    (rw * scale).round() as i32,
                    (rh * scale).round() as i32,
                    (rr * scale).round() as i32,
                    rt,
                );
                if self.region != Some(phys) {
                    self.region = Some(phys);
                    crate::platform::set_window_region(
                        self.hwnd, phys.0, phys.1, phys.2, phys.3, phys.4, phys.5,
                    );
                }
            }
        } else if self.region.is_some() {
            self.region = None;
            crate::platform::clear_window_region(self.hwnd);
        }

        self.presenter.present(&self.pix);
    }
}
