//! Runs the editor unseen. Pictures for a look by eye land in target/editor.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use goofcam::effect::{Effect, EffectFile};
use goofcam::gpu::{BGRA, Gpu};
use goofcam::painter::Painter;
use goofcam::render::to_image;
use goofcam_editor::schema::{self, Field, Kind};
use goofcam_editor::{Editor, Next, Purpose, Request, Source, Tab, Tool, files};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("goofcam-editor-test-{}", std::process::id())).join(name);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

/// Removes what earlier runs left behind.
fn sweep() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 600));
        for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("goofcam-editor-test-") && old(&entry) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    });
}

fn editor(name: &str) -> Editor {
    sweep();
    let mut editor = Editor::new(&Gpu::new().expect("gpu"), true, folder(name), || {}).expect("editor");
    // Tests never touch the real webcam.
    editor.set_source(Source::Person(0, 0)).expect("person");
    editor
}

fn parse(layer: &Value) -> Result<EffectFile, String> {
    serde_json::from_value(json!({"name": {"en": "a", "tr": "b"}, "layers": [layer]})).map_err(|e| e.to_string())
}

/// The names the format lists when it meets one it does not know.
fn expected(error: &str) -> BTreeSet<String> {
    error.split("expected").nth(1).unwrap_or_default().split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

/// The editor's description of the format must be complete, or people could not reach new settings.
#[test]
fn schema_and_format_agree() {
    let kinds = expected(&parse(&json!({"type": "?"})).expect_err("unknown type"));
    assert_eq!(kinds, schema::LAYERS.iter().map(|l| l.id.to_owned()).collect(), "layer types");
    fn check(place: &str, fields: &[Field], start: &Value, wrap: &dyn Fn(Value) -> Value) {
        parse(&wrap(start.clone())).unwrap_or_else(|e| panic!("{place}: {e}"));
        let mut odd = start.clone();
        odd["zzz"] = json!(1);
        let error = parse(&wrap(odd)).expect_err("unknown field");
        let known: BTreeSet<String> = fields.iter().map(|f| f.key.to_owned()).collect();
        if !(fields.is_empty() && error.contains("no fields")) {
            assert_eq!(expected(&error), known, "{place}: {error}");
        }
        for field in fields {
            if field.required() {
                let mut without = start.clone();
                without.as_object_mut().expect("object").remove(field.key);
                assert!(parse(&wrap(without)).is_err(), "{place}.{} is not required", field.key);
            } else {
                let mut with = start.clone();
                with[field.key] = field.default_value();
                parse(&wrap(with)).unwrap_or_else(|e| panic!("{place}.{}: {e}", field.key));
            }
            if let Kind::Optional(names, _, _, first) = field.kind {
                let mut with = start.clone();
                with[field.key] = serde_json::from_str(first).expect("numbers");
                assert_eq!(with[field.key].as_array().map(Vec::len), Some(names.len()));
                parse(&wrap(with)).unwrap_or_else(|e| panic!("{place}.{}: {e}", field.key));
            }
            if let Kind::List(inner, _) = field.kind {
                let wrap_item = |item: Value| {
                    let mut layer = start.clone();
                    layer[field.key] = json!([item]);
                    wrap(layer)
                };
                check(&format!("{place}.{}", field.key), inner, &schema::new_item(inner), &wrap_item);
            }
        }
    }
    for kind in schema::LAYERS {
        check(kind.id, kind.fields, &serde_json::from_str(kind.start).expect("start"), &|v| v);
    }
    for (place, _) in schema::PLACES {
        let at: Value = serde_json::from_str(place).expect("place");
        parse(&json!({"type": "sprite", "texture": "a", "width": 1, "at": at})).expect(place);
    }
    for (name, _) in schema::EXPRESSIONS {
        assert!(goofcam::tracker::EXPRESSIONS.contains(name), "{name}");
    }
}

/// Opening and saving must not lose or change anything.
#[test]
fn built_in_effects_survive() {
    let root = folder("survive");
    let mut count = 0;
    for entry in std::fs::read_dir(files::built_in()).expect("effects").flatten().filter(|e| e.path().join("effect.json").is_file()) {
        let original: Value = serde_json::from_str(&std::fs::read_to_string(entry.path().join("effect.json")).expect("read")).expect("json");
        let mut doc = files::open(&entry.path(), false).expect("open");
        assert_eq!(doc.clean(), original);
        doc.target = None;
        let saved = files::save(&mut doc, &root).expect("save");
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(saved.join("effect.json")).expect("read")).expect("json"), original);
        let effect = Effect::load(&saved).expect("loads");
        for name in files::pictures(&original) {
            effect.open_image(&name).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        }
        count += 1;
    }
    assert!(count > 40);
}

