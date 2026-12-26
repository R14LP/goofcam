//! Turns a camera picture plus tracking data into the final picture.

mod mosh;
pub mod studio;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};

use crate::effect::{Anchor, Area, BlendMode, Effect, HEAD_YAW, Layer, Look, Trigger};
use crate::geometry::Roi;
use crate::gpu::{BGRA, Blend, Gpu, HALF, Ps, R8, RG8, Texture, Vertex};
use crate::infer::Model;
use crate::tracker::{Cropper, DETECT_SIZE, Face, MESH_SIZE, Point, Tracker};

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
const W: f32 = WIDTH as f32;
const H: f32 = HEIGHT as f32;
const SEG: (u32, u32) = (256, 144);
const SMALL: (u32, u32) = (WIDTH / 4, HEIGHT / 4);
/// Size of the blurred picture behind the preview.
pub const BACKDROP: (u32, u32) = (64, 36);
/// Shader parameter space limits the warp points per pass.
const MAX_WARP: usize = 19;
const LIPS: [usize; 20] = [61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185];

const EYES: [([usize; 16], usize); 2] = [
    ([33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246], 468),
    ([263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466], 473),
];

/// Texture coordinates and triangles of the face mesh.
struct FaceMesh {
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl FaceMesh {
    fn new() -> Self {
        let bytes = include_bytes!("../../assets/face_mesh.bin");
        let (uv, indices) = bytes.split_at(468 * 8);
        let float = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let indices: Vec<u32> = indices.chunks_exact(2).map(|c| u32::from(u16::from_le_bytes([c[0], c[1]]))).collect();
        Self {
            uv: uv.chunks_exact(8).map(|c| [float(c), float(&c[4..])]).collect(),
            indices,
        }
    }

    /// Triangles that face the camera; the far cheek of a turned head is skipped.
    fn visible(&self, face: &Face) -> Vec<u32> {
        let area = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let at = |i: u32| [face.points[i as usize][0], face.points[i as usize][1]];
        let uv = |i: u32| self.uv[i as usize];
        self.indices.chunks_exact(3).filter(|t| area(at(t[0]), at(t[1]), at(t[2])) * area(uv(t[0]), uv(t[1]), uv(t[2])) > 0.0).flatten().copied().collect()
    }

    fn vertices(&self, face: &Face) -> Vec<Vertex> {
        face.points.iter().zip(&self.uv).map(|(p, uv)| Vertex { pos: [p[0] / W, p[1] / H], uv: *uv }).collect()
    }
}

/// The face's own axes in frame pixels, one face width long.
#[derive(Clone, Copy)]
struct Axes {
    right: Point,
    down: Point,
    front: Point,
}

impl Axes {
    fn new(face: &Face) -> Self {
        Self::from_points(&face.points, face.width())
    }

    fn from_points(p: &[Point], width: f32) -> Self {
        let sub = |a: Point, b: Point| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let dot = |a: Point, b: Point| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let scale = |a: Point, s: f32| [a[0] * s, a[1] * s, a[2] * s];
        let unit = |a: Point| scale(a, 1.0 / dot(a, a).sqrt().max(1e-6));
        let right = unit(sub(p[454], p[234]));
        let down = sub(p[152], p[10]);
        let down = unit(sub(down, scale(right, dot(down, right))));
        // z grows away from the camera, so this points out of the face.
        let front = [down[1] * right[2] - down[2] * right[1], down[2] * right[0] - down[0] * right[2], down[0] * right[1] - down[1] * right[0]];
        Self { right: scale(right, width), down: scale(down, width), front: scale(front, width) }
    }

    /// How far the face looks to the right of the picture, in degrees.
    fn yaw(&self) -> f32 {
        self.front[0].atan2(-self.front[2]).to_degrees()
    }

    /// The same tilt and size, but facing the viewer.
    fn billboard(&self) -> Self {
        let width = self.right.iter().map(|v| v * v).sum::<f32>().sqrt();
        let flat = self.right[0].hypot(self.right[1]).max(1e-6);
        let (c, s) = (self.right[0] / flat * width, self.right[1] / flat * width);
        Self { right: [c, s, 0.0], down: [-s, c, 0.0], front: [0.0, 0.0, -width] }
    }

    fn point(&self, origin: Point, x: f32, y: f32, z: f32) -> Point {
        [0, 1, 2].map(|a| origin[a] + self.right[a] * x + self.down[a] * y + self.front[a] * z)
    }

