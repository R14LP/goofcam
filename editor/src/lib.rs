//! Goofcam's effect editor: everything except the window itself, so tests can run it unseen.

mod canvas;
pub mod doc;
pub mod files;
pub mod paint;
mod panels;
pub mod schema;
mod source;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result};
use egui::TextureHandle;
use goofcam::capture::CameraInfo;
use goofcam::effect::{self, Effect};
use goofcam::gpu::{BGRA, Gpu, Texture};
use goofcam::render::studio::Pose;
use goofcam::render::{BACKDROP, HEIGHT, Renderer, WIDTH, to_image};
use goofcam::tracker::{EXPRESSIONS, Face};
use image::RgbaImage;
use serde_json::{Value, json};

use doc::{Doc, Picture, hidden};
use paint::Brush;
use schema::{Kind, Template, Text};
pub use source::{Source, preferred};

/// Between two tries to open a camera that is not free.
const CAMERA_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// What the window has to do for the editor.
#[derive(Debug, PartialEq)]
pub enum Request {
    /// Ask for files, then call `chosen` with the same purpose.
    Files(Purpose),
    ShowFolder(PathBuf),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    /// Fills the picture field `key` of the object at this JSON pointer.
    Picture { at: String, key: String },
    /// A new layer of a kind, from a picture.
    Layer(&'static str),
    /// A photo to try the effect on.
    Photo,
    Package,
    /// Where to write; the text is a suggested file name.
    Export(String),
    Template(String),
}

/// What waits for the answer about unsaved changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Close,
    Start,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Tool {
    #[default]
    Move,
    /// Choosing face points for the field `key` of the object at this JSON pointer.
    Pick { at: String, key: String },
    Brush,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tab {
    #[default]
    Layer,
    About,
    Json,
}

struct Notice {
    text: String,
    bad: bool,
    since: Instant,
}

struct Stroke {
    name: String,
    before: Arc<RgbaImage>,
    cover: Vec<f32>,
    last: [f32; 2],
}

pub struct Editor {
    pub turkish: bool,
    gpu: Arc<Gpu>,
    renderer: Renderer,
    /// The finished picture on screen, and a soft copy of it.
    pub preview: Texture,
    pub soft: Texture,
    pub doc: Option<Doc>,
    /// Where own effects are kept.
    root: PathBuf,
    own: Vec<Effect>,
    built_in: Vec<Effect>,
    cards: HashMap<PathBuf, Option<TextureHandle>>,

    source: Source,
    cameras: Vec<CameraInfo>,
    /// The chosen webcam's device path.
    camera: Option<String>,
    feed: Option<source::Feed>,
    /// Why there is no camera picture. It is tried again from time to time.
    camera_problem: Option<String>,
    camera_retry: Instant,
    /// Whether anybody can see the window; the webcam is off otherwise.
    visible: bool,
    /// Shows the camera like a mirror. Only the view, never the effect.
    pub mirror: bool,
    /// There is a picture to work on.
    filled: bool,
    wake: Arc<dyn Fn() + Send + Sync>,
    picture: Texture,
    tracked: Vec<Face>,
    posed: Vec<Face>,
    pub pose: Pose,

    /// Pictures of the effect on the GPU by name, or why one cannot be used.
    images: HashMap<String, std::result::Result<Texture, String>>,
    thumbs: HashMap<String, TextureHandle>,
    /// Pictures the brush has touched.
    painted: HashMap<String, Arc<RgbaImage>>,
    applied: Option<Value>,
    stale: bool,
    pub problem: Option<String>,
    /// Layers the program would refuse.
    bad: Vec<usize>,

    pub selected: Option<usize>,
    pub tool: Tool,
    pub brush: Brush,
    pub tab: Tab,
    stroke: Option<Stroke>,
    drag: Option<canvas::Drag>,
    playing: bool,
    compare: bool,
    guides: bool,
    zoom: f32,
    pan: egui::Vec2,
    /// Where the preview was last drawn.
    map: Option<canvas::Map>,
    time: f64,
    clock: f64,
    last: Instant,
    texts: HashMap<String, (String, Value)>,
    notice: Option<Notice>,
    asking: Option<Next>,
    requests: Vec<Request>,
}

impl Editor {
    /// `wake` is called from another thread when a new camera picture is there.
    pub fn new(gpu: &Arc<Gpu>, turkish: bool, root: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let mut editor = Self {
            turkish,
            renderer: Renderer::new(gpu)?,
            preview: gpu.target(WIDTH, HEIGHT, BGRA)?,
            soft: gpu.target(BACKDROP.0, BACKDROP.1, BGRA)?,
            doc: None,
            root,
            own: Vec::new(),
            built_in: effect::load_all(&files::built_in()).0,
            cards: HashMap::new(),
            source: Source::Camera,
            cameras: Vec::new(),
            camera: None,
            feed: None,
            camera_problem: None,
            camera_retry: Instant::now(),
            visible: true,
            mirror: false,
            filled: false,
            wake: Arc::new(wake),
            picture: gpu.target(WIDTH, HEIGHT, BGRA)?,
            tracked: Vec::new(),
            posed: Vec::new(),
            pose: Pose::default(),
            images: HashMap::new(),
            thumbs: HashMap::new(),
            painted: HashMap::new(),
            applied: None,
            stale: true,
            problem: None,
            bad: Vec::new(),
            selected: None,
            tool: Tool::Move,
            brush: Brush::default(),
            tab: Tab::Layer,
            stroke: None,
            drag: None,
            playing: true,
            compare: false,
            guides: true,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            map: None,
            time: 0.0,
            clock: 0.0,
            last: Instant::now(),
            texts: HashMap::new(),
            notice: None,
            asking: None,
            requests: Vec::new(),
            gpu: gpu.clone(),
        };
        editor.list_own();
        Ok(editor)
    }

    pub fn t(&self, text: Text) -> &'static str {
        if self.turkish { text.1 } else { text.0 }
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.notice = Some(Notice { text: text.into(), bad, since: Instant::now() });
    }

    /// Tells about a failure and goes on.
    pub fn report<T>(&mut self, result: Result<T>) -> Option<T> {
        result.map_err(|e| self.say(format!("{e:#}"), true)).ok()
    }

    fn list_own(&mut self) {
        self.own = effect::load_all(&self.root).0;
        self.cards.clear();
    }

    // ---- effects ----

    fn show_doc(&mut self, doc: Option<Doc>) {
        self.selected = doc.as_ref().and_then(|d| d.layers().len().checked_sub(1));
        self.doc = doc;
        self.tool = Tool::Move;
        self.tab = if self.selected.is_some() || self.doc.is_none() { Tab::Layer } else { Tab::About };
        (self.stroke, self.drag, self.applied, self.problem) = (None, None, None, None);
        self.images.clear();
        self.thumbs.clear();
        self.painted.clear();
        self.texts.clear();
        self.bad.clear();
        self.pose = Pose::default();
        (self.zoom, self.pan, self.time) = (1.0, egui::Vec2::ZERO, 0.0);
        self.stale = true;
    }

    pub fn start_from(&mut self, template: &Template) {
        let made = files::from_template(template);
        if let Some(doc) = self.report(made) {
            self.show_doc(Some(doc));
            if self.layer_type() == Some("faceTexture") {
                self.tool = Tool::Brush;
            }
        }
    }

    /// Opens a folder or a package. `copy` starts a new effect from it.
    pub fn open(&mut self, path: &Path, copy: bool) {
        let opened = if path.is_file() {
            std::fs::File::open(path).map_err(anyhow::Error::from).and_then(|f| files::install(f, &self.root)).and_then(|dir| files::open(&dir, false))
        } else {
            files::open(path, copy)
        };
        if let Some(doc) = self.report(opened) {
            self.show_doc(Some(doc));
        }
    }

    pub fn save(&mut self) -> Option<PathBuf> {
        let result = self.write();
        let folder = self.report(result)?;
        self.list_own();
        self.say(self.t(("Saved. Goofcam shows it under Your Effects", "Kaydedildi. Goofcam'de Kendi Efektlerin altında çıkar")), false);
        Some(folder)
    }

    fn write(&mut self) -> Result<PathBuf> {
        self.end_stroke();
        let nameless = self.t(("Give the effect a name first", "Önce efekte bir ad ver"));
        let broken = self.t(("One layer has a mistake, see the red mark", "Bir katmanda hata var, kırmızı işarete bak"));
        let unfinished = self.t(("One layer has no picture yet", "Bir katmanın resmi henüz yok"));
        self.apply();
        let doc = self.doc.as_mut().context("nothing to save")?;
        let names = ["en", "tr"].map(|k| doc.value["name"][k].as_str().unwrap_or_default().trim().to_owned());
        let Some(any) = names.iter().find(|n| !n.is_empty()).cloned() else {
            self.tab = Tab::About;
            anyhow::bail!(nameless);
        };
        if let Some(&i) = self.bad.first() {
            self.selected = Some(i);
            anyhow::bail!(broken);
        }
        if let Some(i) = doc.layers().iter().position(|l| !complete(l)) {
            self.selected = Some(i);
            anyhow::bail!(unfinished);
        }
        // The program wants both languages.
        for (key, name) in ["en", "tr"].into_iter().zip(names) {
            doc.value["name"][key] = json!(if name.is_empty() { &any } else { &name });
        }
        if doc.value["_card"] == json!(true) {
            self.draw_card()?;
        }
        let doc = self.doc.as_mut().context("nothing to save")?;
        files::save(doc, &self.root)
    }

    /// Takes the pictures for the effect list. Always with a made-up person, never with the user's own face.
    fn draw_card(&mut self) -> Result<()> {
        let doc = self.doc.as_ref().context("nothing open")?;
        let (work, text) = (doc.work.clone(), doc.value["layers"].to_string());
        let two = text.contains("faceSwap");
        let pose = if text.contains("jawOpen") { 2 } else { usize::from(text.contains("mouthSmile")) };
        // A different person for each effect, but always the same one.
        let person = doc.name(false).bytes().map(usize::from).sum();
        let source = if two { Source::Pair } else { Source::Person(person, pose) };
        let picture = source::picture(&self.gpu, &source)?;
        self.renderer.reset();
        let faces = self.renderer.studio_faces(&picture, self.clock + 1.0, 12)?;
        self.clock += 2.0;
        self.renderer.studio_restart();
        let mut out = None;
        for i in 0..28 {
            out = Some(self.renderer.studio_frame(&picture, &faces, &Pose::default(), f64::from(i) / 30.0)?.0);
        }
        let drawn = to_image(&self.gpu, &out.context("picture")?)?;
        self.renderer.reset();
        self.renderer.studio_restart();
        self.stale = true;
        files::save_card(&work, &drawn)
    }

    // ---- what the window answers ----

    pub fn chosen(&mut self, purpose: Purpose, paths: Vec<PathBuf>) {
        let Some(first) = paths.first().cloned() else { return };
        match purpose {
            Purpose::Picture { at, key } => {
                let Some(work) = self.doc.as_ref().map(|d| d.work.clone()) else { return };
                let result = files::import(&work, &paths);
                if let (Some(new), Some(doc)) = (self.report(result), &mut self.doc)
                    && let Some(place) = doc.value.pointer_mut(&at)
                {
                    put_picture(place, &key, &new);
                }
            }
            Purpose::Layer(id) => {
                let Some(work) = self.doc.as_ref().map(|d| d.work.clone()) else { return };
                let result = files::import(&work, &paths);
                if let Some(new) = self.report(result) {
                    self.add_layer(id);
                    if let (Some(i), Some(doc)) = (self.selected, &mut self.doc) {
                        put_picture(&mut doc.layers_mut()[i], if id == "background" { "image" } else { "texture" }, &new);
                    }
                }
            }
            Purpose::Photo => {
                let result = self.set_source(Source::Photo(first));
                self.report(result);
            }
            Purpose::Package => self.open(&first, false),
            Purpose::Export(_) => {
                let done = self.doc.as_ref().and_then(|d| d.target.clone()).context("not saved yet").and_then(|folder| files::export(&folder, &first));
                if self.report(done).is_some() {
                    self.say(self.t(("Package written. Others can open it with this editor", "Paket yazıldı. Başkaları bu editörle açabilir")), false);
                }
            }
            Purpose::Template(_) => {
                let done = files::save_template(&first, &self.renderer.studio_lines());
                if self.report(done).is_some() {
                    self.say(self.t(("Template written. Draw on it, remove the lines, then choose it here", "Şablon yazıldı. Üstüne çiz, çizgileri sil, sonra burada seç")), false);
                }
            }
        }
    }

    /// Files dragged into the window.
    fn dropped(&mut self, paths: Vec<PathBuf>) {
        let Some(first) = paths.first() else { return };
        if first.is_dir() || first.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            if self.doc.as_ref().is_some_and(|d| d.dirty) {
                self.say(self.t(("Save this effect first", "Önce bu efekti kaydet")), true);
            } else {
                self.open(&first.clone(), false);
            }
            return;
        }
        if self.doc.is_none() {
            self.start_from(&schema::TEMPLATES[0]);
        }
        let field = self.selected.and_then(|i| {
            let layer = self.doc.as_ref()?.layers().get(i)?;
            let field = schema::kind(layer)?.fields.iter().find(|f| f.kind == Kind::Image)?;
            // An empty or stand-in picture is replaced; otherwise the file becomes a new layer.
            let now = layer.get(field.key).and_then(Value::as_str).unwrap_or_default();
            (now.is_empty() || now == "placeholder.png").then(|| (format!("/layers/{i}"), field.key.to_owned()))
        });
        self.chosen(field.map_or(Purpose::Layer("sprite"), |(at, key)| Purpose::Picture { at, key }), paths);
    }

