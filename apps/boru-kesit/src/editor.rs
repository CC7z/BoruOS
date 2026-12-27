//! Non-destructive annotation editor, mosaic redaction, Cairo baking, Undo/Redo, and 15x15 canvas sampling.

use std::f64::consts::PI;

use gtk4::cairo;
use image::{imageops, Rgba, RgbaImage};

use crate::capture::ColorPickResult;
use crate::config::ColorSample;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Crop,
    Arrow,
    Rect,
    Line,
    Freehand,
    StepBadge,
    Text,
    Blur,
    Eyedropper,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl StrokeColor {
    pub const fn from_hex_rgb(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f64 / 255.0,
            g: g as f64 / 255.0,
            b: b as f64 / 255.0,
        }
    }
}

pub const PRESET_COLORS: [(&str, StrokeColor); 6] = [
    ("#C84B31", StrokeColor::from_hex_rgb(0xC8, 0x4B, 0x31)),
    ("#D49B35", StrokeColor::from_hex_rgb(0xD4, 0x9B, 0x35)),
    ("#5E8B7E", StrokeColor::from_hex_rgb(0x5E, 0x8B, 0x7E)),
    ("#35536B", StrokeColor::from_hex_rgb(0x35, 0x53, 0x6B)),
    ("#2B3033", StrokeColor::from_hex_rgb(0x2B, 0x30, 0x33)),
    ("#FAF4EC", StrokeColor::from_hex_rgb(0xFA, 0xF4, 0xEC)),
];

#[derive(Clone, Debug)]
pub enum Annotation {
    Arrow {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: StrokeColor,
        width: f64,
    },
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: StrokeColor,
        width: f64,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: StrokeColor,
        width: f64,
    },
    Freehand {
        points: Vec<(f64, f64)>,
        color: StrokeColor,
        width: f64,
    },
    StepBadge {
        x: f64,
        y: f64,
        number: u32,
        color: StrokeColor,
        radius: f64,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        color: StrokeColor,
        font_size: f64,
    },
    Blur {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        block_size: u32,
    },
}

const MAX_UNDO: usize = 40;

#[derive(Clone, Debug)]
pub struct EditorDoc {
    pub base: RgbaImage,
    pub annotations: Vec<Annotation>,
    undo_stack: Vec<(RgbaImage, Vec<Annotation>)>,
    redo_stack: Vec<(RgbaImage, Vec<Annotation>)>,
}

impl EditorDoc {
    pub fn new(base: RgbaImage) -> Self {
        Self {
            base,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    fn snapshot(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.base.clone(), self.annotations.clone()));
        self.redo_stack.clear();
    }