    fn at(&self, origin: Point, x: f32, y: f32, z: f32) -> [f32; 2] {
        let p = self.point(origin, x, y, z);
        [p[0], p[1]]
    }
}

fn anchor(face: &Face, at: &Anchor) -> Point {
    match at {
        Anchor::One(i) => face.points[*i],
        Anchor::Middle(list) => {
            let mut sum = [0.0; 3];
            for &i in list {
                for a in 0..3 {
                    sum[a] += face.points[i][a] / list.len() as f32;
                }
            }
            sum
        }
    }
}

/// An oval on the face as a shader reads it: centre and the inverse of its half axes, in frame heights.
fn oval(axes: &Axes, center: [f32; 2], size: [f32; 2]) -> [[f32; 4]; 2] {
    let (a, b) = ([0, 1].map(|i| axes.right[i] * size[0] / 2.0 / H), [0, 1].map(|i| axes.down[i] * size[1] / 2.0 / H));
    let det = a[0] * b[1] - a[1] * b[0];
    let det = if det.abs() < 1e-7 { 1e-7 } else { det };
    [[center[0] / H, center[1] / H, b[1] / det, -b[0] / det], [-a[1] / det, a[0] / det, 0.0, 0.0]]
}

fn stretched(face: &Face, size: [f32; 2], stretch: Option<[usize; 2]>) -> [f32; 2] {
    let more = stretch.map_or(0.0, |[a, b]| {
        let (a, b) = (face.points[a], face.points[b]);
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt() / face.width().max(1.0)
    });
    [size[0], size[1] + more]
}

/// Texture rectangle (left, top, right, bottom) of one animation frame, kept off its neighbours.
fn frame_rect(frame: u32, frames: u32, columns: u32, image: &Texture) -> [f32; 4] {
    if frames <= 1 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let (cols, rows) = (columns as f32, frames.div_ceil(columns) as f32);
    let (x, y) = ((frame % columns) as f32, (frame / columns) as f32);
    let (dx, dy) = (0.5 / image.width as f32, 0.5 / image.height as f32);
    [x / cols + dx, y / rows + dy, (x + 1.0) / cols - dx, (y + 1.0) / rows - dy]
}

fn strength(face: &Face, trigger: Option<&Trigger>) -> f32 {
    trigger.map_or(1.0, |t| {
        let x = ((face.expression(&t.expression) - t.above) / 0.15 + 0.5).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    })
}

/// Cuts tracker inputs out of the current frame on the GPU.
struct GpuCropper {
    gpu: Arc<Gpu>,
    source: Texture,
    sizes: [(Texture, Texture); 2],
    bytes: Vec<u8>,
}

impl GpuCropper {
    fn new(gpu: &Arc<Gpu>, source: &Texture) -> Result<Self> {
        let pair = |size: usize| Ok::<_, anyhow::Error>((gpu.target(size as u32, size as u32, crate::gpu::RGBA)?, gpu.staging(size as u32, size as u32, crate::gpu::RGBA)?));
        Ok(Self { gpu: gpu.clone(), source: source.clone(), sizes: [pair(DETECT_SIZE)?, pair(MESH_SIZE)?], bytes: Vec::new() })
    }
}

impl Cropper for GpuCropper {
    fn crop(&mut self, roi: &Roi, size: usize) -> Result<&[u8]> {
        let (target, staging) = self.sizes.iter().find(|s| s.0.width as usize == size).context("unexpected crop size")?;
        let gpu = self.gpu.lock();
        let ([u, v], texel) = (roi.uv_rows(W, H), 1.0 / size as f32);
        gpu.pass(target, Ps::shrink, &[&self.source], &[u, v, [texel, texel, 0.0, 0.0]])?;
        let bytes = &mut self.bytes;
        bytes.clear();
        gpu.read(staging, target, 4, |_, row| bytes.extend_from_slice(row))?;
        Ok(&self.bytes)
    }
}

struct Segmenter {
    model: Model,
    input: Vec<f32>,
    mask: Vec<f32>,
    crop: (Texture, Texture),
    texture: Texture,
}

impl Segmenter {
    fn new(gpu: &Gpu) -> Result<Self> {
        let (w, h) = SEG;
        Ok(Self {
            model: Model::load(include_bytes!("../../assets/models/selfie_landscape.onnx"), &[1, h as usize, w as usize, 3], 2)?,
            input: vec![0.0; (w * h * 3) as usize],
            mask: Vec::new(),
            crop: (gpu.target(w, h, crate::gpu::RGBA)?, gpu.staging(w, h, crate::gpu::RGBA)?),
            texture: gpu.sampled(w, h, R8)?,
        })
    }