    /// Asks before unsaved work is lost.
    pub fn leave(&mut self, next: Next) {
        self.end_stroke();
        if let Some(doc) = &mut self.doc {
            doc.settle();
            if doc.dirty {
                self.asking = Some(next);
                return;
            }
        }
        self.go(next);
    }

    fn go(&mut self, next: Next) {
        self.asking = None;
        match next {
            Next::Close => self.requests.push(Request::Close),
            Next::Start => {
                self.show_doc(None);
                self.list_own();
            }
        }
    }

    // ---- layers ----

    fn layer_type(&self) -> Option<&str> {
        self.doc.as_ref()?.layers().get(self.selected?)?.get("type")?.as_str()
    }

    pub fn add_layer(&mut self, id: &str) {
        let Some(doc) = &mut self.doc else { return };
        let Some(kind) = schema::LAYERS.iter().find(|l| l.id == id) else { return };
        let mut layer: Value = serde_json::from_str(kind.start).expect("checked by a test");
        if id == "faceTexture" {
            // Something to paint on right away.
            let name = (1..).map(|n| if n == 1 { "paint.png".to_owned() } else { format!("paint-{n}.png") }).find(|n| !doc.work.join(n).exists()).expect("endless");
            if RgbaImage::new(1024, 1024).save(doc.work.join(&name)).is_ok() {
                layer["texture"] = json!(name);
            }
        }
        let layers = doc.layers_mut();
        let i = self.selected.map_or(layers.len(), |i| (i + 1).min(layers.len()));
        layers.insert(i, layer);
        self.selected = Some(i);
        self.tab = Tab::Layer;
        self.tool = if id == "faceTexture" { Tool::Brush } else { Tool::Move };
    }