    pub fn next_step_number(&self) -> u32 {
        self.annotations
            .iter()
            .filter_map(|a| match a {
                Annotation::StepBadge { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn push_annotation(&mut self, ann: Annotation) {
        self.snapshot();
        self.annotations.push(ann);
    }

    pub fn apply_crop(&mut self, x: f64, y: f64, w: f64, h: f64) -> Result<(), String> {
        let bw = self.base.width() as f64;
        let bh = self.base.height() as f64;
        let cx = x.min(x + w).clamp(0.0, bw);
        let cy = y.min(y + h).clamp(0.0, bh);
        let cw = w.abs().clamp(1.0, bw - cx);
        let ch = h.abs().clamp(1.0, bh - cy);
        if cw < 4.0 || ch < 4.0 {
            return Err("Kırpma alanı çok küçük.".into());
        }
        self.snapshot();
        let cropped = imageops::crop_imm(
            &self.base,
            cx.floor() as u32,
            cy.floor() as u32,
            cw.round() as u32,
            ch.round() as u32,
        )
        .to_image();
        self.base = cropped;
        // Shift existing annotations into cropped coordinate space
        for ann in &mut self.annotations {
            match ann {
                Annotation::Arrow { x1, y1, x2, y2, .. }
                | Annotation::Line { x1, y1, x2, y2, .. } => {
                    *x1 -= cx;
                    *y1 -= cy;
                    *x2 -= cx;
                    *y2 -= cy;
                }
                Annotation::Rect { x, y, .. } | Annotation::Blur { x, y, .. } => {
                    *x -= cx;
                    *y -= cy;
                }
                Annotation::Freehand { points, .. } => {
                    for (px, py) in points.iter_mut() {
                        *px -= cx;
                        *py -= cy;
                    }
                }
                Annotation::StepBadge { x, y, .. } | Annotation::Text { x, y, .. } => {
                    *x -= cx;
                    *y -= cy;
                }
            }
        }
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some((prev_base, prev_anns)) = self.undo_stack.pop() else {
            return false;
        };
        let cur = (
            std::mem::replace(&mut self.base, prev_base),
            std::mem::replace(&mut self.annotations, prev_anns),
        );
        self.redo_stack.push(cur);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((next_base, next_anns)) = self.redo_stack.pop() else {
            return false;
        };
        let cur = (
            std::mem::replace(&mut self.base, next_base),
            std::mem::replace(&mut self.annotations, next_anns),
        );
        self.undo_stack.push(cur);
        true
    }

    pub fn clear_annotations(&mut self) {
        if self.annotations.is_empty() {
            return;
        }
        self.snapshot();
        self.annotations.clear();
    }

    pub fn sample_patch_at(&self, px: i32, py: i32) -> Option<ColorPickResult> {
        let w = self.base.width() as i32;
        let h = self.base.height() as i32;
        if px < 0 || py < 0 || px >= w || py >= h {
            return None;
        }
        let baked = bake_image(self).unwrap_or_else(|_| self.base.clone());
        let center = baked.get_pixel(px as u32, py as u32);
        let sample = ColorSample::from_rgb(center[0], center[1], center[2]);
        let mut patch = RgbaImage::new(15, 15);
        for dy in -7..=7 {
            for dx in -7..=7 {
                let sx = (px + dx).clamp(0, w - 1) as u32;
                let sy = (py + dy).clamp(0, h - 1) as u32;
                patch.put_pixel((dx + 7) as u32, (dy + 7) as u32, *baked.get_pixel(sx, sy));
            }
        }
        Some(ColorPickResult {
            sample,
            patch: Some(patch),
        })
    }
}

/// Irreversible block-average mosaic redaction directly on RGBA pixels.
pub fn apply_mosaic_blur(
    img: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    block_size: u32,
) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let x0 = x.min(x + w).clamp(0, iw);
    let y0 = y.min(y + h).clamp(0, ih);
    let x1 = x.max(x + w).clamp(0, iw);
    let y1 = y.max(y + h).clamp(0, ih);
    let blk = block_size.max(4) as i32;

    let mut by = y0;
    while by < y1 {
        let bh_end = (by + blk).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let bw_end = (bx + blk).min(x1);
            let mut sr = 0u64;
            let mut sg = 0u64;
            let mut sb = 0u64;
            let mut count = 0u64;
            for py in by..bh_end {
                for px in bx..bw_end {
                    let p = img.get_pixel(px as u32, py as u32);
                    sr += p[0] as u64;
                    sg += p[1] as u64;
                    sb += p[2] as u64;
                    count += 1;
                }
            }
            if let (Some(r), Some(g), Some(b)) = (
                sr.checked_div(count),
                sg.checked_div(count),
                sb.checked_div(count),
            ) {
                let avg = Rgba([r as u8, g as u8, b as u8, 255]);
                for py in by..bh_end {
                    for px in bx..bw_end {
                        img.put_pixel(px as u32, py as u32, avg);
                    }
                }
            }
            bx += blk;
        }
        by += blk;
    }
}

pub fn draw_annotations_cairo(
    cr: &cairo::Context,
    annotations: &[Annotation],
    scale: f64,
    ox: f64,
    oy: f64,
) {
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    for ann in annotations {
        match ann {
            Annotation::Blur { .. } => {
                // Mosaic blur is rendered on the pixel buffer directly before Cairo overlay
            }
            Annotation::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                width,
            } => {
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.set_line_width((*width * scale).max(1.5));
                cr.move_to(ox + *x1 * scale, oy + *y1 * scale);
                cr.line_to(ox + *x2 * scale, oy + *y2 * scale);
                let _ = cr.stroke();
            }
            Annotation::Rect {
                x,
                y,
                w,
                h,
                color,
                width,
            } => {
                let rx = ox + x.min(x + w) * scale;
                let ry = oy + y.min(y + h) * scale;
                let rw = w.abs() * scale;
                let rh = h.abs() * scale;
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.set_line_width((*width * scale).max(1.5));
                cr.rectangle(rx, ry, rw, rh);
                let _ = cr.stroke();
            }
            Annotation::Arrow {
                x1,
                y1,
                x2,
                y2,
                color,
                width,
            } => {
                let sx1 = ox + *x1 * scale;
                let sy1 = oy + *y1 * scale;
                let sx2 = ox + *x2 * scale;
                let sy2 = oy + *y2 * scale;
                let lw = (*width * scale).max(2.0);
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.set_line_width(lw);
                cr.move_to(sx1, sy1);
                cr.line_to(sx2, sy2);
                let _ = cr.stroke();

                let angle = (sy2 - sy1).atan2(sx2 - sx1);
                let head = (lw * 3.8).max(10.0);
                let a1 = angle + PI * 0.82;
                let a2 = angle - PI * 0.82;
                cr.move_to(sx2, sy2);
                cr.line_to(sx2 + head * a1.cos(), sy2 + head * a1.sin());
                cr.line_to(sx2 + head * a2.cos(), sy2 + head * a2.sin());
                cr.close_path();
                let _ = cr.fill();
            }
            Annotation::Freehand {
                points,
                color,
                width,
            } => {
                if points.len() < 2 {
                    continue;
                }
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.set_line_width((*width * scale).max(1.5));
                cr.move_to(ox + points[0].0 * scale, oy + points[0].1 * scale);
                for (px, py) in &points[1..] {
                    cr.line_to(ox + *px * scale, oy + *py * scale);
                }
                let _ = cr.stroke();
            }
            Annotation::StepBadge {
                x,
                y,
                number,
                color,
                radius,
            } => {
                let cx = ox + *x * scale;
                let cy = oy + *y * scale;
                let r = (*radius * scale).max(10.0);
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                let _ = cr.fill();

                let luma = 0.299 * color.r + 0.587 * color.g + 0.114 * color.b;
                if luma > 0.6 {
                    cr.set_source_rgb(0.169, 0.188, 0.200);
                } else {
                    cr.set_source_rgb(0.980, 0.957, 0.925);
                }
                cr.select_font_face("JetBrains Mono", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size((r * 1.15).max(9.0));
                let txt = number.to_string();
                if let Ok(ext) = cr.text_extents(&txt) {
                    cr.move_to(
                        cx - ext.width() / 2.0 - ext.x_bearing(),
                        cy - ext.height() / 2.0 - ext.y_bearing(),
                    );
                    let _ = cr.show_text(&txt);
                }
            }
            Annotation::Text {
                x,
                y,
                text,
                color,
                font_size,
            } => {
                let tx = ox + *x * scale;
                let ty = oy + *y * scale;
                let fs = (*font_size * scale).max(10.0);
                cr.select_font_face("IBM Plex Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size(fs);
                if let Ok(ext) = cr.text_extents(text) {
                    let pad = (fs * 0.35).max(4.0);
                    let luma = 0.299 * color.r + 0.587 * color.g + 0.114 * color.b;
                    if luma > 0.6 {
                        cr.set_source_rgba(0.169, 0.188, 0.200, 0.88);
                    } else {
                        cr.set_source_rgba(0.980, 0.957, 0.925, 0.90);
                    }
                    cr.rectangle(
                        tx - pad,
                        ty - ext.height() - pad,
                        ext.width() + pad * 2.0,
                        ext.height() + pad * 2.0,
                    );
                    let _ = cr.fill();
                }
                cr.set_source_rgb(color.r, color.g, color.b);
                cr.move_to(tx, ty);
                let _ = cr.show_text(text);
            }
        }
    }
}

pub fn rgba_to_cairo_argb32(img: &RgbaImage) -> Vec<u8> {
    let mut bgra = Vec::with_capacity((img.width() * img.height() * 4) as usize);
    for px in img.pixels() {
        let a = px[3] as u32;
        let r = ((px[0] as u32 * a + 127) / 255) as u8;
        let g = ((px[1] as u32 * a + 127) / 255) as u8;
        let b = ((px[2] as u32 * a + 127) / 255) as u8;
        // Little-endian ARGB32 byte order is B, G, R, A
        bgra.push(b);
        bgra.push(g);
        bgra.push(r);
        bgra.push(a as u8);
    }
    bgra
}

pub fn cairo_argb32_to_rgba(bgra: &[u8], width: u32, height: u32) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let mut i = 0usize;
    for py in 0..height {
        for px in 0..width {
            let b = bgra[i] as u32;
            let g = bgra[i + 1] as u32;
            let r = bgra[i + 2] as u32;
            let a = bgra[i + 3] as u32;
            let (ur, ug, ub) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (r as u8, g as u8, b as u8)
            } else {
                (
                    ((r * 255) / a).min(255) as u8,
                    ((g * 255) / a).min(255) as u8,
                    ((b * 255) / a).min(255) as u8,
                )
            };
            img.put_pixel(px, py, Rgba([ur, ug, ub, a as u8]));
            i += 4;
        }
    }
    img
}

pub fn bake_image(doc: &EditorDoc) -> Result<RgbaImage, String> {
    let mut base = doc.base.clone();
    for ann in &doc.annotations {
        if let Annotation::Blur {
            x,
            y,
            w,
            h,
            block_size,
        } = ann
        {
            apply_mosaic_blur(
                &mut base,
                *x as i32,
                *y as i32,
                *w as i32,
                *h as i32,
                *block_size,
            );
        }
    }

    let w = base.width() as i32;
    let h = base.height() as i32;
    let stride = w * 4;
    let data = rgba_to_cairo_argb32(&base);
    let surface = cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, w, h, stride)
        .map_err(|e| format!("Cairo yüzeyi oluşturulamadı: {e}"))?;
    {
        let cr = cairo::Context::new(&surface)
            .map_err(|e| format!("Cairo bağlamı oluşturulamadı: {e}"))?;
        draw_annotations_cairo(&cr, &doc.annotations, 1.0, 0.0, 0.0);
    }
    let out_bytes = surface
        .take_data()
        .map_err(|e| format!("Cairo verisi alınamadı: {e}"))?;
    Ok(cairo_argb32_to_rgba(&out_bytes, base.width(), base.height()))
}