    fn update(&mut self, gpu: &Gpu, frame: &Texture) -> Result<()> {
        let input = &mut self.input;
        {
            let state = gpu.lock();
            state.pass(&self.crop.0, Ps::copy, &[frame], &[])?;
            state.read(&self.crop.1, &self.crop.0, 4, |y, row| {
                for (o, p) in input[y * SEG.0 as usize * 3..].chunks_exact_mut(3).zip(row.chunks_exact(4)) {
                    for c in 0..3 {
                        o[c] = f32::from(p[c]) / 255.0;
                    }
                }
            })?;
        }
        let mask = &mut self.mask;
        self.model.run(&self.input, |out| {
            if mask.len() == out[0].len() {
                // Blend with the previous mask so edges do not flicker.
                mask.iter_mut().zip(out[0]).for_each(|(m, n)| *m += (n - *m) * 0.6);
            } else {
                *mask = out[0].to_vec();
            }
        })?;
        let bytes: Vec<u8> = self.mask.iter().map(|m| (m.clamp(0.0, 1.0) * 255.0) as u8).collect();
        gpu.lock().upload(&self.texture, None, &bytes, SEG.0);
        Ok(())
    }
}

/// An effect with its images on the GPU.
struct Active {
    effect: Effect,
    images: Vec<Option<Texture>>,
}

/// Let the loose end of a character lag behind head movement. Units are frame pixels.
struct Tail {
    tip: [f32; 2],
    time: f64,
}

impl Tail {
    fn bend(&mut self, tip: [f32; 2], time: f64, width: f32) -> [f32; 2] {
        let dt = time - self.time;
        let keep = if (0.0..0.25).contains(&dt) { (-12.0 * dt).exp() as f32 } else { 0.0 };
        let lag = [0, 1].map(|a| ((self.tip[a] - tip[a]) * keep).clamp(-width * 0.28, width * 0.28));
        self.tip = [0, 1].map(|a| tip[a] + lag[a]);
        self.time = time;
        lag
    }
}

/// Once started, play the entire clip. A held expression cannot retrigger it.
fn play_once(start: &mut Option<f64>, time: f64, strength: f32, duration: f64) -> Option<f64> {
    if start.is_none() && strength >= 1.0 {
        *start = Some(time);
    }
    let elapsed = time - (*start)?;
    if (0.0..duration).contains(&elapsed) {
        return Some(elapsed);
    }
    if strength < 0.6 || elapsed < 0.0 {
        *start = None;
    }
    None
}

pub struct Renderer {
    gpu: Arc<Gpu>,
    tracker: Tracker,
    cropper: GpuCropper,
    segmenter: Option<Segmenter>,
    /// The camera picture fitted to the output size.
    base: Texture,
    /// Passes read one of these and write the other.
    frames: [Texture; 2],
    current: usize,
    skin: Texture,
    skin_image: Texture,
    oval_image: Texture,
    tiny: Texture,
    small: [Texture; 2],
    fill: [Texture; 3],
    /// When each layer's trigger last fired, per face.
    fired: HashMap<(usize, usize), f64>,
    pinned: HashMap<(usize, usize), (Point, Axes)>,
    tails: HashMap<(usize, usize), Tail>,
    nv12: [(Texture, Texture); 2],
    mesh: FaceMesh,
    active: Option<Active>,
    history: Option<mosh::History>,
    switches: [bool; 3],
    pub faces: usize,
}

impl Renderer {
    pub fn new(gpu: &Arc<Gpu>) -> Result<Self> {
        let base = gpu.target(WIDTH, HEIGHT, BGRA)?;
        let skin = image::load_from_memory(include_bytes!("../../assets/skin_mask.png"))?.into_rgba8();
        let oval = image::load_from_memory(include_bytes!("../../assets/oval_mask.png"))?.into_rgba8();
        Ok(Self {
            tracker: Tracker::new(2)?,
            cropper: GpuCropper::new(gpu, &base)?,
            segmenter: None,
            frames: [gpu.target(WIDTH, HEIGHT, BGRA)?, gpu.target(WIDTH, HEIGHT, BGRA)?],
            current: 0,
            skin: gpu.target(WIDTH / 2, HEIGHT / 2, R8)?,
            oval_image: gpu.image(oval.width(), oval.height(), &oval)?,
            tiny: gpu.target(BACKDROP.0, BACKDROP.1, BGRA)?,
            skin_image: gpu.image(skin.width(), skin.height(), &skin)?,
            small: [gpu.target(SMALL.0, SMALL.1, BGRA)?, gpu.target(SMALL.0, SMALL.1, BGRA)?],
            fill: [gpu.target(SMALL.0, SMALL.1, HALF)?, gpu.target(SMALL.0, SMALL.1, HALF)?, gpu.target(SMALL.0, SMALL.1, HALF)?],
            fired: HashMap::new(),
            pinned: HashMap::new(),
            tails: HashMap::new(),
            nv12: [
                (gpu.target(WIDTH, HEIGHT, R8)?, gpu.staging(WIDTH, HEIGHT, R8)?),
                (gpu.target(WIDTH / 2, HEIGHT / 2, RG8)?, gpu.staging(WIDTH / 2, HEIGHT / 2, RG8)?),
            ],
            mesh: FaceMesh::new(),
            active: None,
            history: None,
            switches: [false; 3],
            faces: 0,
            base,
            gpu: gpu.clone(),
        })
    }

    pub fn set_effect(&mut self, effect: Option<Effect>) -> Result<()> {
        self.active = None;
        self.clean_mosh();
        self.switches = effect.as_ref().and_then(Effect::mosh_mode).map_or([false; 3], |m| m.switches());
        self.fired.clear();
        self.pinned.clear();
        self.tails.clear();
        let Some(effect) = effect else { return Ok(()) };
        let images = effect
            .file
            .layers
            .iter()
            .map(|layer| {
                layer
                    .image()
                    .map(|name| {
                        let image = effect.open_image(name)?;
                        self.gpu.image(image.width(), image.height(), &image)
                    })
                    .transpose()
            })
            .collect::<Result<_>>()?;
        if effect.needs_segmentation() {
            if self.segmenter.is_none() {
                self.segmenter = Some(Segmenter::new(&self.gpu)?);
            }
        } else {
            self.segmenter = None;
        }
        self.active = Some(Active { effect, images });
        Ok(())
    }

    /// Forgets faces, for example after switching cameras.
    pub fn reset(&mut self) {
        self.clean_mosh();
        self.tracker.reset();
        self.pinned.clear();
        self.tails.clear();
        self.fired.clear();
    }

    /// Runs the whole pipeline and returns the finished picture.
    pub fn process(&mut self, camera: &Texture, time: f64) -> Result<Texture> {
        let fit = Roi::cover((camera.width as f32, camera.height as f32), (W, H));
        self.gpu.lock().pass(&self.base, Ps::crop, &[camera], &fit.uv_rows(camera.width as f32, camera.height as f32))?;
        let Some(active) = self.active.take() else {
            self.faces = 0;
            return Ok(self.base.clone());
        };
        let result = self.apply(&active, time);
        self.active = Some(active);
        result?;
        Ok(self.frames[self.current].clone())
    }

    fn apply(&mut self, active: &Active, time: f64) -> Result<()> {
        let faces = if active.effect.needs_face() {
            self.tracker.update(&mut self.cropper, W, H, time, active.effect.needs_expressions())?.to_vec()
        } else {
            Vec::new()
        };
        self.layers(active, &faces, time)
    }