#[test]
fn templates_work_and_can_be_saved() {
    let mut e = editor("templates");
    let root = folder("templates");
    for (i, template) in schema::TEMPLATES.iter().enumerate() {
        e.start_from(template);
        e.tick().expect("tick");
        assert_eq!(e.problem, None, "{}", template.name.0);
        let doc = e.doc.as_mut().expect("doc");
        assert!(e.selected.is_some() || doc.layers().is_empty());
        assert!(i == 0 || !doc.layers().is_empty());
        assert_eq!(e.save(), None, "an effect without a name");
        e.doc.as_mut().expect("doc").value["name"]["tr"] = json!(format!("Şablon İğne {i}"));
        let saved = e.save().expect("saved");
        assert_eq!(saved, root.join(format!("sablon-igne-{i}")));
        let effect = Effect::load(&saved).expect("loads");
        assert_eq!(effect.file.name.en, effect.file.name.tr);
        assert_eq!(effect.open_image("card.jpg").expect("card").dimensions(), (216, 362));
        assert_eq!(effect.open_image("icon.png").expect("icon").dimensions(), (128, 128));
        assert!(!e.doc.as_ref().expect("doc").dirty);
    }
}

#[test]
fn brush_and_undo() {
    let mut e = editor("brush");
    e.start_from(&schema::TEMPLATES[3]);
    assert_eq!(e.tool, Tool::Brush);
    e.tick().expect("tick");
    let clean = e.snapshot().expect("picture");
    let name = e.doc.as_ref().expect("doc").layers()[0]["texture"].as_str().expect("name").to_owned();
    let file = e.doc.as_ref().expect("doc").work.join(name);
    let covered = |path: &Path| image::open(path).expect("texture").into_rgba8().pixels().filter(|p| p[3] > 0).count();
    e.brush.mirror = true;
    e.brush.size = 0.1;
    e.paint_to([0.3, 0.6]).expect("paint");
    e.paint_to([0.35, 0.65]).expect("paint");
    e.end_stroke();
    e.tick().expect("tick");
    let painted = e.snapshot().expect("picture");
    assert_ne!(clean.as_raw(), painted.as_raw());
    let both = covered(&file);
    assert!(both > 10_000, "{both}");
    e.undo(true);
    e.tick().expect("tick");
    assert_eq!(covered(&file), 0);
    assert_eq!(clean.as_raw(), e.snapshot().expect("picture").as_raw());
    e.undo(false);
    e.tick().expect("tick");
    assert_eq!(covered(&file), both);
    assert_eq!(painted.as_raw(), e.snapshot().expect("picture").as_raw());

    let count = |e: &Editor| e.doc.as_ref().expect("doc").layers().len();
    e.add_layer("warp");
    e.doc.as_mut().expect("doc").settle();
    e.add_layer("color");
    e.doc.as_mut().expect("doc").settle();
    assert_eq!(count(&e), 3);
    e.undo(true);
    e.undo(true);
    assert_eq!((count(&e), e.selected), (1, Some(0)));
    e.undo(false);
    assert_eq!(count(&e), 2);
}

#[test]
fn bad_settings_are_named_and_do_not_stop_the_rest() {
    let mut e = editor("bad");
    e.start_from(&schema::TEMPLATES[4]);
    e.doc.as_mut().expect("doc").layers_mut().push(json!({"type": "warp", "points": [{"at": 900, "radius": 1}]}));
    e.doc.as_mut().expect("doc").layers_mut().push(json!({"type": "sprite", "texture": "missing.png", "at": 1, "width": 1}));
    e.doc.as_mut().expect("doc").value["name"]["en"] = json!("x");
    e.tick().expect("tick");
    assert!(e.problem.is_some());
    assert_eq!(e.save(), None);
    assert_eq!(e.selected, Some(1));
}

