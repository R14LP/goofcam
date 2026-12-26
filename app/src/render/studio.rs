//! What the effect editor needs beyond plain rendering: a head that can be posed,
//! and the way from the picture back to places on the face. The program itself uses none of this.

use super::*;

/// How the editor bends the tracked face, to try an effect without acting it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// Degrees; positive looks to the right of the picture.
    pub yaw: f32,
    /// Degrees; positive looks up.
    pub pitch: f32,
    /// Index in `EXPRESSIONS` and the strength it gets instead of the measured one.
    pub expressions: Vec<(usize, f32)>,
}

impl Pose {
    fn turned(&self) -> bool {
        self.yaw != 0.0 || self.pitch != 0.0
    }

    fn apply(&self, face: &mut Face) {
        for &(i, strength) in &self.expressions {
            face.expressions[i] = strength;
        }
        if !self.turned() {
            return;
        }
        let middle = [0, 1, 2].map(|a| (face.points[234][a] + face.points[454][a]) / 2.0);
        let ((sy, cy), (sp, cp)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        for p in &mut face.points {
            let [x, y, z] = [0, 1, 2].map(|a| p[a] - middle[a]);
            let (y, z) = (y * cp + z * sp, z * cp - y * sp);
            *p = [middle[0] + x * cy - z * sy, middle[1] + y, middle[2] + x * sy + z * cy];
        }
    }
}

impl Renderer {
    /// Finds the faces of a picture, whatever the effect needs. A still picture wants a few `rounds`.
    pub fn studio_faces(&mut self, camera: &Texture, time: f64, rounds: u32) -> Result<Vec<Face>> {
        self.fit(camera)?;
        let mut faces = Vec::new();
        for i in 0..rounds.max(1) {
            faces = self.tracker.update(&mut self.cropper, W, H, time + f64::from(i) / 30.0, true)?.to_vec();
        }
        Ok(faces)
    }

    /// Takes a changed effect without starting its animations over. `images` belong to its layers, in order.
    pub fn studio_effect(&mut self, effect: Effect, images: Vec<Option<Texture>>) -> Result<()> {
        if !effect.needs_segmentation() {
            self.segmenter = None;
        } else if self.segmenter.is_none() {
            self.segmenter = Some(Segmenter::new(&self.gpu)?);
        }
        // Animation states belong to layers by number, so they are only kept while those stay the same.
        if self.active.as_ref().is_none_or(|a| a.effect.file.layers.len() != effect.file.layers.len()) {
            self.studio_restart();
        }
        self.clean_mosh();
        self.switches = effect.mosh_mode().map_or([false; 3], |m| m.switches());
        self.active = Some(Active { effect, images });
        Ok(())
    }

    /// Triggered animations start over with the next frame.
    pub fn studio_restart(&mut self) {
        self.clean_mosh();
        self.fired.clear();
        self.pinned.clear();
        self.tails.clear();
    }

    /// Draws the effect on known faces and returns the picture with the faces as posed.
    pub fn studio_frame(&mut self, camera: &Texture, faces: &[Face], pose: &Pose, time: f64) -> Result<(Texture, Vec<Face>)> {
        self.fit(camera)?;
        let mut posed = faces.to_vec();
        posed.iter_mut().for_each(|f| pose.apply(f));
        if pose.turned() {
            self.turn(faces, &posed)?;
        }
        let Some(active) = self.active.take() else { return Ok((self.base.clone(), posed)) };
        let shown = if active.effect.needs_face() { &posed[..] } else { &[] };
        let result = self.layers(&active, shown, time);
        self.active = Some(active);
        result?;
        Ok((self.frames[self.current].clone(), posed))
    }

    /// The picture as the effect gets it.
    pub fn studio_plain(&mut self, camera: &Texture) -> Result<Texture> {
        self.fit(camera)?;
        Ok(self.base.clone())
    }