    /// Draws the effect over the camera picture.
    fn layers(&mut self, active: &Active, faces: &[Face], time: f64) -> Result<()> {
        self.faces = faces.len();
        if active.effect.needs_segmentation()
            && let Some(segmenter) = &mut self.segmenter
        {
            segmenter.update(&self.gpu, &self.base)?;
        }
        self.gpu.lock().copy(&self.frames[0], &self.base);
        self.current = 0;
        self.tails.retain(|key, _| key.1 < faces.len());
        self.fired.retain(|key, _| key.1 < faces.len());
        self.pinned.retain(|key, _| key.1 < faces.len());
        for (index, (layer, image)) in active.effect.file.layers.iter().zip(&active.images).enumerate() {
            self.layer(index, layer, image.as_ref(), faces, time)?;
        }
        Ok(())
    }

    /// Runs a pass over the whole picture and makes its output current.
    fn full(&mut self, ps: Ps, extra: &[&Texture], params: &[[f32; 4]]) -> Result<()> {
        let mut inputs = vec![&self.frames[self.current]];
        inputs.extend(extra);
        let next = 1 - self.current;
        self.gpu.lock().pass(&self.frames[next], ps, &inputs, params)?;
        self.current = next;
        Ok(())
    }

    fn draw(&self, image: &Texture, blend: BlendMode, tint: [f32; 3], opacity: f32, vertices: &[Vertex], indices: &[u32]) -> Result<()> {
        if opacity <= 0.0 {
            return Ok(());
        }
        let (ps, blend) = match blend {
            BlendMode::Normal => (Ps::texture, Blend::Normal),
            BlendMode::Multiply => (Ps::multiply, Blend::Multiply),
            BlendMode::Add => (Ps::texture, Blend::Add),
        };
        self.gpu.lock().mesh(&self.frames[self.current], ps, &[image], &[[tint[0], tint[1], tint[2], opacity]], blend, vertices, indices)
    }

    /// A very small, very soft version of a finished picture. `out` has the size `BACKDROP`.
    pub fn backdrop(&self, picture: &Texture, out: &Texture) -> Result<()> {
        let gpu = self.gpu.lock();
        let (w, h) = (1.0 / BACKDROP.0 as f32, 1.0 / BACKDROP.1 as f32);
        gpu.pass(out, Ps::shrink, &[picture], &[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [w, h, 0.0, 0.0]])?;
        gpu.pass(&self.tiny, Ps::fill_blur, &[out], &[[w, 0.0, 0.0, 0.0]])?;
        gpu.pass(out, Ps::fill_blur, &[&self.tiny], &[[0.0, h, 0.0, 0.0]])
    }

    fn swap(&mut self, faces: &[Face]) -> Result<()> {
        let [a, b, ..] = faces else { return Ok(()) };
        self.draw_skin(faces)?;
        {
            // The mesh also covers eyes and mouth, so whole faces move. Soft skin tones of both, to carry the light over.
            let gpu = self.gpu.lock();
            let r = a.width().max(b.width()) * 0.05;
            gpu.pass(&self.fill[1], Ps::fill_start, &[&self.base, &self.skin], &[[W / H, 0.0, 0.0, 0.0]])?;
            gpu.pass(&self.fill[2], Ps::fill_blur, &[&self.fill[1]], &[[r / W, 0.0, 0.0, 0.0]])?;
            gpu.pass(&self.fill[0], Ps::fill_blur, &[&self.fill[2]], &[[0.0, r / H, 0.0, 0.0]])?;
        }
        for (from, to) in [(a, b), (b, a)] {
            let mut gpu = self.gpu.lock();
            gpu.clear(self.skin.rtv.as_ref().context("skin target")?, [0.0; 4]);
            let indices = self.mesh.visible(to);
            gpu.mesh(&self.skin, Ps::mask, &[&self.oval_image], &[], Blend::Replace, &self.mesh.vertices(to), &indices)?;
            let vertices: Vec<Vertex> = to.points.iter().zip(&from.points).map(|(p, q)| Vertex { pos: [p[0] / W, p[1] / H], uv: [q[0] / W, q[1] / H] }).collect();
            gpu.mesh(&self.frames[self.current], Ps::swap, &[&self.base, &self.skin, &self.fill[0]], &[[1.0 / W, 1.0 / H, 0.0, 0.0]], Blend::Normal, &vertices, &indices)?;
        }
        Ok(())
    }

    /// Draws which pixels are plain skin into `self.skin`.
    fn draw_skin(&self, faces: &[Face]) -> Result<()> {
        let mut gpu = self.gpu.lock();
        gpu.clear(self.skin.rtv.as_ref().context("skin target")?, [0.0; 4]);
        for face in faces {
            gpu.mesh(&self.skin, Ps::mask, &[&self.skin_image], &[], Blend::Replace, &self.mesh.vertices(face), &self.mesh.visible(face))?;
        }
        Ok(())
    }

