//! Face tracking: a small detector finds new faces, then a landmark model
//! follows each face from its own previous position.

use std::f32::consts::PI;

use anyhow::Result;

use crate::geometry::{Roi, iou};
use crate::infer::Model;

pub const LANDMARKS: usize = 478;
pub const DETECT_SIZE: usize = 128;
pub const MESH_SIZE: usize = 256;
const ANCHORS: usize = 896;
const DETECT_THRESHOLD: f32 = 0.6;
const PRESENCE_THRESHOLD: f32 = 0.5;
/// While a face slot is free, look for new faces only every N frames.
const SEARCH_INTERVAL: u32 = 10;

/// Outer eye corners, which define the roll of the face.
const EYE_A: usize = 33;
const EYE_B: usize = 263;

/// Landmarks the expression model expects (from its model card).
#[rustfmt::skip]
const BLEND_POINTS: [usize; 146] = [
    0, 1, 4, 5, 6, 7, 8, 10, 13, 14, 17, 21, 33, 37, 39, 40, 46, 52, 53, 54, 55, 58, 61, 63, 65, 66, 67, 70, 78, 80,
    81, 82, 84, 87, 88, 91, 93, 95, 103, 105, 107, 109, 127, 132, 133, 136, 144, 145, 146, 148, 149, 150, 152, 153, 154, 155, 157,
    158, 159, 160, 161, 162, 163, 168, 172, 173, 176, 178, 181, 185, 191, 195, 197, 234, 246, 249, 251, 263, 267, 269, 270, 276, 282,
    283, 284, 285, 288, 291, 293, 295, 296, 297, 300, 308, 310, 311, 312, 314, 317, 318, 321, 323, 324, 332, 334, 336, 338, 356,
    361, 362, 365, 373, 374, 375, 377, 378, 379, 380, 381, 382, 384, 385, 386, 387, 388, 389, 390, 397, 398, 400, 402, 405,
    409, 415, 454, 466, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477,
];

/// Expression names in model output order (index 0 is the neutral score).
#[rustfmt::skip]
pub const EXPRESSIONS: [&str; 52] = [
    "_neutral", "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight", "cheekPuff",
    "cheekSquintLeft", "cheekSquintRight", "eyeBlinkLeft", "eyeBlinkRight", "eyeLookDownLeft", "eyeLookDownRight",
    "eyeLookInLeft", "eyeLookInRight", "eyeLookOutLeft", "eyeLookOutRight", "eyeLookUpLeft", "eyeLookUpRight",
    "eyeSquintLeft", "eyeSquintRight", "eyeWideLeft", "eyeWideRight", "jawForward", "jawLeft", "jawOpen", "jawRight",
    "mouthClose", "mouthDimpleLeft", "mouthDimpleRight", "mouthFrownLeft", "mouthFrownRight", "mouthFunnel", "mouthLeft",
    "mouthLowerDownLeft", "mouthLowerDownRight", "mouthPressLeft", "mouthPressRight", "mouthPucker", "mouthRight",
    "mouthRollLower", "mouthRollUpper", "mouthShrugLower", "mouthShrugUpper", "mouthSmileLeft", "mouthSmileRight",
    "mouthStretchLeft", "mouthStretchRight", "mouthUpperUpLeft", "mouthUpperUpRight", "noseSneerLeft", "noseSneerRight",
];

pub type Point = [f32; 3];

#[derive(Clone)]
pub struct Face {
    /// Smoothed landmarks in source pixels; z uses the same scale, negative towards the camera.
    pub points: Vec<Point>,
    /// All zero unless expressions were requested.
    pub expressions: [f32; 52],
    roi: Roi,
    filter: OneEuro,
}

impl Face {
    pub fn expression(&self, name: &str) -> f32 {
        EXPRESSIONS.iter().position(|n| *n == name).map_or(0.0, |i| self.expressions[i])
    }

    /// Cheek-to-cheek distance in 3D, so it barely changes when the head turns.
    pub fn width(&self) -> f32 {
        let (a, b) = (self.points[234], self.points[454]);
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }
}

pub struct Tracker {
    detector: Model,
    mesh: Model,
    blend: Model,
    anchors: Vec<(f32, f32)>,
    faces: Vec<Face>,
    max_faces: usize,
    since_search: u32,
    /// Which part of the picture to search next.
    region: usize,
    detect_input: Vec<f32>,
    mesh_input: Vec<f32>,
}

/// Supplies an RGBA crop of the current frame: `(region, size) -> size*size*4 bytes`.
pub trait Cropper {
    fn crop(&mut self, roi: &Roi, size: usize) -> Result<&[u8]>;
}

