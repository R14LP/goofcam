//! The preview, and working on the effect directly in it.

use egui::{Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use goofcam::effect::Anchor;
use goofcam::painter::{PREVIEW, SOFT};
use goofcam::render::studio::{along_face, corners, spot};
use goofcam::render::{HEIGHT, WIDTH};
use goofcam::tracker::Face;
use serde_json::{Value, json};

use crate::doc::{hidden, number};
use crate::panels::{ACCENT, FAINT, WARN};
use crate::{Editor, Tool};

const SIZE: Vec2 = vec2(WIDTH as f32, HEIGHT as f32);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape2 {
    Sprite,
    Part,
    Erase,
    Warp,
}

/// Something in the picture that can be taken hold of.
struct Grip {
    layer: usize,
    /// JSON pointer to its settings.
    at: String,
    shape: Shape2,
    /// In picture pixels. For a warp point: the box around its circle.
    corners: [[f32; 2]; 4],
    middle: [f32; 2],
    /// Where a moved warp point pulls to.
    pull: Option<[f32; 2]>,
}

pub struct Drag {
    at: String,
    shape: Shape2,
    resize: bool,
    /// The settings and the pointer when it began.
    start: Value,
    from: [f32; 2],
    middle: [f32; 2],
}

/// Between the picture's pixels and the screen.
#[derive(Clone, Copy)]
pub struct Map {
    origin: Pos2,
    scale: f32,
    mirror: bool,
}

impl Map {
    fn out(&self, p: [f32; 2]) -> Pos2 {
        self.origin + vec2(if self.mirror { SIZE.x - p[0] } else { p[0] }, p[1]) * self.scale
    }
    fn back(&self, p: Pos2) -> [f32; 2] {
        let v = (p - self.origin) / self.scale;
        [if self.mirror { SIZE.x - v.x } else { v.x }, v.y]
    }
}

pub fn anchor(value: &Value) -> Option<Anchor> {
    let point = |v: &Value| v.as_u64().map(|n| n as usize).filter(|n| *n < goofcam::tracker::LANDMARKS);
    match value {
        Value::Array(list) if !list.is_empty() => list.iter().map(point).collect::<Option<Vec<_>>>().map(Anchor::Middle),
        one => point(one).map(Anchor::One),
    }
}

fn float(v: &Value, key: &str, missing: f32) -> f32 {
    v.get(key).and_then(Value::as_f64).map_or(missing, |n| n as f32)
}

fn floats<const N: usize>(v: &Value, key: &str) -> [f32; N] {
    let list = v.get(key).and_then(Value::as_array);
    std::array::from_fn(|i| list.and_then(|l| l.get(i)).and_then(Value::as_f64).unwrap_or(0.0) as f32)
}

fn stretched(face: &Face, v: &Value) -> [f32; 2] {
    let [w, h] = floats::<2>(v, "size");
    let more = v.get("stretch").and_then(Value::as_array).and_then(|l| Some([l.first()?.as_u64()? as usize, l.get(1)?.as_u64()? as usize])).filter(|l| l.iter().all(|i| *i < goofcam::tracker::LANDMARKS));
    let more = more.map_or(0.0, |[a, b]| (0..3).map(|i| (face.points[a][i] - face.points[b][i]).powi(2)).sum::<f32>().sqrt() / face.width().max(1.0));
    [w, h + more]
}

fn inside(p: Pos2, c: &[Pos2; 4]) -> bool {
    let side = |a: Pos2, b: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let s: [f32; 4] = std::array::from_fn(|i| side(c[i], c[(i + 1) % 4]));
    s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
}

fn dot(paint: &Painter, p: Pos2, r: f32, color: Color32) {
    paint.circle(p, r, color, Stroke::new(1.5, Color32::from_black_alpha(190)));
}

impl Editor {
    /// Width divided by height of one frame of a sprite.
    fn aspect(&self, layer: &Value) -> Option<f32> {
        let Ok(texture) = self.images.get(layer.get("texture")?.as_str()?)? else { return None };
        let frames = float(layer, "frames", 1.0).max(1.0) as u32;
        let columns = layer.get("columns").and_then(Value::as_u64).map_or(frames, |c| c as u32).max(1);
        Some(texture.width as f32 * frames.div_ceil(columns) as f32 / (texture.height as f32 * columns as f32))
    }

    fn grips(&self, i: usize, face: &Face) -> Vec<Grip> {
        let Some(layer) = self.doc.as_ref().and_then(|d| d.layers().get(i)) else { return Vec::new() };
        let boxed = |at: String, shape, corners: [[f32; 2]; 4]| Grip { layer: i, at, shape, middle: [0, 1].map(|a| corners.iter().map(|c| c[a]).sum::<f32>() / 4.0), corners, pull: None };
        let list = |key: &str| layer.get(key).and_then(Value::as_array).into_iter().flatten().enumerate();
        match layer.get("type").and_then(Value::as_str) {
            Some("sprite") => {
                let (Some(at), Some(aspect)) = (layer.get("at").and_then(anchor), self.aspect(layer)) else { return Vec::new() };
                let width = float(layer, "width", 1.0);
                let billboard = layer.get("billboard").and_then(Value::as_bool).unwrap_or(false);
                vec![boxed(format!("/layers/{i}"), Shape2::Sprite, corners(face, &at, floats(layer, "offset"), [width, width / aspect], billboard))]
            }
            Some("warp") => list("points")
                .filter_map(|(n, p)| {
                    let at = anchor(p.get("at")?)?;
                    let middle = spot(face, &at, [0.0; 3]);
                    let r = float(p, "radius", 0.3) * face.width();
                    let shift: [f32; 2] = floats(p, "shift");
                    Some(Grip {
                        layer: i,
                        at: format!("/layers/{i}/points/{n}"),
                        shape: Shape2::Warp,
                        corners: [[-r, -r], [r, -r], [r, r], [-r, r]].map(|c| [middle[0] + c[0], middle[1] + c[1]]),
                        middle,
                        pull: (shift != [0.0; 2]).then(|| spot(face, &at, [shift[0], shift[1], 0.0])),
                    })
                })
                .collect(),
            Some("faceParts") => {
                let erased = list("erase").filter_map(|(n, p)| {
                    let [x, y] = floats(p, "shift");
                    Some(boxed(format!("/layers/{i}/erase/{n}"), Shape2::Erase, corners(face, &anchor(p.get("at")?)?, [x, y, 0.0], stretched(face, p), false)))
                });
                let parts = list("parts").filter_map(|(n, p)| {
                    let to = p.get("to").and_then(anchor).or_else(|| anchor(p.get("at")?))?;
                    let ([x, y], scale, size) = (floats(p, "shift"), float(p, "scale", 1.0), stretched(face, p));
                    if p.get("screen").is_some_and(Value::is_array) {
                        let [u, v, w] = floats::<3>(p, "screen");
                        let unit = w * SIZE.y;
                        let (cx, cy, half) = (u * SIZE.x + x * unit, v * SIZE.y + y * unit, [size[0] * scale * unit / 2.0, size[1] * scale * unit / 2.0]);
                        return Some(boxed(format!("/layers/{i}/parts/{n}"), Shape2::Part, [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|c| [cx + c[0] * half[0], cy + c[1] * half[1]])));
                    }
                    Some(boxed(format!("/layers/{i}/parts/{n}"), Shape2::Part, corners(face, &to, [x, y, float(p, "depth", 0.0)], [size[0] * scale, size[1] * scale], false)))
                });
                erased.chain(parts).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Where a layer can be taken hold of on screen: its middle and its size handle.
    pub fn handle_places(&self, layer: usize) -> Option<[Pos2; 2]> {
        let grip = self.grips(layer, self.posed.first()?).into_iter().next()?;
        let map = self.map?;
        Some([map.out(grip.middle), map.out(grip.corners[2])])
    }

    pub(crate) fn canvas(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        let paint = ui.painter_at(area);
        if self.filled {
            paint.image(SOFT, area, Rect::from_min_max(pos2(0.1, 0.2), pos2(0.9, 0.8)), Color32::from_gray(48));
        }

        let fit = ((area.width() - 24.0) / SIZE.x).min((area.height() - 24.0) / SIZE.y).max(0.05);
        if response.hovered() {
            let (turned, over) = ui.input(|i| (i.smooth_scroll_delta().y, i.pointer.hover_pos()));
            if turned != 0.0 && let Some(over) = over {
                let before = self.zoom;
                self.zoom = (self.zoom * (turned / 240.0).exp()).clamp(1.0, 8.0);
                // The place under the pointer stays where it is.
                let from = over - area.center() - self.pan;
                self.pan -= from * (self.zoom / before - 1.0);
            }
        }
        if response.dragged_by(PointerButton::Middle) || response.dragged_by(PointerButton::Secondary) {
            self.pan += response.drag_delta();
        }
        if self.zoom <= 1.0 {
            self.pan = Vec2::ZERO;
        }
        let scale = fit * self.zoom;
        let mirror = self.mirrored();
        let map = Map { origin: area.center() + self.pan - SIZE * scale / 2.0, scale, mirror };
        self.map = Some(map);
        let rect = Rect::from_min_size(map.origin, SIZE * scale);
        paint.add(egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 1, color: Color32::from_black_alpha(120) }.as_shape(rect, 3.0));
        if !self.filled {
            return self.no_picture(ui, &paint, area);
        }
        let (left, right) = if mirror { (1.0, 0.0) } else { (0.0, 1.0) };
        paint.image(PREVIEW, rect, Rect::from_min_max(pos2(left, 0.0), pos2(right, 1.0)), Color32::WHITE);
        paint.rect_stroke(rect, 0.0, Stroke::new(1.0, goofcam::ui::LINE), egui::StrokeKind::Outside);
        let people = self.doc.as_ref().map_or(1, |d| if d.layers().iter().any(|l| l["type"] == "faceSwap" && !hidden(l)) { 2 } else { 1 });
        if people == 2 && self.tracked.len() == 1 {
            paint.text(rect.center_bottom() - vec2(0.0, 24.0), Align2::CENTER_CENTER, self.t(("This one needs two people in the picture", "Bu efekt için görüntüde iki kişi gerekli")), FontId::proportional(15.0), WARN);
        }

        let Some(face) = self.posed.first().cloned() else {
            if self.tracked.is_empty() {
                paint.text(rect.center_bottom() - vec2(0.0, 24.0), Align2::CENTER_CENTER, self.t(("Looking for your face…", "Yüzün aranıyor…")), FontId::proportional(15.0), WARN);
            }
            return;
        };
        if self.compare {
            return;
        }
        match self.tool.clone() {
            Tool::Pick { at, key } => self.pick(ui, &paint, &response, map, &face, &at, &key),
            Tool::Brush if self.layer_type() == Some("faceTexture") => self.brush_on(ui, &paint, &response, map, &face),
            _ => self.handles(ui, &paint, &response, map, &face),
        }
    }

    /// Tells what is going on while there is no camera picture.
    fn no_picture(&mut self, ui: &mut Ui, paint: &Painter, area: Rect) {
        let (head, more) = match &self.camera_problem {
            Some(e) => (self.t(("The camera cannot be used right now", "Kamera şu an kullanılamıyor")), format!("{}\n{e}", self.t(("Another program may have it. Trying again…", "Başka bir program kullanıyor olabilir. Yeniden deneniyor…")))),
            None => (self.t(("Starting your camera…", "Kameran açılıyor…")), String::new()),
        };
        let c = area.center();
        paint.text(c - vec2(0.0, 30.0), Align2::CENTER_CENTER, head, FontId::proportional(20.0), Color32::WHITE);
        let galley = paint.layout(more, FontId::proportional(13.5), FAINT, area.width() - 60.0);
        let place = pos2(c.x - galley.size().x / 2.0, c.y - 8.0);
        paint.galley(place, galley, FAINT);
        let button = Rect::from_center_size(c + vec2(0.0, 62.0), vec2(220.0, 38.0));
        if self.camera_problem.is_some() && ui.put(button, egui::Button::new(self.t(("Use a photo instead…", "Onun yerine fotoğraf kullan…")))).clicked() {
            self.requests.push(crate::Request::Files(crate::Purpose::Photo));
        }
    }

    // ---- choosing face points ----

    #[allow(clippy::too_many_arguments)]
    fn pick(&mut self, ui: &Ui, paint: &Painter, response: &egui::Response, map: Map, face: &Face, at: &str, key: &str) {
        let chosen: Vec<usize> = match self.doc.as_ref().and_then(|d| d.value.pointer(at)?.get(key)).and_then(anchor) {
            Some(Anchor::One(i)) => vec![i],
            Some(Anchor::Middle(list)) => list,
            None => Vec::new(),
        };
        let screen = |i: usize| map.out([face.points[i][0], face.points[i][1]]);
        let near = response.hover_pos().and_then(|p| (0..face.points.len()).min_by(|a, b| screen(*a).distance_sq(p).total_cmp(&screen(*b).distance_sq(p))).filter(|i| screen(*i).distance(p) < 40.0));
        for i in 0..face.points.len() {
            let on = chosen.contains(&i);
            dot(paint, screen(i), if on { 5.0 } else { 2.2 }, if on { ACCENT } else { Color32::from_white_alpha(150) });
        }
        if let Some(i) = near {
            dot(paint, screen(i), 5.0, WARN);
            paint.text(screen(i) + vec2(10.0, -10.0), Align2::LEFT_BOTTOM, i.to_string(), FontId::proportional(14.0), Color32::WHITE);
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
        let text = self.t(("Click a point. Shift+click: the middle of several points. Esc: done", "Bir noktaya tıkla. Shift+tık: birkaç noktanın ortası. Esc: bitti"));
        let place = pos2(paint.clip_rect().center().x, paint.clip_rect().min.y + 22.0);
        let galley = paint.layout_no_wrap(text.into(), FontId::proportional(14.0), Color32::WHITE);
        paint.rect_filled(Rect::from_center_size(place, galley.size() + vec2(24.0, 12.0)), 14.0, Color32::from_black_alpha(200));
        paint.galley(place - galley.size() / 2.0, galley, Color32::WHITE);
        if response.clicked() && let Some(i) = near {
            let several = ui.input(|i| i.modifiers.shift);
            let mut list = if several { chosen } else { Vec::new() };
            if several && list.contains(&i) && list.len() > 1 {
                list.retain(|n| *n != i);
            } else if !list.contains(&i) {
                list.push(i);
            }
            if let Some(place) = self.doc.as_mut().and_then(|d| d.value.pointer_mut(at)) {
                place[key] = if let [one] = list[..] { json!(one) } else { json!(list) };
            }
            if !several {
                self.tool = Tool::Move;
            }
        }
    }

    // ---- painting ----

    fn brush_on(&mut self, ui: &Ui, paint: &Painter, response: &egui::Response, map: Map, face: &Face) {
        if let Some(p) = response.hover_pos().or(response.interact_pointer_pos()) {
            // About as large as the mark it leaves: the face fills most of the texture's width.
            let radius = (self.brush.size * face.width() * 1.05 / 2.0 * map.scale).max(2.0);
            paint.circle_stroke(p, radius, Stroke::new(3.0, Color32::from_black_alpha(120)));
            paint.circle_stroke(p, radius, Stroke::new(1.5, Color32::WHITE));
            ui.set_cursor_icon(CursorIcon::None);
            let held = ui.input(|i| i.pointer.primary_down());
            if held && (response.is_pointer_button_down_on() || self.stroke.is_some()) {
                let point = map.back(p);
                if let Some(uv) = self.posed.iter().find_map(|f| self.renderer.studio_uv(f, point)) {
                    let result = self.paint_to(uv);
                    self.report(result);
                }
            }
        }
        if self.stroke.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.end_stroke();
        }
    }

    // ---- moving things ----

    fn handles(&mut self, ui: &Ui, paint: &Painter, response: &egui::Response, map: Map, face: &Face) {
        let grips = self.selected.map_or_else(Vec::new, |i| self.grips(i, face));
        let pointer = response.hover_pos().or(response.interact_pointer_pos());
        let screen = |g: &Grip| g.corners.map(|c| map.out(c));
        // The size handle: right lower corner, or the right edge of a circle.
        let knob = |g: &Grip| if g.shape == Shape2::Warp { map.out(g.middle) + vec2((g.corners[1][0] - g.middle[0]) * map.scale, 0.0) } else { screen(g)[2] };
        let touched = |g: &Grip, p: Pos2| if g.shape == Shape2::Warp { map.out(g.middle).distance(p) < 14.0 } else { inside(p, &screen(g)) };
        let hot = pointer.and_then(|p| grips.iter().rev().find(|g| knob(g).distance(p) < 11.0).map(|g| (g, true)).or_else(|| grips.iter().rev().find(|g| touched(g, p)).map(|g| (g, false))));

        if response.drag_started_by(PointerButton::Primary) {
            // Where the button went down, not where the pointer is by now.
            let from = ui.input(|i| i.pointer.press_origin());
            let hit = from.and_then(|p| grips.iter().rev().find(|g| knob(g).distance(p) < 11.0).map(|g| (g, true)).or_else(|| grips.iter().rev().find(|g| touched(g, p)).map(|g| (g, false))));
            self.drag = hit.zip(from).and_then(|((g, resize), p)| {
                let start = self.doc.as_ref()?.value.pointer(&g.at)?.clone();
                Some(Drag { at: g.at.clone(), shape: g.shape, resize, start, from: map.back(p), middle: g.middle })
            });
        }
        if response.clicked() && hot.is_none() && let Some(p) = pointer {
            // Another layer under the pointer, topmost first.
            let count = self.doc.as_ref().map_or(0, |d| d.layers().len());
            let shown = |i: &usize| self.doc.as_ref().is_some_and(|d| !hidden(&d.layers()[*i]));
            let other = (0..count).rev().filter(shown).flat_map(|i| self.grips(i, face)).find(|g| touched(g, p)).map(|g| g.layer);
            if let Some(i) = other {
                self.selected = Some(i);
                self.tab = crate::Tab::Layer;
                return;
            }
        }
        if let (Some(drag), Some(p)) = (&self.drag, response.interact_pointer_pos()) {
            let new = dragged(drag, map.back(p), face);
            if let Some(place) = self.doc.as_mut().and_then(|d| d.value.pointer_mut(&drag.at)) {
                *place = new;
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drag = None;
        }
        if let Some((_, resize)) = hot {
            ui.set_cursor_icon(if resize { CursorIcon::ResizeNwSe } else { CursorIcon::Grab });
        }
        if !self.guides {
            return;
        }
        for grip in &grips {
            let active = hot.is_some_and(|(g, _)| g.at == grip.at) || self.drag.as_ref().is_some_and(|d| d.at == grip.at);
            let color = match grip.shape {
                Shape2::Erase => WARN,
                _ => ACCENT,
            };
            let line = Stroke::new(if active { 2.5 } else { 1.5 }, color);
            if grip.shape == Shape2::Warp {
                let c = map.out(grip.middle);
                paint.circle_stroke(c, knob(grip).x - c.x, line);
                if let Some(to) = grip.pull {
                    paint.arrow(c, map.out(to) - c, Stroke::new(2.0, WARN));
                }
                dot(paint, c, 6.0, color);
            } else {
                paint.add(Shape::closed_line(screen(grip).to_vec(), line));
            }
            dot(paint, knob(grip), 6.0, Color32::WHITE);
        }
        if grips.is_empty() && self.selected.is_none() && self.doc.as_ref().is_some_and(|d| d.layers().is_empty()) {
            paint.text(paint.clip_rect().center_bottom() - vec2(0.0, 28.0), Align2::CENTER_CENTER, self.t(("Add a layer on the left, or drop a picture here", "Soldan katman ekle veya buraya bir resim bırak")), FontId::proportional(15.0), FAINT);
        }
    }
}

/// The settings after the pointer moved to `now`.
fn dragged(drag: &Drag, now: [f32; 2], face: &Face) -> Value {
    let mut new = drag.start.clone();
    if drag.resize {
        let far = |p: [f32; 2]| (p[0] - drag.middle[0]).hypot(p[1] - drag.middle[1]);
        let grow = (far(now) / far(drag.from).max(1.0)).clamp(0.02, 50.0);
        let scaled = |key, missing| number(f64::from(float(&drag.start, key, missing) * grow));
        match drag.shape {
            Shape2::Sprite => new["width"] = scaled("width", 1.0),
            Shape2::Warp => new["radius"] = number(f64::from((far(now) / face.width().max(1.0)).max(0.02))),
            Shape2::Part => new["scale"] = scaled("scale", 1.0),
            Shape2::Erase => new["size"] = Value::Array(floats::<2>(&drag.start, "size").iter().map(|v| number(f64::from(v * grow))).collect()),
        }
        return new;
    }
    if drag.start.get("screen").is_some_and(Value::is_array) {
        let mut place = floats::<3>(&drag.start, "screen");
        for (a, whole) in [SIZE.x, SIZE.y].into_iter().enumerate() {
            place[a] = (place[a] + (now[a] - drag.from[a]) / whole).clamp(0.0, 1.0);
        }
        new["screen"] = Value::Array(place.into_iter().map(|v| number(f64::from(v))).collect());
        return new;
    }
    let by = along_face(face, [now[0] - drag.from[0], now[1] - drag.from[1]]);
    let moved = |mut list: Vec<f32>| {
        list[0] += by[0];
        list[1] += by[1];
        Value::Array(list.into_iter().map(|v| number(f64::from(v))).collect())
    };
    if drag.shape == Shape2::Sprite {
        new["offset"] = moved(floats::<3>(&drag.start, "offset").to_vec());
    } else {
        new["shift"] = moved(floats::<2>(&drag.start, "shift").to_vec());
    }
    new
}