    fn erase(&mut self, areas: &[Area], faces: &[Face]) -> Result<()> {
        let mut params = vec![[0.0; 4]];
        for face in faces {
            let axes = Axes::new(face);
            for area in areas {
                params.extend(oval(&axes, axes.at(anchor(face, &area.at), area.shift[0], area.shift[1], 0.0), stretched(face, area.size, area.stretch)));
            }
        }
        params.truncate(1 + MAX_WARP * 2);
        let Some(biggest) = faces.iter().map(Face::width).max_by(f32::total_cmp).filter(|_| params.len() > 1) else { return Ok(()) };
        self.draw_skin(faces)?;
        {
            let gpu = self.gpu.lock();
            // Step sizes in face widths; six steps reach each way.
            for (round, step) in [0.07, 0.025, 0.009].into_iter().enumerate() {
                params[0] = [W / H, (params.len() / 2) as f32, if round > 0 { 1.0 } else { 0.0 }, 0.0];
                gpu.pass(&self.fill[1], Ps::fill_start, &[&self.frames[self.current], &self.skin, &self.fill[0]], &params)?;
                let r = biggest * step;
                gpu.pass(&self.fill[2], Ps::fill_blur, &[&self.fill[1]], &[[r / W, 0.0, 0.0, 0.0]])?;
                gpu.pass(&self.fill[0], Ps::fill_blur, &[&self.fill[2]], &[[0.0, r / H, 0.0, 0.0]])?;
            }
        }
        let fill = self.fill[0].clone();
        self.full(Ps::fill, &[&fill], &params)
    }