    fn fit(&mut self, camera: &Texture) -> Result<()> {
        let (w, h) = (camera.width as f32, camera.height as f32);
        self.gpu.lock().pass(&self.base, Ps::crop, &[camera], &Roi::cover((w, h), (W, H)).uv_rows(w, h))
    }

    /// Redraws the faces of the picture where the pose puts them.
    fn turn(&mut self, from: &[Face], to: &[Face]) -> Result<()> {
        let (source, target) = (&self.frames[1], &self.frames[0]);
        {
            let gpu = self.gpu.lock();
            gpu.copy(source, &self.base);
            gpu.copy(target, &self.base);
        }
        for (from, to) in from.iter().zip(to) {
            let mut vertices = self.mesh.vertices(to);
            for (v, p) in vertices.iter_mut().zip(&from.points) {
                v.uv = [p[0] / W, p[1] / H];
            }
            self.gpu.lock().mesh(target, Ps::texture, &[source], &[[1.0; 4]], Blend::Normal, &vertices, &self.mesh.visible(to))?;
        }
        self.gpu.lock().copy(&self.base, target);
        Ok(())
    }

    /// Where a point of the picture lies on a face texture, from 0 to 1.
    pub fn studio_uv(&self, face: &Face, point: [f32; 2]) -> Option<[f32; 2]> {
        let at = |i: u32| face.points[i as usize];
        self.mesh.visible(face).chunks_exact(3).find_map(|t| {
            let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
            let cross = |p: Point, q: Point, r: [f32; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
            let whole = cross(a, b, [c[0], c[1]]);
            if whole.abs() < 1e-6 {
                return None;
            }
            let (u, v, w) = (cross(b, c, point) / whole, cross(c, a, point) / whole, cross(a, b, point) / whole);
            (u >= 0.0 && v >= 0.0 && w >= 0.0).then(|| {
                let [p, q, r] = [t[0], t[1], t[2]].map(|i| self.mesh.uv[i as usize]);
                [0, 1].map(|k| p[k] * u + q[k] * v + r[k] * w)
            })
        })
    }

    /// The edges of the face texture's triangles, from 0 to 1, for a drawing template.
    pub fn studio_lines(&self) -> Vec<[[f32; 2]; 2]> {
        let mut edges: Vec<(u32, u32)> = self.mesh.indices.chunks_exact(3).flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
        edges.sort_unstable();
        edges.dedup();
        edges.into_iter().map(|(a, b)| [self.mesh.uv[a as usize], self.mesh.uv[b as usize]]).collect()
    }
}

/// Where an anchor sits in the picture, in pixels.
pub fn spot(face: &Face, at: &Anchor, shift: [f32; 3]) -> [f32; 2] {
    Axes::new(face).at(anchor(face, at), shift[0], shift[1], shift[2])
}

/// Turns a movement in the picture into one along the face's own axes, in face widths.
pub fn along_face(face: &Face, delta: [f32; 2]) -> [f32; 2] {
    let axes = Axes::new(face);
    let (r, d) = (axes.right, axes.down);
    let det = r[0] * d[1] - r[1] * d[0];
    if det.abs() < 1.0 {
        return [0.0; 2];
    }
    [(delta[0] * d[1] - delta[1] * d[0]) / det, (r[0] * delta[1] - r[1] * delta[0]) / det]
}

/// The corners of a box on the face: left top, right top, right bottom, left bottom, in pixels.
/// `billboard` keeps it facing the viewer, as sprites with that option do.
pub fn corners(face: &Face, at: &Anchor, shift: [f32; 3], size: [f32; 2], billboard: bool) -> [[f32; 2]; 4] {
    let axes = Axes::new(face);
    let place = axes.point(anchor(face, at), shift[0], shift[1], shift[2]);
    let axes = if billboard { axes.billboard() } else { axes };
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| axes.at(place, x * size[0], y * size[1], 0.0))
}

/// Degrees the face looks to the right of the picture.
pub fn yaw(face: &Face) -> f32 {
    Axes::new(face).yaw()
}