    fn remove_layer(&mut self, i: usize) {
        let Some(doc) = &mut self.doc else { return };
        let layers = doc.layers_mut();
        if i < layers.len() {
            layers.remove(i);
            self.selected = layers.len().checked_sub(1).map(|last| i.min(last));
            self.tool = Tool::Move;
        }
    }

    fn copy_layer(&mut self, i: usize) {
        let Some(doc) = &mut self.doc else { return };
        let layers = doc.layers_mut();
        if let Some(layer) = layers.get(i).cloned() {
            layers.insert(i + 1, layer);
            self.selected = Some(i + 1);
        }
    }

    fn move_layer(&mut self, from: usize, to: usize) {
        let Some(doc) = &mut self.doc else { return };
        let layers = doc.layers_mut();
        if from < layers.len() && to < layers.len() && from != to {
            let layer = layers.remove(from);
            layers.insert(to, layer);
            self.selected = Some(to);
        }
    }

    pub fn undo(&mut self, back: bool) {
        self.end_stroke();
        let Some(doc) = &mut self.doc else { return };
        let picture = doc.step(back, |name| self.painted.get(name).cloned());
        let count = doc.layers().len();
        self.selected = self.selected.filter(|&i| i < count).or(count.checked_sub(1));
        if let Some((name, image)) = picture {
            let result = self.put_painted(&name, image);
            self.report(result);
        }
    }

