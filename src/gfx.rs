use crate::theme::{self, Rgba, SCREEN_H, SCREEN_W};
use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;
use std::path::Path;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

static FONT_SANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/sans-regular.ttf");
static FONT_SANS_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/sans-semibold.ttf");
static FONT_DISPLAY_BOLD: &[u8] = include_bytes!("../assets/fonts/display-bold.ttf");
static FONT_MONO_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/mono-semibold.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    Regular,
    SemiBold,
    Display,
    Mono,
}

struct CachedGlyph {
    metrics: Metrics,
    bitmap: Vec<u8>,
}

pub struct Canvas {
    pub pixmap: Pixmap,
    fonts: [Font; 4],
    glyphs: HashMap<(FontKind, u16, char), CachedGlyph>,
    clip: Option<(i32, i32, i32, i32)>,
}

impl Canvas {
    pub fn new() -> Self {
        let settings = FontSettings {
            scale: 40.0,
            ..FontSettings::default()
        };
        let fonts = [
            Font::from_bytes(FONT_SANS_REGULAR, settings).expect("regular font"),
            Font::from_bytes(FONT_SANS_SEMIBOLD, settings).expect("semibold font"),
            Font::from_bytes(FONT_DISPLAY_BOLD, settings).expect("display font"),
            Font::from_bytes(FONT_MONO_SEMIBOLD, settings).expect("mono font"),
        ];
        Self {
            pixmap: Pixmap::new(SCREEN_W, SCREEN_H).expect("640x480 pixmap"),
            fonts,
            glyphs: HashMap::with_capacity(1024),
            clip: None,
        }
    }

    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip = Some((
            x.max(0),
            y.max(0),
            (x + w).min(SCREEN_W as i32),
            (y + h).min(SCREEN_H as i32),
        ));
    }

    pub fn clear_clip(&mut self) {
        self.clip = None;
    }

    fn font(&self, kind: FontKind) -> &Font {
        match kind {
            FontKind::Regular => &self.fonts[0],
            FontKind::SemiBold => &self.fonts[1],
            FontKind::Display => &self.fonts[2],
            FontKind::Mono => &self.fonts[3],
        }
    }

    fn glyph(&mut self, kind: FontKind, size_px: f32, ch: char) -> &CachedGlyph {
        let key_size = (size_px * 2.0).round() as u16;
        let key = (kind, key_size, ch);
        if !self.glyphs.contains_key(&key) {
            let (metrics, bitmap) = self.font(kind).rasterize(ch, size_px);
            self.glyphs.insert(key, CachedGlyph { metrics, bitmap });
        }
        self.glyphs.get(&key).unwrap()
    }

    pub fn clear(&mut self, c: Rgba) {
        self.pixmap.fill(c.to_skia());
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        if w <= 0.0 || h <= 0.0 || c.a == 0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(c.to_skia());
        paint.anti_alias = true;
        self.pixmap
            .fill_rect(rect, &paint, Transform::identity(), None);
    }

    pub fn fill_gradient_v(&mut self, x: f32, y: f32, w: f32, h: f32, top: Rgba, bottom: Rgba) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let Some(shader) = LinearGradient::new(
            Point::from_xy(x, y),
            Point::from_xy(x, y + h),
            vec![
                GradientStop::new(0.0, top.to_skia()),
                GradientStop::new(1.0, bottom.to_skia()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        self.pixmap
            .fill_rect(rect, &paint, Transform::identity(), None);
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        if w <= 0.0 || h <= 0.0 || c.a == 0 {
            return;
        }
        let Some(path) = rounded_rect_path(x, y, w, h, r) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(c.to_skia());
        paint.anti_alias = true;
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fill_round_gradient_v(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        top: Rgba,
        bottom: Rgba,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(path) = rounded_rect_path(x, y, w, h, r) else {
            return;
        };
        let Some(shader) = LinearGradient::new(
            Point::from_xy(x, y),
            Point::from_xy(x, y + h),
            vec![
                GradientStop::new(0.0, top.to_skia()),
                GradientStop::new(1.0, bottom.to_skia()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        stroke_w: f32,
        c: Rgba,
    ) {
        if w <= 0.0 || h <= 0.0 || c.a == 0 {
            return;
        }
        let Some(path) = rounded_rect_path(x, y, w, h, r) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(c.to_skia());
        paint.anti_alias = true;
        let stroke = Stroke {
            width: stroke_w,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        if r <= 0.0 || c.a == 0 {
            return;
        }
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            let mut paint = Paint::default();
            paint.set_color(c.to_skia());
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    /// Fast, crisp rounded-corner pixmap blitter with optional scaling & clip rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_pixmap_rounded(
        &mut self,
        src: &Pixmap,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        radius: f32,
        alpha: f32,
    ) {
        if dw <= 0 || dh <= 0 || alpha <= 0.0 {
            return;
        }
        let (clip_x0, clip_y0, clip_x1, clip_y1) =
            self.clip
                .unwrap_or((0, 0, SCREEN_W as i32, SCREEN_H as i32));
        let x0 = dx.max(clip_x0);
        let y0 = dy.max(clip_y0);
        let x1 = (dx + dw).min(clip_x1);
        let y1 = (dy + dh).min(clip_y1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let sw = src.width() as i32;
        let sh = src.height() as i32;
        let sdata = src.data();
        let ddata = self.pixmap.data_mut();
        let r = radius.min(dw as f32 * 0.5).min(dh as f32 * 0.5);
        let alpha_u = (alpha.clamp(0.0, 1.0) * 255.0) as u32;

        for y in y0..y1 {
            let ly = (y - dy) as f32 + 0.5;
            let sy = (((y - dy) as i64 * sh as i64) / dh as i64).clamp(0, (sh - 1) as i64) as usize;
            let dst_row = y as usize * SCREEN_W as usize;
            let src_row = sy * sw as usize;

            for x in x0..x1 {
                let lx = (x - dx) as f32 + 0.5;
                let cov = corner_coverage(lx, ly, dw as f32, dh as f32, r);
                if cov <= 0.004 {
                    continue;
                }
                let sx =
                    (((x - dx) as i64 * sw as i64) / dw as i64).clamp(0, (sw - 1) as i64) as usize;
                let si = (src_row + sx) * 4;
                let di = (dst_row + x as usize) * 4;

                let sr = sdata[si] as u32;
                let sg = sdata[si + 1] as u32;
                let sb = sdata[si + 2] as u32;
                let sa = sdata[si + 3] as u32;

                let eff_a = ((sa * alpha_u * (cov * 255.0) as u32) / (255 * 255)).min(255);
                if eff_a == 255 {
                    ddata[di] = sr as u8;
                    ddata[di + 1] = sg as u8;
                    ddata[di + 2] = sb as u8;
                    ddata[di + 3] = 255;
                } else if eff_a > 0 {
                    let inv = 255 - eff_a;
                    // Source is premultiplied; rescale by eff_a/sa when sa > 0
                    let scale = (eff_a * 255).checked_div(sa).unwrap_or(0);
                    let pr = (sr * scale) / 255;
                    let pg = (sg * scale) / 255;
                    let pb = (sb * scale) / 255;
                    ddata[di] = (pr + (ddata[di] as u32 * inv) / 255).min(255) as u8;
                    ddata[di + 1] = (pg + (ddata[di + 1] as u32 * inv) / 255).min(255) as u8;
                    ddata[di + 2] = (pb + (ddata[di + 2] as u32 * inv) / 255).min(255) as u8;
                    ddata[di + 3] = 255;
                }
            }
        }
    }

    /// Draws an atmospheric cover backdrop stretched with smooth bilinear sampling across a region.
    pub fn draw_backdrop(&mut self, src: &Pixmap, dx: i32, dy: i32, dw: i32, dh: i32, alpha: f32) {
        let x0 = dx.max(0);
        let y0 = dy.max(0);
        let x1 = (dx + dw).min(SCREEN_W as i32);
        let y1 = (dy + dh).min(SCREEN_H as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let sw = src.width() as usize;
        let sh = src.height() as usize;
        let sdata = src.data();
        let ddata = self.pixmap.data_mut();
        let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
        let inv = 255 - a;

        for y in y0..y1 {
            let fy = ((y - dy) as f32 / dh as f32) * (sh - 1) as f32;
            let sy0 = (fy as usize).min(sh - 1);
            let sy1 = (sy0 + 1).min(sh - 1);
            let wy = ((fy - sy0 as f32) * 256.0) as u32;
            let iwy = 256 - wy;
            let drow = y as usize * SCREEN_W as usize;

            for x in x0..x1 {
                let fx = ((x - dx) as f32 / dw as f32) * (sw - 1) as f32;
                let sx0 = (fx as usize).min(sw - 1);
                let sx1 = (sx0 + 1).min(sw - 1);
                let wx = ((fx - sx0 as f32) * 256.0) as u32;
                let iwx = 256 - wx;

                let i00 = (sy0 * sw + sx0) * 4;
                let i10 = (sy0 * sw + sx1) * 4;
                let i01 = (sy1 * sw + sx0) * 4;
                let i11 = (sy1 * sw + sx1) * 4;

                let di = (drow + x as usize) * 4;
                for c in 0..3 {
                    let top = sdata[i00 + c] as u32 * iwx + sdata[i10 + c] as u32 * wx;
                    let bot = sdata[i01 + c] as u32 * iwx + sdata[i11 + c] as u32 * wx;
                    let s = (top * iwy + bot * wy) >> 16;
                    ddata[di + c] = ((s * a + ddata[di + c] as u32 * inv) / 255).min(255) as u8;
                }
                ddata[di + 3] = 255;
            }
        }
    }

    pub fn measure_text(&mut self, kind: FontKind, size: f32, text: &str) -> f32 {
        let mut w = 0.0f32;
        for ch in text.chars() {
            let g = self.glyph(kind, size, ch);
            w += g.metrics.advance_width;
        }
        w
    }

    /// Draws single-line text where `y` is the TOP of the text box (approximate ascent baseline = y + size * 0.82).
    pub fn draw_text(
        &mut self,
        kind: FontKind,
        size: f32,
        x: f32,
        y: f32,
        text: &str,
        color: Rgba,
    ) -> f32 {
        if text.is_empty() || color.a == 0 {
            return 0.0;
        }
        let baseline = y + size * 0.84;
        let (clip_x0, clip_y0, clip_x1, clip_y1) =
            self.clip
                .unwrap_or((0, 0, SCREEN_W as i32, SCREEN_H as i32));

        let mut cursor_x = x;
        for ch in text.chars() {
            let key_size = (size * 2.0).round() as u16;
            let key = (kind, key_size, ch);
            if !self.glyphs.contains_key(&key) {
                let (metrics, bitmap) = self.font(kind).rasterize(ch, size);
                self.glyphs.insert(key, CachedGlyph { metrics, bitmap });
            }
            let glyph = self.glyphs.get(&key).unwrap();
            let m = glyph.metrics;
            let gx = cursor_x.round() as i32 + m.xmin;
            let gy = baseline.round() as i32 - m.ymin - m.height as i32;

            if m.width > 0 && m.height > 0 {
                let ddata = self.pixmap.data_mut();
                let bmp = &glyph.bitmap;
                let ca = color.a as u32;
                let cr = color.r as u32;
                let cg = color.g as u32;
                let cb = color.b as u32;

                for row in 0..m.height {
                    let py = gy + row as i32;
                    if py < clip_y0 || py >= clip_y1 {
                        continue;
                    }
                    let drow = py as usize * SCREEN_W as usize;
                    let srow = row * m.width;
                    for col in 0..m.width {
                        let px = gx + col as i32;
                        if px < clip_x0 || px >= clip_x1 {
                            continue;
                        }
                        let cov = bmp[srow + col] as u32;
                        if cov == 0 {
                            continue;
                        }
                        let a = (cov * ca) / 255;
                        let inv = 255 - a;
                        let di = (drow + px as usize) * 4;
                        ddata[di] = ((cr * a + ddata[di] as u32 * inv) / 255).min(255) as u8;
                        ddata[di + 1] =
                            ((cg * a + ddata[di + 1] as u32 * inv) / 255).min(255) as u8;
                        ddata[di + 2] =
                            ((cb * a + ddata[di + 2] as u32 * inv) / 255).min(255) as u8;
                        ddata[di + 3] = 255;
                    }
                }
            }
            cursor_x += m.advance_width;
        }
        cursor_x - x
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_ellipsis(
        &mut self,
        kind: FontKind,
        size: f32,
        x: f32,
        y: f32,
        max_w: f32,
        text: &str,
        color: Rgba,
    ) -> f32 {
        if self.measure_text(kind, size, text) <= max_w {
            return self.draw_text(kind, size, x, y, text, color);
        }
        let ell = "...";
        let ell_w = self.measure_text(kind, size, ell);
        let mut out = String::new();
        let mut cur = 0.0f32;
        for ch in text.chars() {
            let cw = self.glyph(kind, size, ch).metrics.advance_width;
            if cur + cw + ell_w > max_w {
                break;
            }
            out.push(ch);
            cur += cw;
        }
        out.push_str(ell);
        self.draw_text(kind, size, x, y, &out, color)
    }

    pub fn draw_text_centered(
        &mut self,
        kind: FontKind,
        size: f32,
        cx: f32,
        y: f32,
        text: &str,
        color: Rgba,
    ) {
        let w = self.measure_text(kind, size, text);
        self.draw_text(kind, size, cx - w * 0.5, y, text, color);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_wrapped(
        &mut self,
        kind: FontKind,
        size: f32,
        x: f32,
        y: f32,
        max_w: f32,
        max_lines: usize,
        line_h: f32,
        text: &str,
        color: Rgba,
    ) -> usize {
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if self.measure_text(kind, size, &candidate) <= max_w {
                current = candidate;
            } else {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                    if lines.len() == max_lines {
                        break;
                    }
                }
                current = word.to_string();
            }
        }
        if lines.len() < max_lines && !current.is_empty() {
            lines.push(current);
        }
        let truncated = lines.len() == max_lines
            && text.split_whitespace().count()
                > lines
                    .iter()
                    .map(|l| l.split_whitespace().count())
                    .sum::<usize>();
        for (i, line) in lines.iter().enumerate() {
            let ly = y + i as f32 * line_h;
            if i + 1 == max_lines && truncated {
                self.draw_text_ellipsis(kind, size, x, ly, max_w, &format!("{line}..."), color);
            } else {
                self.draw_text_ellipsis(kind, size, x, ly, max_w, line, color);
            }
        }
        lines.len()
    }

    /// Draws a rounded pill badge and returns its rendered width.
    pub fn draw_pill(&mut self, x: f32, y: f32, text: &str, bg: Rgba, fg: Rgba, size: f32) -> f32 {
        let tw = self.measure_text(FontKind::SemiBold, size, text);
        let pad_x = 7.0;
        let h = (size + 7.0).round();
        let w = (tw + pad_x * 2.0).round();
        self.fill_round_rect(x, y, w, h, h * 0.5, bg);
        self.draw_text(
            FontKind::SemiBold,
            size,
            x + pad_x,
            y + (h - size) * 0.45,
            text,
            fg,
        );
        w
    }

    /// Draws a handheld button cap legend (e.g. `(A) Open`, `[L1] Tab`) and returns total width.
    pub fn draw_button_hint(&mut self, x: f32, y: f32, cap: &str, label: &str) -> f32 {
        let cap_size = 11.5;
        let cap_w = (self.measure_text(FontKind::Mono, cap_size, cap) + 10.0).max(20.0);
        let cap_h = 19.5;
        let cap_bg = match cap {
            "A" => theme::ACCENT,
            "B" => theme::SURFACE_3,
            "X" => Rgba::rgb(62, 134, 214),
            "Y" => Rgba::rgb(52, 168, 118),
            _ => theme::SURFACE_2,
        };
        let cap_fg = match cap {
            "A" | "X" | "Y" => Rgba::rgb(255, 255, 255),
            _ => theme::TEXT,
        };
        let r = if cap.len() == 1 { cap_h * 0.5 } else { 5.5 };
        self.fill_round_rect(x, y, cap_w, cap_h, r, cap_bg);
        self.stroke_round_rect(x, y, cap_w, cap_h, r, 1.0, Rgba::rgba(255, 255, 255, 42));
        self.draw_text_centered(
            FontKind::Mono,
            cap_size,
            x + cap_w * 0.5,
            y + 3.0,
            cap,
            cap_fg,
        );
        let lw = self.draw_text(
            FontKind::SemiBold,
            12.5,
            x + cap_w + 5.5,
            y + 2.5,
            label,
            theme::TEXT,
        );
        cap_w + 5.5 + lw
    }

    /// Converts premultiplied RGBA pixmap into SDL2 ARGB8888 (little-endian BGRA) bytes.
    pub fn copy_to_argb8888(&self, dst: &mut [u8]) {
        let src = self.pixmap.data();
        for (s, d) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        {
            d[0] = s[2]; // B
            d[1] = s[1]; // G
            d[2] = s[0]; // R
            d[3] = 255; // A
        }
    }

    pub fn save_png(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        self.pixmap.save_png(path)?;
        Ok(())
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.01 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let k = 0.5522848 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn corner_coverage(lx: f32, ly: f32, w: f32, h: f32, r: f32) -> f32 {
    if r <= 0.5 {
        return 1.0;
    }
    let cx = if lx < r {
        r
    } else if lx > w - r {
        w - r
    } else {
        return 1.0;
    };
    let cy = if ly < r {
        r
    } else if ly > h - r {
        h - r
    } else {
        return 1.0;
    };
    let dx = lx - cx;
    let dy = ly - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    (r - dist + 0.5).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_glow_frame(
    canvas: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: Rgba,
    pulse: f32,
) {
    let glow_a = (46.0 + 28.0 * pulse) as u8;
    canvas.stroke_round_rect(
        x - 2.0,
        y - 2.0,
        w + 4.0,
        h + 4.0,
        r + 2.0,
        3.5,
        color.with_alpha(glow_a),
    );
    canvas.stroke_round_rect(x - 0.5, y - 0.5, w + 1.0, h + 1.0, r + 0.5, 2.0, color);
}

#[allow(dead_code)]
pub fn color_from_rgb(rgb: [u8; 3]) -> Color {
    Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255)
}