#[test]
fn animations_are_imported() {
    let (dir, work) = (folder("frames"), folder("frames-work"));
    let mut paths = Vec::new();
    for n in [10_u32, 2, 1] {
        let path = dir.join(format!("frame-{n}.png"));
        RgbaImage::from_pixel(40, 20, Rgba([n as u8 * 20, 0, 0, 255])).save(&path).expect("frame");
        paths.push(path);
    }
    let new = files::import(&work, &paths).expect("import");
    assert_eq!(new.frames, 3);
    let sheet = image::open(work.join(&new.name)).expect("sheet").into_rgba8();
    let reds: Vec<u8> = (0..3).map(|i| sheet.get_pixel(i % new.columns * 40 + 20, i / new.columns * 20 + 10)[0]).collect();
    assert_eq!(reds, [20, 40, 200], "sorted by number");

    let gif = dir.join("moving.gif");
    let mut encoder = image::codecs::gif::GifEncoder::new(std::fs::File::create(&gif).expect("file"));
    for c in [0, 120, 240] {
        encoder.encode_frame(image::Frame::from_parts(RgbaImage::from_pixel(30, 30, Rgba([c, c, c, 255])), 0, 0, image::Delay::from_numer_denom_ms(100, 1))).expect("frame");
    }
    drop(encoder);
    let new = files::import(&work, &[gif]).expect("gif");
    assert_eq!((new.frames, new.fps), (3, Some(10.0)));

    let huge = dir.join("huge.png");
    RgbaImage::new(5000, 100).save(&huge).expect("huge");
    let new = files::import(&work, &[huge]).expect("huge");
    assert_eq!(image::open(work.join(new.name)).expect("small").width(), files::MAX_SIDE);
}