    // ---- painting ----

    /// The picture the brush works on, made paintable if needed.
    fn paintable(&mut self) -> Result<String> {
        let doc = self.doc.as_mut().context("nothing open")?;
        let i = self.selected.context("no layer")?;
        let name = doc.layers()[i]["texture"].as_str().unwrap_or_default().to_owned();
        if self.painted.contains_key(&name) {
            return Ok(name);
        }
        let image = if name.is_empty() { RgbaImage::new(1024, 1024) } else { effect::open_image(&doc.work.join(&name))? };
        // JPEG has no transparency.
        let new = if name.is_empty() || name.to_lowercase().ends_with(".jpg") || name.to_lowercase().ends_with(".jpeg") {
            (1..).map(|n| format!("paint-{n}.png")).find(|n| !doc.work.join(n).exists()).expect("endless")
        } else {
            name
        };
        if doc.layers()[i]["texture"] != json!(new) {
            image.save(doc.work.join(&new))?;
            doc.layers_mut()[i]["texture"] = json!(new);
        }
        self.painted.insert(new.clone(), Arc::new(image));
        Ok(new)
    }

    /// Continues the brush stroke to a place on the texture.
    pub fn paint_to(&mut self, uv: [f32; 2]) -> Result<()> {
        if self.stroke.is_none() {
            let name = self.paintable()?;
            if let Some(doc) = &mut self.doc {
                doc.settle();
            }
            let before = self.painted[&name].clone();
            self.stroke = Some(Stroke { cover: vec![0.0; (before.width() * before.height()) as usize], before, name, last: uv });
        }
        let stroke = self.stroke.as_mut().expect("just made");
        let picture = Arc::make_mut(self.painted.get_mut(&stroke.name).context("painted picture")?);
        // A jump across the face means that the pointer left it in between.
        let from = if (stroke.last[0] - uv[0]).hypot(stroke.last[1] - uv[1]) < 0.3 { stroke.last } else { uv };
        let changed = paint::stroke(picture, &stroke.before, &mut stroke.cover, &self.brush, from, uv);
        stroke.last = uv;
        if let (Some([x0, y0, x1, y1]), Some(Ok(texture))) = (changed, self.images.get(&stroke.name)) {
            let row = |y: u32| ((y * picture.width() + x0) * 4) as usize..((y * picture.width() + x1) * 4) as usize;
            let bytes: Vec<u8> = (y0..y1).flat_map(|y| picture.as_raw()[row(y)].iter().copied()).collect();
            self.gpu.lock().upload(texture, Some([x0, y0, x1, y1]), &bytes, (x1 - x0) * 4);
        }
        self.stale = true;
        Ok(())
    }

