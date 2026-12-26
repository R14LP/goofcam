//! Brush strokes on a face texture.

use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, Debug)]
pub struct Brush {
    pub color: [f32; 3],
    /// Diameter as a share of the texture's width.
    pub size: f32,
    /// 0 is soft, 1 has a sharp edge.
    pub hard: f32,
    pub opacity: f32,
    pub erase: bool,
    /// Paints the other half of the face too.
    pub mirror: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self { color: [0.9, 0.15, 0.2], size: 0.05, hard: 0.6, opacity: 1.0, erase: false, mirror: false }
    }
}

/// Paints a line between two texture places (0 to 1). `before` is the picture when the stroke began and
/// `cover` how much of the brush each pixel has had, so going over a place twice does not add up.
/// Returns the changed rectangle: left, top, right, bottom.
pub fn stroke(picture: &mut RgbaImage, before: &RgbaImage, cover: &mut [f32], brush: &Brush, from: [f32; 2], to: [f32; 2]) -> Option<[u32; 4]> {
    let mut changed = line(picture, before, cover, brush, from, to);
    if brush.mirror {
        // The face texture is symmetric.
        let other = line(picture, before, cover, brush, [1.0 - from[0], from[1]], [1.0 - to[0], to[1]]);
        changed = match (changed, other) {
            (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]),
            (a, b) => a.or(b),
        };
    }
    changed
}

fn line(picture: &mut RgbaImage, before: &RgbaImage, cover: &mut [f32], brush: &Brush, from: [f32; 2], to: [f32; 2]) -> Option<[u32; 4]> {
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    let (a, b) = ([from[0] * w, from[1] * h], [to[0] * w, to[1] * h]);
    let radius = (brush.size * w / 2.0).max(0.75);
    let edge = |lo: f32, max: f32| lo.clamp(0.0, max) as u32;
    let (x0, y0) = (edge(a[0].min(b[0]) - radius - 1.0, w), edge(a[1].min(b[1]) - radius - 1.0, h));
    let (x1, y1) = (edge(a[0].max(b[0]) + radius + 2.0, w), edge(a[1].max(b[1]) + radius + 2.0, h));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let along = [b[0] - a[0], b[1] - a[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    let soft = (radius * (1.0 - brush.hard)).max(1.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = [x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]];
            let t = if length > 0.0 { ((p[0] * along[0] + p[1] * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
            let far = (p[0] - along[0] * t).hypot(p[1] - along[1] * t);
            let s = ((radius - far) / soft).clamp(0.0, 1.0);
            let strength = s * s * (3.0 - 2.0 * s) * brush.opacity;
            let seen = &mut cover[(y * picture.width() + x) as usize];
            if strength <= *seen {
                continue;
            }
            *seen = strength;
            let old = before.get_pixel(x, y).0.map(|v| f32::from(v) / 255.0);
            let new = if brush.erase {
                [old[0], old[1], old[2], old[3] * (1.0 - strength)]
            } else {
                let alpha = strength + old[3] * (1.0 - strength);
                let mix = |c: usize| (brush.color[c] * strength + old[c] * old[3] * (1.0 - strength)) / alpha.max(1e-6);
                [mix(0), mix(1), mix(2), alpha]
            };
            picture.put_pixel(x, y, Rgba(new.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8)));
        }
    }
    Some([x0, y0, x1, y1])
}