impl Tracker {
    pub fn new(max_faces: usize) -> Result<Self> {
        Ok(Self {
            detector: Model::load(include_bytes!("../../assets/models/face_detector.onnx"), &[1, DETECT_SIZE, DETECT_SIZE, 3], 1)?,
            mesh: Model::load(include_bytes!("../../assets/models/face_landmarks_detector.onnx"), &[1, MESH_SIZE, MESH_SIZE, 3], 2)?,
            blend: Model::load(include_bytes!("../../assets/models/face_blendshapes.onnx"), &[1, 146, 2], 1)?,
            anchors: anchors(),
            faces: Vec::new(),
            max_faces,
            since_search: SEARCH_INTERVAL,
            region: 0,
            detect_input: vec![0.0; DETECT_SIZE * DETECT_SIZE * 3],
            mesh_input: vec![0.0; MESH_SIZE * MESH_SIZE * 3],
        })
    }

    pub fn reset(&mut self) {
        self.faces.clear();
        self.since_search = SEARCH_INTERVAL;
    }

    /// Processes one frame. `time` is in seconds and must increase.
    pub fn update(&mut self, crops: &mut dyn Cropper, width: f32, height: f32, time: f64, expressions: bool) -> Result<&[Face]> {
        self.since_search += 1;
        // With no face at all, search every frame; one free slot is less urgent.
        let interval = if self.faces.is_empty() { 1 } else { SEARCH_INTERVAL };
        if self.faces.len() < self.max_faces && self.since_search >= interval {
            self.since_search = 0;
            for roi in self.detect(crops, width, height)? {
                if self.faces.len() < self.max_faces && self.faces.iter().all(|f| iou(&f.roi, &roi) < 0.3) {
                    self.faces.push(Face { points: vec![[0.0; 3]; LANDMARKS], expressions: [0.0; 52], roi, filter: OneEuro::default() });
                }
            }
        }

        let mut faces = std::mem::take(&mut self.faces);
        let mut kept: Vec<Face> = Vec::with_capacity(faces.len());
        for mut face in faces.drain(..) {
            // Two slots can drift onto the same face; keep the older one.
            if self.follow(crops, &mut face, time)? && kept.iter().all(|k| iou(&k.roi, &face.roi) < 0.5) {
                if expressions {
                    self.read_expressions(&mut face)?;
                }
                kept.push(face);
            }
        }
        self.faces = kept;
        Ok(&self.faces)
    }

    fn detect(&mut self, crops: &mut dyn Cropper, width: f32, height: f32) -> Result<Vec<Roi>> {
        let frame = search_region(self.region, width, height);
        self.region += 1;
        fill(&mut self.detect_input, crops.crop(&frame, DETECT_SIZE)?, 2.0 / 255.0, -1.0);
        let anchors = &self.anchors;
        self.detector.run(&self.detect_input, |out| decode(out[0], out[1], anchors, &frame))
    }

    /// Refreshes one face from its previous region; `false` when it is gone.
    fn follow(&mut self, crops: &mut dyn Cropper, face: &mut Face, time: f64) -> Result<bool> {
        let roi = face.roi;
        fill(&mut self.mesh_input, crops.crop(&roi, MESH_SIZE)?, 1.0 / 255.0, 0.0);
        let points = self.mesh.run(&self.mesh_input, |out| {
            (out[1][0] >= PRESENCE_THRESHOLD).then(|| {
                out[0]
                    .chunks_exact(3)
                    .map(|p| {
                        let size = MESH_SIZE as f32;
                        let (x, y) = roi.to_source(p[0] / size, p[1] / size);
                        [x, y, p[2] / size * roi.w]
                    })
                    .collect::<Vec<Point>>()
            })
        })?;
        let Some(mut points) = points else { return Ok(false) };
        face.roi = roi_from_points(&points);
        if face.roi.w < 24.0 {
            return Ok(false);
        }
        face.filter.apply(&mut points, time, face.roi.w / 1.5);
        face.points = points;
        Ok(true)
    }

    fn read_expressions(&mut self, face: &mut Face) -> Result<()> {
        let mut input = [0.0_f32; 292];
        for (slot, index) in input.chunks_exact_mut(2).zip(BLEND_POINTS) {
            slot.copy_from_slice(&face.points[index][..2]);
        }
        self.blend.run(&input, |out| face.expressions.copy_from_slice(out[0]))
    }
}

/// Cycles through the whole picture and three close-ups. The detector sees only
/// 128 pixels, so someone sitting far away is found in a close-up.
fn search_region(turn: usize, width: f32, height: f32) -> Roi {
    let side = width.min(height);
    let centre = match turn % 4 {
        0 => return Roi::letterbox(width, height),
        1 => width / 2.0,
        2 => side / 2.0,
        _ => width - side / 2.0,
    };
    Roi { cx: centre, cy: height / 2.0, w: side, h: side, rot: 0.0 }
}