    pub fn end_stroke(&mut self) {
        let Some(stroke) = self.stroke.take() else { return };
        let Some(doc) = &mut self.doc else { return };
        let done = self.painted[&stroke.name].save(doc.work.join(&stroke.name)).map_err(anyhow::Error::from);
        doc.painted((stroke.name.clone(), stroke.before));
        self.thumbs.remove(&stroke.name);
        self.report(done);
    }

    fn put_painted(&mut self, name: &str, image: Arc<RgbaImage>) -> Result<()> {
        let doc = self.doc.as_ref().context("nothing open")?;
        image.save(doc.work.join(name))?;
        self.images.insert(name.to_owned(), Ok(self.gpu.image(image.width(), image.height(), &image)?));
        self.painted.insert(name.to_owned(), image);
        self.thumbs.remove(name);
        (self.applied, self.stale) = (None, true);
        Ok(())
    }

    /// Empties the painted picture, as one step that can be undone.
    fn wipe(&mut self) {
        self.end_stroke();
        let result = self.paintable().and_then(|name| {
            let before: Picture = (name.clone(), self.painted[&name].clone());
            let empty = Arc::new(RgbaImage::new(before.1.width(), before.1.height()));
            self.put_painted(&name, empty)?;
            self.doc.as_mut().context("nothing open")?.painted(before);
            Ok(())
        });
        self.report(result);
    }

