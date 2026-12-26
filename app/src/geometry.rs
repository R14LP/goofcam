//! Small 2D helpers shared by tracking and rendering. All coordinates are
//! source-image pixels with y pointing down unless noted otherwise.

/// A rotated square-or-rectangular region of the source image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roi {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// Radians, clockwise on screen.
    pub rot: f32,
}

impl Roi {
    /// Maps a crop position in `0..1` to source pixels.
    pub fn to_source(&self, u: f32, v: f32) -> (f32, f32) {
        let (s, c) = self.rot.sin_cos();
        let (x, y) = ((u - 0.5) * self.w, (v - 0.5) * self.h);
        (self.cx + x * c - y * s, self.cy + x * s + y * c)
    }

    /// Affine rows `[a b c]` with `source_uv = a*u + b*v + c`, for shaders.
    pub fn uv_rows(&self, src_w: f32, src_h: f32) -> [[f32; 4]; 2] {
        let (s, c) = self.rot.sin_cos();
        let (ox, oy) = self.to_source(0.0, 0.0);
        [
            [self.w * c / src_w, -self.h * s / src_w, ox / src_w, 0.0],
            [self.w * s / src_h, self.h * c / src_h, oy / src_h, 0.0],
        ]
    }

    /// The largest centred region of `src` with the aspect ratio of `dst`.
    pub fn cover(src: (f32, f32), dst: (f32, f32)) -> Self {
        let scale = (src.0 / dst.0).min(src.1 / dst.1);
        Self { cx: src.0 / 2.0, cy: src.1 / 2.0, w: dst.0 * scale, h: dst.1 * scale, rot: 0.0 }
    }

    /// Smallest square containing the whole image (letterbox).
    pub fn letterbox(w: f32, h: f32) -> Self {
        let side = w.max(h);
        Self { cx: w / 2.0, cy: h / 2.0, w: side, h: side, rot: 0.0 }
    }
}

/// Intersection over union of two regions, ignoring rotation.
pub fn iou(a: &Roi, b: &Roi) -> f32 {
    let overlap = |ac: f32, al: f32, bc: f32, bl: f32| ((ac + al / 2.0).min(bc + bl / 2.0) - (ac - al / 2.0).max(bc - bl / 2.0)).max(0.0);
    let inter = overlap(a.cx, a.w, b.cx, b.w) * overlap(a.cy, a.h, b.cy, b.h);
    let union = a.w * a.h + b.w * b.h - inter;
    if union > 0.0 { inter / union } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_rows_match_to_source() {
        let roi = Roi { cx: 300.0, cy: 200.0, w: 120.0, h: 80.0, rot: 0.4 };
        let rows = roi.uv_rows(640.0, 480.0);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.3, 0.9)] {
            let (x, y) = roi.to_source(u, v);
            let at = |r: [f32; 4]| r[0] * u + r[1] * v + r[2];
            assert!((at(rows[0]) * 640.0 - x).abs() < 1e-2);
            assert!((at(rows[1]) * 480.0 - y).abs() < 1e-2);
        }
    }

    #[test]
    fn cover_keeps_aspect() {
        let roi = Roi::cover((640.0, 480.0), (1280.0, 720.0));
        assert_eq!((roi.w, roi.h), (640.0, 360.0));
    }

    #[test]
    fn iou_bounds() {
        let a = Roi { cx: 10.0, cy: 10.0, w: 10.0, h: 10.0, rot: 0.0 };
        assert_eq!(iou(&a, &a), 1.0);
        assert_eq!(iou(&a, &Roi { cx: 50.0, ..a }), 0.0);
    }
}