#[test]
fn packages_travel_and_stay_in_their_folder() {
    let root = folder("packages/effects");
    let package = folder("packages").join("dog.zip");
    files::export(&files::built_in().join("dog"), &package).expect("export");
    let first = files::install(std::fs::File::open(&package).expect("open"), &root).expect("install");
    let second = files::install(std::fs::File::open(&package).expect("open"), &root).expect("again");
    assert_eq!((first, second), (root.join("dog"), root.join("dog-2")));

    let bad = folder("packages").join("bad.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&bad).expect("file"));
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [("../../evil/effect.json", r#"{"name":{"en":"a","tr":"b"},"layers":[]}"#), ("../../../escape.png", "x"), ("run.exe", "x"), ("C:\\windows\\a.png", "x")] {
        zip.start_file(name, options).expect("entry");
        zip.write_all(text.as_bytes()).expect("text");
    }
    zip.finish().expect("zip");
    let dir = files::install(std::fs::File::open(&bad).expect("open"), &root).expect("harmless");
    assert_eq!(dir.parent(), Some(root.as_path()));
    assert!(!dir.join("run.exe").exists());
    assert!(!folder("packages").join("escape.png").exists() && !folder("packages").parent().expect("parent").join("escape.png").exists());

    let empty = folder("packages").join("empty.zip");
    zip::ZipWriter::new(std::fs::File::create(&empty).expect("file")).finish().expect("zip");
    assert!(files::install(std::fs::File::open(&empty).expect("open"), &root).is_err());
}

#[test]
fn names_are_safe() {
    for (name, safe) in [("Şapkam!", "sapkam"), ("İĞNE ılık", "igne-ilik"), ("../..", "effect"), ("CON", "effect-con"), ("日本", "effect"), ("a  b", "a-b")] {
        assert_eq!(files::safe_name(name), safe);
    }
}

const SIZE: egui::Vec2 = vec2(1360.0, 860.0);

struct Screen {
    size: egui::Vec2,
    scale: f32,
    ctx: egui::Context,
    editor: Editor,
    requests: Vec<Request>,
}

impl Screen {
    fn new(name: &str) -> Self {
        let ctx = egui::Context::default();
        goofcam::ui::style(&ctx);
        Self { size: SIZE, scale: 1.0, ctx, editor: editor(name), requests: Vec::new() }
    }

    fn pass(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.editor.tick().expect("tick");
        let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)), events, ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let editor = &mut self.editor;
        let mut requests = Vec::new();
        let out = self.ctx.run_ui(input, |root| requests.extend(editor.ui(root)));
        self.requests.extend(requests);
        out
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.pass(vec![Event::PointerMoved(from)]);
        self.pass(vec![button(from, true)]);
        for i in 1..=4 {
            self.pass(vec![Event::PointerMoved(from + (to - from) * i as f32 / 4.0)]);
        }
        self.pass(vec![button(to, false)]);
        self.pass(Vec::new());
    }

    /// Draws the window into a picture.
    fn shoot(&mut self, name: &str) {
        let gpu = Gpu::new().expect("gpu");
        // The preview belongs to the editor's own device, so it travels as plain bytes.
        let copy = |image: &RgbaImage| {
            let t = gpu.sampled(image.width(), image.height(), BGRA).expect("texture");
            let bytes: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            gpu.lock().upload(&t, None, &bytes, image.width() * 4);
            t
        };
        self.pass(Vec::new());
        let picture = copy(&self.editor.snapshot().expect("preview"));
        let target = gpu.target((self.size.x * self.scale) as u32, (self.size.y * self.scale) as u32, BGRA).expect("target");
        let (w, h) = goofcam::render::BACKDROP;
        let soft = gpu.target(w, h, BGRA).expect("background");
        goofcam::render::Renderer::new(&gpu).expect("renderer").backdrop(&picture, &soft).expect("blur");
        let mut painter = Painter::offscreen(&gpu, &target, &picture, &soft);
        // Fonts and pictures are handed out once, so this needs a fresh context.
        self.ctx = egui::Context::default();
        goofcam::ui::style(&self.ctx);
        let turkish = self.editor.turkish;
        self.editor.forget_pictures();
        let frames = if name == "layers" { 16 } else { 6 };
        for frame in 0..frames {
            let mut events = Vec::new();
            if name == "layers" {
                let pos = egui::pos2(184.0, 78.0);
                events.push(Event::PointerMoved(pos));
                if matches!(frame, 1 | 2) {
                    events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: frame == 1, modifiers: Modifiers::NONE });
                }
            }
            let out = self.pass(events);
            let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
            painter.paint(out.pixels_per_point, &shapes, &out.textures_delta).expect("paint");
        }
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/editor");
        std::fs::create_dir_all(&out).expect("folder");
        to_image(&gpu, &target).expect("read").save(out.join(format!("{name}-{}.png", if turkish { "tr" } else { "en" }))).expect("save");
    }
}