    // ---- preview ----

    pub fn set_source(&mut self, source: Source) -> Result<()> {
        // A photo that cannot be read leaves everything as it was.
        let still = if source == Source::Camera { None } else { Some(source::picture(&self.gpu, &source)?) };
        self.feed = None;
        self.renderer.reset();
        self.tracked.clear();
        self.posed.clear();
        self.filled = still.is_some();
        (self.camera_problem, self.camera_retry) = (None, Instant::now());
        if let Some(still) = still {
            self.picture = still;
            self.tracked = self.renderer.studio_faces(&self.picture, self.clock + 1.0, 12)?;
            self.clock += 2.0;
        }
        self.source = source;
        self.stale = true;
        Ok(())
    }

    /// Works with the webcam. Without a `link`, or when that camera is gone, takes the first one.
    pub fn use_camera(&mut self, link: Option<String>) {
        self.cameras = source::cameras();
        self.camera = preferred(&self.cameras, link.as_deref());
        let result = self.set_source(Source::Camera);
        self.report(result);
    }

    /// Whether the window can be seen. The webcam is only on while somebody works.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if !visible {
            self.feed = None;
        }
    }

    /// Turns the webcam on and off and takes its newest picture.
    fn watch(&mut self) -> Result<()> {
        if self.source != Source::Camera || !self.visible || self.doc.is_none() {
            self.feed = None;
            return Ok(());
        }
        if self.feed.is_none() && Instant::now() >= self.camera_retry {
            self.camera_retry = Instant::now() + CAMERA_RETRY;
            if self.camera.is_none() {
                self.cameras = source::cameras();
                self.camera = preferred(&self.cameras, None);
            }
            match &self.camera {
                Some(link) => self.feed = Some(source::Feed::start(&self.gpu, link.clone(), self.wake.clone())),
                None => self.camera_problem = Some(self.t(("No camera found", "Kamera bulunamadı")).into()),
            }
        }
        match self.feed.as_ref().and_then(source::Feed::take) {
            Some(Ok(frame)) => {
                self.camera_problem = None;
                // While paused the last picture stays, to work on it in peace.
                if self.playing || !self.filled {
                    if (self.picture.width, self.picture.height, self.picture.format) != (frame.width, frame.height, frame.format) {
                        self.picture = self.gpu.sampled(frame.width, frame.height, frame.format)?;
                    }
                    self.gpu.lock().copy(&self.picture, &frame);
                    self.tracked = self.renderer.studio_faces(&self.picture, self.clock, 1)?;
                    (self.filled, self.stale) = (true, true);
                }
            }
            Some(Err(e)) => {
                self.feed = None;
                // A wrong password must not be tried over and over, or the camera locks the account.
                self.camera_retry = Instant::now() + if goofcam::network::refused(&e) { CAMERA_RETRY * 200 } else { CAMERA_RETRY };
                self.filled = false;
                self.camera_problem = Some(format!("{e:#}"));
            }
            None => {}
        }
        Ok(())
    }

    /// Whether the view is mirrored right now.
    fn mirrored(&self) -> bool {
        self.mirror && self.source == Source::Camera
    }

    /// Hands the current state of the effect to the renderer.
    fn apply(&mut self) {
        let Some(doc) = &self.doc else { return };
        if self.applied.as_ref() == Some(&doc.value) {
            return;
        }
        self.applied = Some(doc.value.clone());
        self.stale = true;
        let mut value = doc.clean();
        // Unfinished names must not stop the preview.
        value["name"] = json!({ "en": "-", "tr": "-" });
        let work = doc.work.clone();
        let load = |layers: Vec<Value>| {
            let mut value = value.clone();
            value["layers"] = Value::Array(layers);
            std::fs::write(work.join("effect.json"), value.to_string())?;
            Effect::load(&work)
        };
        let shown: Vec<(usize, Value)> = doc.layers().iter().enumerate().filter(|(_, l)| complete(l)).map(|(i, l)| (i, doc::clean(l))).collect();
        self.bad.clear();
        self.problem = None;
        let mut good: Vec<(usize, Value)> = shown;
        if let Err(e) = load(good.iter().map(|(_, l)| l.clone()).collect()) {
            // Find the culprits, and show the effect without them.
            self.problem = Some(short(&e, &work));
            let bad = &mut self.bad;
            good.retain(|(i, layer)| {
                let fine = load(vec![layer.clone()]).is_ok();
                if !fine {
                    bad.push(*i);
                }
                fine
            });
        }
        good.retain(|(i, _)| !hidden(&doc.layers()[*i]));
        let result = load(good.into_iter().map(|(_, l)| l).collect()).and_then(|mut effect| {
            let mut images = Vec::new();
            let mut kept = Vec::new();
            for layer in std::mem::take(&mut effect.file.layers) {
                let image = match layer.image() {
                    None => None,
                    Some(name) => {
                        let gpu = &self.gpu;
                        let made = self.images.entry(name.to_owned()).or_insert_with(|| effect.open_image(name).and_then(|i| gpu.image(i.width(), i.height(), &i)).map_err(|e| short(&e, &work)));
                        match made {
                            Ok(texture) => Some(texture.clone()),
                            Err(e) => {
                                self.problem = Some(e.clone());
                                continue;
                            }
                        }
                    }
                };
                images.push(image);
                kept.push(layer);
            }
            effect.file.layers = kept;
            self.renderer.studio_effect(effect, images)
        });
        if let Err(e) = result {
            self.problem = Some(short(&e, &work));
        }
    }

    /// Draws the next preview picture if anything moved. Call before every repaint.
    pub fn tick(&mut self) -> Result<()> {
        let passed = self.last.elapsed().as_secs_f64().min(0.1);
        self.last = Instant::now();
        self.clock += passed;
        self.watch()?;
        if self.doc.is_none() {
            return Ok(());
        }
        if self.playing {
            self.time += passed;
            self.stale = true;
        }
        self.apply();
        if !self.filled || !std::mem::take(&mut self.stale) {
            return Ok(());
        }
        let picture = if self.compare {
            self.renderer.studio_plain(&self.picture)?
        } else {
            let (picture, posed) = self.renderer.studio_frame(&self.picture, &self.tracked, &self.pose, self.time)?;
            self.posed = posed;
            picture
        };
        self.gpu.lock().copy(&self.preview, &picture);
        self.renderer.backdrop(&picture, &self.soft)
    }

    /// The finished preview, for tests.
    pub fn snapshot(&self) -> Result<RgbaImage> {
        to_image(&self.gpu, &self.preview)
    }

    pub fn faces(&self) -> &[Face] {
        &self.posed
    }

    /// Pictures shown in the window are loaded again, as a new `egui::Context` needs.
    pub fn forget_pictures(&mut self) {
        self.cards.clear();
        self.thumbs.clear();
    }

    /// Whether pictures have to keep coming.
    pub fn moving(&self) -> bool {
        self.doc.is_some() && (self.playing || self.camera_problem.is_some())
    }
}