    fn layer(&mut self, index: usize, layer: &Layer, image: Option<&Texture>, faces: &[Face], time: f64) -> Result<()> {
        match layer {
            Layer::Mosh { repeats, opacity, .. } => self.mosh(*repeats, *opacity),
            Layer::Color { saturation, contrast, brightness, vignette, tint, tint_amount, shadows, shadows_amount, highlights, highlights_amount, grain, posterize, hue } => {
                let with = |c: &[f32; 3], a: f32| [c[0], c[1], c[2], a];
                self.full(
                    Ps::color,
                    &[],
                    &[
                        [*saturation, *contrast, *brightness, *vignette],
                        with(tint, *tint_amount),
                        with(shadows, *shadows_amount),
                        with(highlights, *highlights_amount),
                        [*grain, time.fract() as f32, *posterize, hue.to_radians()],
                    ],
                )
            }
            Layer::Warp { points } => {
                let mut params = vec![[0.0; 4]];
                for face in faces {
                    let (axes, width) = (Axes::new(face), face.width());
                    for p in points {
                        let c = anchor(face, &p.at);
                        let s = [0, 1].map(|a| (axes.right[a] * p.shift[0] + axes.down[a] * p.shift[1]) / H);
                        params.push([c[0] / H, c[1] / H, (p.radius * width / H).max(1e-4), p.bulge]);
                        params.push([s[0], s[1], 0.0, 0.0]);
                    }
                }
                params.truncate(1 + MAX_WARP * 2);
                params[0] = [W / H, (params.len() / 2) as f32, 0.0, 0.0];
                if params.len() > 1 { self.full(Ps::warp, &[], &params) } else { Ok(()) }
            }
            Layer::Retouch { amount, brighten } => {
                let Some(biggest) = faces.iter().map(Face::width).max_by(f32::total_cmp) else { return Ok(()) };
                self.draw_skin(faces)?;
                let reach = biggest * 0.035;
                let skin = self.skin.clone();
                self.full(Ps::retouch, &[&skin], &[[reach / W, reach / H, *amount, *brighten]])
            }
            Layer::FaceTexture { blend, opacity, tint, trigger, .. } => {
                let image = image.context("image")?;
                for face in faces {
                    self.draw(image, *blend, *tint, opacity * strength(face, trigger.as_ref()), &self.mesh.vertices(face), &self.mesh.visible(face))?;
                }
                Ok(())
            }
            Layer::Sprite { at, width, offset, blend, opacity, sway, flip, trigger, frames, columns, fps, follow, billboard, once, pin_at, alternate, flex, curve, .. } => {
                let image = image.context("image")?;
                let columns = columns.unwrap_or(*frames);
                let height = width * (image.height as f32 * columns as f32) / (image.width as f32 * frames.div_ceil(columns) as f32);
                let (sin, cos) = (sway.to_radians() * (time * 3.0).sin() as f32).sin_cos();
                for (slot, face) in faces.iter().enumerate() {
                    let (axes, origin) = (Axes::new(face), anchor(face, at));
                    let key = (index, slot);
                    let mut shown = strength(face, trigger.as_ref());
                    let mut mix = 0.0;
                    let frame = if *once {
                        let mut start = self.fired.get(&key).copied();
                        let t = trigger.as_ref().context("missing trigger for once")?;
                        let elapsed = play_once(&mut start, time, face.expression(&t.expression) / t.above, f64::from(*frames) / f64::from(*fps));
                        if let Some(t) = start {
                            self.fired.insert(key, t);
                        } else {
                            self.fired.remove(&key);
                            self.pinned.remove(&key);
                        }
                        let Some(elapsed) = elapsed else { continue };
                        shown = 1.0;
                        ((elapsed * f64::from(*fps)) as u32).min(frames - 1)
                    } else if shown <= 0.0 {
                        self.fired.remove(&key);
                        continue;
                    } else if let Some(f) = follow {
                        if f.expression == HEAD_YAW {
                            let mut count = *frames;
                            let mut first = 0;
                            if let Some(t) = alternate {
                                count /= 2;
                                // Hysteresis keeps the two poses from flickering during speech.
                                let v = face.expression(&t.expression);
                                if v >= t.above { self.fired.insert(key, time); }
                                if v < t.above * 0.6 { self.fired.remove(&key); }
                                if self.fired.contains_key(&key) { first = count; }
                            }
                            let x = ((axes.yaw() - f.from) / (f.to - f.from) * (count - 1) as f32).clamp(0.0, (count - 1) as f32);
                            mix = ((x.fract() - 0.24) / 0.52).clamp(0.0, 1.0);
                            first + x as u32
                        } else {
                            ((face.expression(&f.expression) - f.from) / (f.to - f.from) * *frames as f32).clamp(0.0, *frames as f32 - 1.0) as u32
                        }
                    } else {
                        let start = if trigger.is_some() { *self.fired.entry(key).or_insert(time) } else { 0.0 };
                        ((time - start).max(0.0) * f64::from(*fps)) as u64 as u32 % frames
                    };
                    let place = axes.point(origin, offset[0], offset[1], offset[2]);
                    let axes = if *billboard { axes.billboard() } else { axes };
                    let (place, axes) = if pin_at.is_some_and(|n| frame >= n) {
                        *self.pinned.entry(key).or_insert((place, axes))
                    } else { (place, axes) };
                    let area = frame_rect(frame, *frames, columns, image);
                    let (rows, lag) = if *flex > 0.0 {
                        let tip = axes.at(place, 0.0, height * 0.5, 0.0);
                        (10, self.tails.entry(key).or_insert(Tail { tip, time }).bend(tip, time, face.width()))
                    } else { (1, [0.0; 2]) };
                    let cols = if *curve > 0.0 { 8 } else { 1 };
                    let stride = cols + 1;
                    let mut vertices = [Vertex::default(); 99];
                    let mut indices = [0; 480];
                    for row in 0..=rows {
                        let v = row as f32 / rows as f32;
                        let weight = flex * ((v - 0.47) / 0.53).max(0.0).powi(2);
                        for col in 0..=cols {
                            let u = col as f32 / cols as f32;
                            let (x, y) = ((u - 0.5) * width, (v - 0.5) * height);
                            let z = -curve * width * (2.0*u - 1.0).powi(2);
                            let pos = axes.at(place, x * cos - y * sin, x * sin + y * cos, z);
                            let t = if *flip { 1.0-u } else { u };
                            let uv = [area[0] + (area[2] - area[0]) * t, area[1] + (area[3] - area[1]) * v];
                            let i = row * stride + col;
                            vertices[i] = Vertex { pos: [(pos[0] + weight * lag[0]) / W, (pos[1] + weight * lag[1]) / H], uv };
                            if row < rows && col < cols {
                                let j = (row * cols + col) * 6;
                                indices[j..j+6].copy_from_slice(&[0,1,stride,stride,1,stride+1].map(|k| (k+i) as u32));
                            }
                        }
                    }
                    let (vertices, indices) = (&vertices[..stride*(rows+1)], &indices[..6*cols*rows]);
                    if mix > 0.0 {
                        let next = frame_rect(frame + 1, *frames, columns, image);
                        let params = [[next[0]-area[0], next[1]-area[1], mix, opacity * shown], [f32::from(*blend == BlendMode::Multiply), 0.0, 0.0, 0.0]];
                        let mode = match blend { BlendMode::Normal => Blend::Normal, BlendMode::Multiply => Blend::Multiply, BlendMode::Add => Blend::Add };
                        self.gpu.lock().mesh(&self.frames[self.current], Ps::views, &[image], &params, mode, vertices, indices)?;
                    } else {
                        self.draw(image, *blend, [1.0; 3], opacity * shown, vertices, indices)?;
                    }
                }
                Ok(())
            }
            Layer::FaceSwap {} => self.swap(faces),
            Layer::Style { look } => {
                let texel = [1.0 / W, 1.0 / H, (time % 1000.0) as f32, 0.0];
                match look {
                    Look::Cartoon => {
                        self.full(Ps::paint, &[], &[texel])?;
                        self.full(Ps::ink, &[], &[texel])
                    }
                    Look::Neon => self.full(Ps::neon, &[], &[texel]),
                    Look::Glitch => self.full(Ps::glitch, &[], &[[texel[2], 0.0, 0.0, 0.0]]),
                }
            }
            Layer::FaceParts { erase, parts, feather, melt } => {
                self.erase(erase, faces)?;
                for face in faces {
                    let axes = Axes::new(face);
                    // Cheeks, beside the nose, and above the brows.
                    let skin = [50, 280, 195, 151].map(|i| [face.points[i][0] / W, face.points[i][1] / H]);
                    for part in parts {
                        let from = anchor(face, &part.at);
                        let to = part.to.as_ref().map_or(from, |a| anchor(face, a));
                        let size = stretched(face, part.size, part.stretch);
                        let (sin, cos) = part.turn.to_radians().sin_cos();
                        // At a fixed place the upper edge stays put, so an opening mouth grows away from the eyes.
                        let hang = if part.to.is_some() || part.screen.is_some() { (size[1] - part.size[1]) / 2.0 } else { 0.0 };
                        let vertices = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(x, y): (f32, f32)| {
                            let (x, y) = (x * size[0] / 2.0, y * size[1] / 2.0);
                            let source = axes.at(from, x, y, 0.0);
                            let dx = part.shift[0] + (x * cos - (y + hang) * sin) * part.scale;
                            let dy = part.shift[1] + (x * sin + (y + hang) * cos) * part.scale;
                            let pos = match part.screen {
                                Some([u, v, w]) => [u * W + dx * w * H, v * H + dy * w * H],
                                None => axes.at(to, dx, dy, part.depth),
                            };
                            Vertex { pos: [pos[0] / W, pos[1] / H], uv: [source[0] / W, source[1] / H] }
                        });
                        let [a, b] = oval(&axes, [from[0], from[1]], size);
                        // Pieces come from the untouched picture, so they may overlap erased places.
                        let mut params = [[0.0; 4]; 25];
                        params[0] = [W / H, feather.clamp(0.01, 1.0), *melt, 0.0];
                        params[1] = a;
                        params[2] = b;
                        params[3] = [skin[0][0], skin[0][1], skin[1][0], skin[1][1]];
                        params[4] = [skin[2][0], skin[2][1], skin[3][0], skin[3][1]];
                        if part.lip_mask {
                            params[0][3] = face.width() * 0.043 / H;
                            for (k, &i) in LIPS.iter().enumerate() {
                                let p = face.points[i];
                                let q = face.points[LIPS[(k+1) % LIPS.len()]];
                                params[5+k] = [p[0]/H, p[1]/H, (q[0]-p[0])/H, (q[1]-p[1])/H];
                            }
                        }
                        self.gpu.lock().mesh(&self.frames[self.current], Ps::patch, &[&self.base], &params[..if part.lip_mask { 25 } else { 5 }], Blend::Normal, &vertices, &[0, 1, 2, 2, 1, 3])?;
                    }
                }
                Ok(())
            }
            Layer::Iris { color, opacity } => {
                let (source, target) = (self.current, 1 - self.current);
                self.gpu.lock().copy(&self.frames[target], &self.frames[source]);
                for face in faces {
                    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
                    let mut params = vec![[W / H, *opacity, 0.0, 0.0], [color[0], color[1], color[2], 0.0]];
                    for (lids, iris) in EYES {
                        let first = vertices.len() as u32;
                        vertices.extend(lids.iter().map(|&i| {
                            let pos = [face.points[i][0] / W, face.points[i][1] / H];
                            Vertex { pos, uv: pos }
                        }));
                        // Upper and lower lid points pair up, forming a strip that suits any eye shape.
                        for i in 1..8 {
                            let (a, b, c, d) = (i, i + 1, 16 - i, (15 - i) % 16);
                            if i == 1 {
                                indices.extend([0, a, c].map(|n| first + n));
                            }
                            indices.extend([a, b, c].map(|n| first + n));
                            if b != d {
                                indices.extend([b, d, c].map(|n| first + n));
                            }
                        }
                        let centre = face.points[iris];
                        let radius = (1..5).map(|k| (face.points[iris + k][0] - centre[0]).hypot(face.points[iris + k][1] - centre[1])).sum::<f32>() / 4.0;
                        params.push([centre[0] / H, centre[1] / H, radius / H, 0.0]);
                    }
                    self.gpu.lock().mesh(&self.frames[target], Ps::iris, &[&self.frames[source]], &params, Blend::Normal, &vertices, &indices)?;
                }
                self.current = target;
                Ok(())
            }
            Layer::Background { blur, color, .. } => {
                let Some(mask) = self.segmenter.as_ref().map(|s| s.texture.clone()) else { return Ok(()) };
                let identity = [1.0, 0.0, 1.0, 0.0];
                if let Some(c) = color {
                    return self.full(Ps::background, &[&mask], &[[1.0, 0.0, 0.0, 0.0], [c[0], c[1], c[2], 1.0], identity]);
                }
                if let Some(image) = image {
                    let crop = Roi::cover((image.width as f32, image.height as f32), (W, H)).uv_rows(image.width as f32, image.height as f32);
                    let image = image.clone();
                    return self.full(Ps::background, &[&mask, &image], &[[0.0; 4], [0.0; 4], [crop[0][0], crop[0][2], crop[1][1], crop[1][2]]]);
                }
                {
                    let gpu = self.gpu.lock();
                    gpu.pass(&self.small[0], Ps::copy, &[&self.frames[self.current]], &[])?;
                    // Two rounds look smooth without needing a wide filter.
                    for step in [1.0, 0.45] {
                        let r = blur * step;
                        gpu.pass(&self.small[1], Ps::blur, &[&self.small[0], &mask], &[[r / SMALL.0 as f32, 0.0, 0.0, 0.0]])?;
                        gpu.pass(&self.small[0], Ps::blur, &[&self.small[1], &mask], &[[0.0, r / SMALL.1 as f32, 0.0, 0.0]])?;
                    }
                }
                let small = self.small[0].clone();
                self.full(Ps::background, &[&mask, &small], &[[0.0; 4], [0.0; 4], identity])
            }
            Layer::Overlay { blend, opacity, .. } => {
                let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|p| Vertex { pos: p, uv: p });
                self.draw(image.context("image")?, *blend, [1.0; 3], *opacity, &corners, &[0, 1, 2, 2, 1, 3])
            }
        }
    }

    /// Converts a finished picture to tightly packed NV12 for the virtual camera.
    pub fn nv12(&self, picture: &Texture, out: &mut Vec<u8>) -> Result<()> {
        out.clear();
        let gpu = self.gpu.lock();
        for ((target, staging), ps) in self.nv12.iter().zip([Ps::nv12_y, Ps::nv12_uv]) {
            gpu.pass(target, ps, &[picture], &[])?;
            gpu.copy(staging, target);
        }
        for ((_, staging), bytes) in self.nv12.iter().zip([1, 2]) {
            gpu.map_rows(staging, bytes, &mut |_, row| out.extend_from_slice(row))?;
        }
        Ok(())
    }
}

