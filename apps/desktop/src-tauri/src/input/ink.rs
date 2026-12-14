//! Circle-to-Ask screen ink capture, bounding-box expansion, and luminous ink PNG cropper.

use crate::types::{AreaCropContext, RectPx};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba};
use std::io::Cursor;

const MIN_STROKE_STRIDE_SQ: i64 = 16; // >= 4px movement
const MIN_REGION_PX: i32 = 24;
const CROP_MARGIN_PX: i32 = 48;

#[derive(Debug, Default, Clone)]
pub struct InkSession {
    points: Vec<(i32, i32)>,
}

impl InkSession {
    pub fn new() -> Self {
        Self { points: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> &[(i32, i32)] {
        &self.points
    }

    pub fn push_point(&mut self, x: i32, y: i32) -> bool {
        if let Some(&(lx, ly)) = self.points.last() {
            let dx = i64::from(x - lx);
            let dy = i64::from(y - ly);
            if dx * dx + dy * dy < MIN_STROKE_STRIDE_SQ {
                return false;
            }
        }
        self.points.push((x, y));
        true
    }

    pub fn bounding_box(&self) -> Option<RectPx> {
        if self.points.len() < 3 {
            return None;
        }
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for &(x, y) in &self.points {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let w = max_x - min_x;
        let h = max_y - min_y;
        if w < MIN_REGION_PX || h < MIN_REGION_PX {
            return None;
        }
        Some(RectPx {
            x: min_x,
            y: min_y,
            w,
            h,
        })
    }

    pub fn is_closed_loop(&self) -> bool {
        let Some(bbox) = self.bounding_box() else {
            return false;
        };
        if self.points.len() < 8 {
            return false;
        }
        let (sx, sy) = self.points[0];
        let (ex, ey) = self.points[self.points.len() - 1];
        let dist_sq = i64::from(ex - sx).pow(2) + i64::from(ey - sy).pow(2);
        let threshold = (bbox.w.max(bbox.h) as f64 * 0.4).max(64.0);
        (dist_sq as f64).sqrt() <= threshold
    }
}

fn blend_pixel(img: &mut image::RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x < 0 || y < 0 {
        return;
    }
    let ux = x as u32;
    let uy = y as u32;
    if ux < img.width() && uy < img.height() {
        img.put_pixel(ux, uy, color);
    }
}

fn draw_thick_line(
    img: &mut image::RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    color: Rgba<u8>,
) {
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let cx = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
        let cy = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius * radius {
                    blend_pixel(img, cx + dx, cy + dy, color);
                }
            }
        }
    }
}

/// Crops `screen_img` around `points` with a 48px margin, overlays a crisp cyan ink trail,
/// and encodes it as PNG base64 for VLM multimodal focus.
pub fn crop_and_draw_ink(
    screen_img: &DynamicImage,
    origin_x: i32,
    origin_y: i32,
    points: &[(i32, i32)],
) -> Option<AreaCropContext> {
    let mut session = InkSession::new();
    for &(x, y) in points {
        session.points.push((x, y));
    }
    let raw_bbox = session.bounding_box()?;

    let (img_w, img_h) = screen_img.dimensions();
    if img_w == 0 || img_h == 0 {
        return None;
    }

    let rel_x0 = (raw_bbox.x - origin_x - CROP_MARGIN_PX).clamp(0, img_w as i32 - 1);
    let rel_y0 = (raw_bbox.y - origin_y - CROP_MARGIN_PX).clamp(0, img_h as i32 - 1);
    let rel_x1 = (raw_bbox.x - origin_x + raw_bbox.w + CROP_MARGIN_PX).clamp(rel_x0 + 1, img_w as i32);
    let rel_y1 = (raw_bbox.y - origin_y + raw_bbox.h + CROP_MARGIN_PX).clamp(rel_y0 + 1, img_h as i32);

    let crop_w = (rel_x1 - rel_x0) as u32;
    let crop_h = (rel_y1 - rel_y0) as u32;
    if crop_w < MIN_REGION_PX as u32 || crop_h < MIN_REGION_PX as u32 {
        return None;
    }

    let mut cropped = screen_img
        .crop_imm(rel_x0 as u32, rel_y0 as u32, crop_w, crop_h)
        .to_rgba8();

    let ink_color = Rgba([56, 189, 248, 255]); // #38BDF8
    for win in points.windows(2) {
        let p0 = (win[0].0 - origin_x - rel_x0, win[0].1 - origin_y - rel_y0);
        let p1 = (win[1].0 - origin_x - rel_x0, win[1].1 - origin_y - rel_y0);
        draw_thick_line(&mut cropped, p0.0, p0.1, p1.0, p1.1, 2, ink_color);
    }

    let mut png_bytes = Vec::new();
    DynamicImage::ImageRgba8(cropped)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;

    let loop_kind = if session.is_closed_loop() {
        "circled region"
    } else {
        "highlighted region"
    };

    Some(AreaCropContext {
        rect_px: RectPx {
            x: origin_x + rel_x0,
            y: origin_y + rel_y0,
            w: crop_w as i32,
            h: crop_h as i32,
        },
        image_base64: BASE64.encode(&png_bytes),
        description: format!(
            "User-{} ({}x{} at {},{})",
            loop_kind,
            raw_bbox.w,
            raw_bbox.h,
            raw_bbox.x,
            raw_bbox.y
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_session_dedups_and_detects_bbox_and_loop() {
        let mut s = InkSession::new();
        assert!(s.push_point(100, 100));
        assert!(!s.push_point(101, 101)); // < 4px skipped
        for &(x, y) in &[
            (180, 100),
            (220, 140),
            (220, 210),
            (160, 220),
            (100, 200),
            (95, 140),
            (102, 106),
        ] {
            s.push_point(x, y);
        }
        let bbox = s.bounding_box().expect("valid bbox");
        assert!(bbox.w >= 100 && bbox.h >= 100);
        assert!(s.is_closed_loop());
    }

    #[test]
    fn crop_and_draw_ink_produces_valid_png_crop() {
        let img = DynamicImage::new_rgba8(640, 480);
        let pts = vec![(120, 120), (200, 120), (200, 200), (120, 200), (125, 125)];
        let ctx = crop_and_draw_ink(&img, 0, 0, &pts).expect("crop");
        assert!(ctx.rect_px.w > 80 && ctx.rect_px.h > 80);
        let decoded = BASE64.decode(&ctx.image_base64).expect("base64");
        assert!(decoded.starts_with(b"\x89PNG"));
    }
}
