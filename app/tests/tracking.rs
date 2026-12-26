//! Tracks synthetic portraits and compares with reference landmarks from Google's own runtime.

use std::time::Instant;

use image::RgbaImage;
use goofcam::geometry::Roi;
use goofcam::tracker::{Cropper, Face, Tracker};

struct CpuCropper {
    image: RgbaImage,
    out: Vec<u8>,
}

impl Cropper for CpuCropper {
    fn crop(&mut self, roi: &Roi, size: usize) -> anyhow::Result<&[u8]> {
        self.out.clear();
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let pixel = |x: i32, y: i32, c: usize| if x < 0 || y < 0 || x >= w || y >= h { 0.0 } else { f32::from(self.image.get_pixel(x as u32, y as u32)[c]) };
        for j in 0..size {
            for i in 0..size {
                let (x, y) = roi.to_source((i as f32 + 0.5) / size as f32, (j as f32 + 0.5) / size as f32);
                let (x, y) = (x - 0.5, y - 0.5);
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let (x0, y0) = (x0 as i32, y0 as i32);
                for c in 0..4 {
                    let top = pixel(x0, y0, c) * (1.0 - fx) + pixel(x0 + 1, y0, c) * fx;
                    let bottom = pixel(x0, y0 + 1, c) * (1.0 - fx) + pixel(x0 + 1, y0 + 1, c) * fx;
                    self.out.push((top * (1.0 - fy) + bottom * fy).round() as u8);
                }
            }
        }
        Ok(&self.out)
    }
}

fn picture(name: &str) -> CpuCropper {
    let image = image::open(format!("{}/tests/data/{name}.png", env!("CARGO_MANIFEST_DIR"))).expect("picture").to_rgba8();
    CpuCropper { image, out: Vec::new() }
}

/// Tracks `name` for a moment and returns the face, checked against the reference.
fn track(name: &str) -> Face {
    let mut crops = picture(name);
    let (w, h) = (crops.image.width() as f32, crops.image.height() as f32);
    let mut tracker = Tracker::new(2).expect("models");
    let mut faces = Vec::new();
    for i in 0..15 {
        faces = tracker.update(&mut crops, w, h, f64::from(i) / 30.0, true).expect("update").to_vec();
    }
    assert_eq!(faces.len(), 1, "{name}: exactly one face");
    let face = faces.remove(0);
    let text = std::fs::read_to_string(format!("{}/tests/data/{name}_landmarks.txt", env!("CARGO_MANIFEST_DIR"))).expect("reference");
    let reference: Vec<Vec<f32>> = text.lines().map(|l| l.split(' ').map(|n| n.parse().expect("number")).collect()).collect();
    assert_eq!(reference.len(), 478);
    let error = face.points.iter().zip(&reference).map(|(p, r)| (p[0] - r[0] * w).hypot(p[1] - r[1] * h)).sum::<f32>() / 478.0 / face.width();
    println!("{name}: error {:.2}% of face width, smile {:.2}, jaw {:.2}", error * 100.0, face.expression("mouthSmileLeft"), face.expression("jawOpen"));
    assert!(error < 0.02, "{name}: landmarks drifted: {error}");
    face
}

#[test]
fn neutral_face() {
    let face = track("neutral");
    assert!(face.expression("mouthSmileLeft") < 0.3 && face.expression("jawOpen") < 0.2);
}

#[test]
fn smile_is_seen() {
    assert!(track("smile").expression("mouthSmileLeft") > 0.5);
}

#[test]
fn open_mouth_is_seen() {
    assert!(track("open").expression("jawOpen") > 0.4);
}

#[test]
fn distant_face_is_found() {
    track("far");
}

#[test]
#[ignore = "timing, run alone in release"]
fn speed() {
    let mut crops = picture("neutral");
    let (w, h) = (crops.image.width() as f32, crops.image.height() as f32);
    let roi = Roi::letterbox(w, h);
    let a = Instant::now();
    for _ in 0..20 { crops.crop(&roi, 256).expect("crop"); }
    let crop_ms = a.elapsed().as_secs_f64() * 50.0;
    for expressions in [false, true] {
        let mut tracker = Tracker::new(1).expect("models");
        let mut t = Vec::new();
        for i in 0..200 {
            let a = Instant::now();
            tracker.update(&mut crops, w, h, f64::from(i) / 30.0, expressions).expect("update");
            t.push(a.elapsed().as_secs_f64() * 1e3);
        }
        t.sort_by(f64::total_cmp);
        println!("expressions={expressions}: median {:.2} ms, p95 {:.2} ms (of which slow test-only CPU crop {crop_ms:.2} ms)", t[100], t[190]);
    }
}