#[test]
fn window_pictures() {
    let mut s = Screen::new("pictures");
    s.shoot("start");
    s.editor.turkish = false;
    s.editor.start_from(&schema::TEMPLATES[1]);
    s.shoot("hat");
    s.size = vec2(1000.0, 640.0);
    s.scale = 1.5;
    s.editor.doc.as_mut().expect("document").value["name"]["en"] = json!("A very long title for an effect that should never push export and save off the screen");
    s.shoot("minimum");
    s.scale = 1.0;
    s.editor.start_from(&schema::TEMPLATES[0]);
    s.shoot("empty");
    s.shoot("layers");
    s.size = SIZE;
    s.editor.turkish = true;
    s.editor.start_from(&schema::TEMPLATES[4]);
    s.editor.pose.yaw = 25.0;
    s.shoot("warp");
    s.editor.start_from(&schema::TEMPLATES[5]);
    s.shoot("object");
    s.editor.start_from(&schema::TEMPLATES[3]);
    s.editor.brush.mirror = true;
    for i in 0..12 {
        s.editor.paint_to([0.2 + i as f32 * 0.015, 0.55 + (i % 3) as f32 * 0.03]).expect("paint");
    }
    s.editor.end_stroke();
    s.shoot("paint");
    s.editor.leave(Next::Close);
    s.shoot("unsaved");
    s.pass(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    s.pass(Vec::new());
    assert!(!s.ctx.memory(|m| m.top_modal_layer().is_some()), "Esc dismisses the unsaved changes question");
    s.editor.tab = Tab::About;
    s.shoot("about");
    s.editor.tab = Tab::Json;
    s.shoot("json");
    s.editor.open(&files::built_in().join("dog"), true);
    s.editor.set_source(Source::Person(3, 2)).expect("source");
    s.editor.tool = Tool::Pick { at: "/layers/1".into(), key: "at".into() };
    s.size = vec2(1920.0, 1080.0);
    s.shoot("dog");
    s.editor.leave(Next::Start);
}

#[test]
fn working_in_the_picture() {
    let mut s = Screen::new("canvas");
    s.editor.start_from(&schema::TEMPLATES[1]);
    for _ in 0..3 {
        s.pass(Vec::new());
    }
    let pick = egui::pos2(318.0, 74.0);
    s.drag(pick, pick);
    assert!(matches!(s.editor.tool, Tool::Pick { .. }));
    let move_tool = egui::pos2(246.0, 74.0);
    s.drag(move_tool, move_tool);
    assert_eq!(s.editor.tool, Tool::Move);
    let layer = |s: &Screen| s.editor.doc.as_ref().expect("doc").layers()[0].clone();
    let before = layer(&s);
    let [center, knob] = s.editor.handle_places(0).expect("on screen");
    s.drag(center, center + vec2(60.0, 0.0));
    let moved = layer(&s);
    assert!(moved["offset"][0].as_f64().expect("offset") > 0.1, "{moved}");
    assert_eq!(moved["width"], before["width"]);
    s.drag(knob + vec2(60.0, 0.0), knob + vec2(100.0, 40.0));
    assert!(layer(&s)["width"].as_f64() > before["width"].as_f64(), "{}", layer(&s));
    // Each drag is one step.
    s.editor.undo(true);
    assert_eq!(layer(&s), moved);
    s.editor.undo(true);
    assert_eq!(layer(&s), before);

    // Unsaved work is never thrown away silently.
    s.editor.undo(false);
    s.editor.leave(Next::Close);
    s.pass(Vec::new());
    assert!(!s.requests.contains(&Request::Close) && s.editor.doc.is_some());
    s.editor.chosen(Purpose::Layer("sprite"), Vec::new());
}

/// Program and editor want the same webcam. Needs the pretend one:
/// `cargo run --profile fast --example fakecam -- 60`, then its printed path in GOOFCAM_TEST_CAMERA.
#[test]
#[ignore = "needs the pretend webcam"]
fn webcam_is_live_and_shared() {
    use goofcam::capture::{self, Camera};
    use goofcam::engine::{CameraState, Command, Engine};
    use std::time::{Duration, Instant};
    let link = std::env::var("GOOFCAM_TEST_CAMERA").expect("GOOFCAM_TEST_CAMERA");
    let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(12), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("{what}: {:.1} s", start.elapsed().as_secs_f32());
    };
    let gpu = Gpu::new().expect("gpu");
    let engine = Engine::start(&gpu, || {}).expect("engine");
    engine.send(Command::Camera(Some(link.clone())));
    engine.send(Command::Visible(true));
    wait("program has the camera", &mut || engine.status().camera == CameraState::On);

    let mut e = editor("camera");
    e.use_camera(Some(link.clone()));
    e.start_from(&schema::TEMPLATES[1]);
    let mut first = None;
    wait("editor shows a face", &mut || {
        e.tick().expect("tick");
        first = e.faces().first().map(|f| f.points[4][0]);
        first.is_some()
    });
    wait("program lent it", &mut || engine.status().camera == CameraState::Lent);
    wait("the picture moves", &mut || {
        e.tick().expect("tick");
        e.faces().first().is_some_and(|f| (f.points[4][0] - first.expect("face")).abs() > 25.0)
    });

    // A third program joins without disturbing the editor.
    let (other, name) = (gpu.clone(), link.clone());
    let joined = std::thread::spawn(move || {
        capture::init_thread().expect("thread");
        let mut camera = Camera::open(&other, &name, true)?;
        (0..60).find_map(|_| camera.next_frame().transpose()).expect("some answer").map(|t| (t.width, t.height))
    });
    println!("joined: {:?}", joined.join().expect("thread"));

    e.set_visible(false);
    wait("program has it back", &mut || engine.status().camera == CameraState::On);
}