/// RGBA bytes to interleaved RGB floats.
fn fill(out: &mut [f32], rgba: &[u8], scale: f32, offset: f32) {
    for (o, p) in out.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
        for c in 0..3 {
            o[c] = f32::from(p[c]) * scale + offset;
        }
    }
}

/// Anchor centres of the short-range BlazeFace model: 16x16x2 then 8x8x6.
fn anchors() -> Vec<(f32, f32)> {
    let mut list = Vec::with_capacity(ANCHORS);
    for (cells, repeat) in [(16, 2), (8, 6)] {
        for y in 0..cells {
            for x in 0..cells {
                let centre = |i: i32| (i as f32 + 0.5) / cells as f32;
                list.extend(std::iter::repeat_n((centre(x), centre(y)), repeat));
            }
        }
    }
    list
}

fn decode(boxes: &[f32], scores: &[f32], anchors: &[(f32, f32)], frame: &Roi) -> Vec<Roi> {
    let logit = (DETECT_THRESHOLD / (1.0 - DETECT_THRESHOLD)).ln();
    let mut hits: Vec<usize> = (0..anchors.len()).filter(|&i| scores[i] > logit).collect();
    hits.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let size = DETECT_SIZE as f32;
    let mut found: Vec<Roi> = Vec::new();
    for i in hits {
        let b = &boxes[i * 16..][..16];
        let at = |k: usize| frame.to_source(b[k] / size + anchors[i].0, b[k + 1] / size + anchors[i].1);
        let (cx, cy) = at(0);
        let (eye_a, eye_b) = (at(4), at(6));
        let side = (b[2] / size * frame.w).max(b[3] / size * frame.h) * 1.5;
        let roi = Roi { cx, cy, w: side, h: side, rot: (eye_b.1 - eye_a.1).atan2(eye_b.0 - eye_a.0) };
        if found.iter().all(|f| iou(f, &roi) < 0.3) {
            found.push(roi);
        }
    }
    found
}

fn roi_from_points(points: &[Point]) -> Roi {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in points {
        for a in 0..2 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let side = (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.5;
    let (a, b) = (points[EYE_A], points[EYE_B]);
    Roi { cx: (lo[0] + hi[0]) / 2.0, cy: (lo[1] + hi[1]) / 2.0, w: side, h: side, rot: (b[1] - a[1]).atan2(b[0] - a[0]) }
}

/// One-euro filter: steady when the face is still, quick when it moves.
#[derive(Clone, Default)]
struct OneEuro {
    time: Option<f64>,
    value: Vec<Point>,
    speed: Vec<Point>,
}

impl OneEuro {
    const MIN_CUTOFF: f32 = 0.05;
    const BETA: f32 = 80.0;
    const SPEED_CUTOFF: f32 = 1.0;

    fn apply(&mut self, points: &mut [Point], time: f64, face_size: f32) {
        let Some(last) = self.time.replace(time) else {
            self.value = points.to_vec();
            self.speed = vec![[0.0; 3]; points.len()];
            return;
        };
        let dt = ((time - last) as f32).clamp(1e-3, 0.2);
        let alpha = |cutoff: f32| 1.0 / (1.0 + 1.0 / (2.0 * PI * cutoff * dt));
        let speed_alpha = alpha(Self::SPEED_CUTOFF);
        for ((p, value), speed) in points.iter_mut().zip(&mut self.value).zip(&mut self.speed) {
            for a in 0..3 {
                let raw = (p[a] - value[a]) / face_size.max(1.0) / dt;
                speed[a] += speed_alpha * (raw - speed[a]);
                value[a] += alpha(Self::MIN_CUTOFF + Self::BETA * speed[a].abs()) * (p[a] - value[a]);
                p[a] = value[a];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_grid_is_complete() {
        let a = anchors();
        assert_eq!(a.len(), ANCHORS);
        assert_eq!(a[0], (0.03125, 0.03125));
        assert_eq!(a[895], (0.9375, 0.9375));
    }

    #[test]
    fn filter_removes_jitter_but_follows_motion() {
        let mut f = OneEuro::default();
        let mut last = 0.0;
        for i in 0..60 {
            let mut p = [[100.0 + if i % 2 == 0 { 0.3 } else { -0.3 }, 0.0, 0.0]];
            f.apply(&mut p, f64::from(i) / 30.0, 200.0);
            last = p[0][0];
        }
        assert!((last - 100.0).abs() < 0.3, "{last}");
        for i in 60..75 {
            let mut p = [[100.0 + (i - 59) as f32 * 10.0, 0.0, 0.0]];
            f.apply(&mut p, f64::from(i) / 30.0, 200.0);
            last = p[0][0];
        }
        assert!((last - 250.0).abs() < 8.0, "lags behind: {last}");
    }
}