/// Fills a picture field, with the animation settings that come with the file.
fn put_picture(place: &mut Value, key: &str, new: &files::Imported) {
    place[key] = json!(new.name);
    if place["type"] != "sprite" {
        return;
    }
    let Some(map) = place.as_object_mut() else { return };
    if new.frames > 1 {
        map.insert("frames".into(), json!(new.frames));
        map.insert("columns".into(), json!(new.columns));
        if let Some(fps) = new.fps {
            map.insert("fps".into(), doc::number(fps));
        }
    } else {
        for key in ["frames", "columns", "fps", "follow"] {
            map.remove(key);
        }
    }
}

/// Whether a layer has every picture it needs.
fn complete(layer: &Value) -> bool {
    schema::kind(layer).is_none_or(|k| k.fields.iter().all(|f| f.kind != Kind::Image || !f.required() || layer.get(f.key).and_then(Value::as_str).is_some_and(|n| !n.is_empty())))
}

/// An error without the temporary folder's long path.
fn short(e: &anyhow::Error, work: &Path) -> String {
    format!("{e:#}").replace(&format!("{}{}", work.display(), std::path::MAIN_SEPARATOR), "")
}

fn expression_index(name: &str) -> Option<usize> {
    EXPRESSIONS.iter().position(|n| *n == name)
}