/// Reads a picture back as RGBA, for tests and snapshots.
pub fn to_image(gpu: &Gpu, picture: &Texture) -> Result<image::RgbaImage> {
    let staging = gpu.staging(picture.width, picture.height, picture.format)?;
    let mut out = image::RgbaImage::new(picture.width, picture.height);
    gpu.lock().read(&staging, picture, 4, |y, row| {
        for (x, p) in row.chunks_exact(4).enumerate() {
            out.put_pixel(x as u32, y as u32, image::Rgba([p[2], p[1], p[0], 255]));
        }
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lick_finishes_on_release_and_does_not_loop() {
        let mut start = None;
        assert_eq!(play_once(&mut start, 0.0, 0.3, 1.0), None);
        assert_eq!(play_once(&mut start, 0.5, 1.2, 1.0), Some(0.0));
        assert_eq!(play_once(&mut start, 0.75, 0.0, 1.0), Some(0.25));
        assert_eq!(play_once(&mut start, 1.5, 1.0, 1.0), None);
        assert_eq!(play_once(&mut start, 2.0, 1.0, 1.0), None);
        assert_eq!(play_once(&mut start, 2.1, 0.0, 1.0), None);
        assert_eq!(play_once(&mut start, 2.2, 1.1, 1.0), Some(0.0));
    }

    #[test]
    fn trailing_motion_settles_and_resets_after_pause() {
        let mut tail = Tail { tip: [200.0, 100.0], time: 0.0 };
        let step = [240.0, 90.0];
        let lag = tail.bend(step, 0.03, 100.0);
        assert!(lag[0] < 0.0 && lag[1] > 0.0);
        assert!(tail.bend(step, 0.1, 100.0)[0].abs() < lag[0].abs());
        assert_eq!(tail.bend([500.0, 150.0], 1.0, 100.0), [0.0, 0.0]);
    }

    /// The two cheeks, forehead and chin of a head turned by `degrees` towards the right of the picture.
    fn axes(degrees: f32, tilt: f32) -> Axes {
        let (s, c) = degrees.to_radians().sin_cos();
        let (ts, tc) = tilt.to_radians().sin_cos();
        let spin = |p: Point| [p[0] * tc - p[1] * ts, p[0] * ts + p[1] * tc, p[2]];
        let mut points = vec![[0.0; 3]; crate::tracker::LANDMARKS];
        points[454] = spin([100.0 * c, 0.0, 100.0 * s]);
        points[234] = spin([-100.0 * c, 0.0, -100.0 * s]);
        points[10] = spin([0.0, -120.0, 0.0]);
        points[152] = spin([0.0, 120.0, 0.0]);
        Axes::from_points(&points, 200.0)
    }

    #[test]
    fn yaw_is_positive_to_the_right() {
        for angle in [-40.0, -10.0, 0.0, 25.0, 45.0] {
            assert!((axes(angle, 0.0).yaw() - angle).abs() < 0.1);
        }
    }

    #[test]
    fn billboards_keep_size_and_tilt() {
        let b = axes(30.0, 20.0).billboard();
        assert!((b.right[0].hypot(b.right[1]) - 200.0).abs() < 0.1 && b.right[2] == 0.0);
        assert!((b.right[1].atan2(b.right[0]).to_degrees() - 20.0).abs() < 0.1);
    }

    /// A drawn face turned in space, wearing effects made of solid objects. For a look by eye: target/turned.
    #[test]
    fn effects_follow_a_turned_head() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let gpu = Gpu::new().expect("gpu");
        let image = image::open(root.join("tests/data/neutral.png")).expect("picture").into_rgba8();
        let camera = gpu.sampled(WIDTH, HEIGHT, BGRA).expect("texture");
        let bytes: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        gpu.lock().upload(&camera, None, &bytes, WIDTH * 4);
        let out = root.join("../target/turned");
        std::fs::create_dir_all(&out).expect("folder");
        let mut renderer = Renderer::new(&gpu).expect("renderer");
        for id in ["dog", "puppy", "cat", "flowers", "king", "disguise", "sunglasses", "gentleman", "hearts", "slime", "potato", "alien", "popcat", "pickle", "banana", "jellyfish", "no-nose", "big-mouth", "pizza"] {
            renderer.set_effect(Some(Effect::load(&root.join("../assets/effects").join(id)).expect(id))).expect(id);
            for angle in [-30.0_f32, 30.0] {
                renderer.reset();
                renderer.process(&camera, 0.0).expect("process");
                let mut face = renderer.tracker.update(&mut renderer.cropper, W, H, 0.03, true).expect("track")[0].clone();
                let flat = renderer.mesh.vertices(&face);
                let middle = [0, 1, 2].map(|a| (face.points[234][a] + face.points[454][a]) / 2.0);
                let (sin, cos) = angle.to_radians().sin_cos();
                for p in &mut face.points {
                    let (x, z) = (p[0] - middle[0], p[2] - middle[2]);
                    (p[0], p[2]) = (middle[0] + x * cos - z * sin, middle[2] + x * sin + z * cos);
                }
                // The same picture, moved onto the turned mesh.
                let mut turned = renderer.mesh.vertices(&face);
                for (t, f) in turned.iter_mut().zip(&flat) {
                    t.uv = f.pos;
                }
                let shown = renderer.mesh.visible(&face);
                let copy = gpu.target(WIDTH, HEIGHT, BGRA).expect("copy");
                gpu.lock().copy(&copy, &renderer.base);
                gpu.lock().copy(&renderer.frames[renderer.current], &renderer.base);
                renderer.draw(&copy, BlendMode::Normal, [1.0; 3], 1.0, &turned, &shown).expect("draw");
                gpu.lock().copy(&renderer.base, &renderer.frames[renderer.current]);
                let active = renderer.active.take().expect("active");
                renderer.layers(&active, &[face], 0.03).expect("layers");
                renderer.active = Some(active);
                to_image(&gpu, &renderer.frames[renderer.current]).expect("read").save(out.join(format!("{id}{angle:+}.png"))).expect("save");
            }
        }
    }
}
