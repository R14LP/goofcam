//! Draws the window contents into a texture, so the interface can be checked without opening a window.
//! Pictures land in target/interface.

use std::path::Path;

use goofcam::capture::CameraInfo;
use goofcam::effect;
use goofcam::engine::{CameraState, OutputState, Status};
use goofcam::gpu::{BGRA, Gpu};
use goofcam::painter::Painter;
use goofcam::render::{BACKDROP, Renderer, to_image};
use goofcam::settings::Settings;
use goofcam::ui::{self, Action, Page, Ui, View};

const SIZE: (u32, u32) = (1240, 820);
const NETWORK: &str = "rtsp://admin:secret@192.168.1.20/live";

#[test]
fn window_contents() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gpu = Gpu::new().expect("gpu");
    let face = image::open(root.join("tests/data/smile.png")).expect("picture").to_rgba8();
    let bytes: Vec<u8> = face.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    let preview = gpu.sampled(face.width(), face.height(), BGRA).expect("texture");
    gpu.lock().upload(&preview, None, &bytes, face.width() * 4);
    let (effects, _) = effect::load_all(&root.join("../assets/effects"));
    let cameras = [CameraInfo { name: "USB Camera".into(), link: "a".into() }, CameraInfo { name: "RTSP · 192.168.1.20/live".into(), link: NETWORK.into() }];
    let out = root.join("../target/interface");
    std::fs::create_dir_all(&out).expect("folder");

    let soft = gpu.target(BACKDROP.0, BACKDROP.1, BGRA).expect("soft");
    Renderer::new(&gpu).expect("renderer").backdrop(&preview, &soft).expect("backdrop");

    let live = Status { camera: CameraState::On, output: OutputState::InUse, people: 1, faces: 1, frame_ms: 7.1, fps: 30.0, ..Status::default() };
    let featured = effects.iter().filter(|e| e.file.featured).chain(effects.iter().filter(|e| !e.file.featured));
    let favorites: Vec<_> = featured.step_by(2).take(5).map(|e| e.id.clone()).collect();
    let active = favorites.first().cloned();
    let hotkeys = active.clone().map(|id| (id, "Ctrl+Shift+K".into())).into_iter().collect();
    let chosen = Settings { camera: Some("a".into()), effect: active, favorites, hotkeys, ..Settings::default() };
    let category = effects.iter().find(|e| e.file.category == "characters").map(|e| e.id.clone());
    let scenes = [
        ("hover", false, 1.0, SIZE, live.clone(), chosen.clone(), Page::Main),
        ("menu", false, 1.0, SIZE, live.clone(), chosen.clone(), Page::Settings),
        ("lent", true, 1.5, (820, 620), Status { camera: CameraState::Lent, ..live.clone() }, chosen.clone(), Page::Favorites),
        ("no-stars", false, 1.0, (820, 620), live.clone(), Settings::default(), Page::Favorites),
        ("main", true, 1.0, SIZE, live.clone(), chosen.clone(), Page::Main),
        ("recording", false, 1.25, (960, 700), live.clone(), chosen.clone(), Page::Favorites),
        ("wide", false, 1.0, (1920, 1080), live.clone(), chosen.clone(), Page::Main),
        ("categories", true, 1.0, SIZE, live.clone(), Settings { effect: None, ..chosen.clone() }, Page::Categories),
        ("category", false, 1.5, (1040, 740), Status { faces: 0, output: OutputState::Ready, ..live.clone() }, Settings { effect: category, ..chosen.clone() }, Page::Category("characters")),
        ("favorites", true, 1.0, (820, 620), live.clone(), chosen.clone(), Page::Favorites),
        ("first-run", true, 1.0, SIZE, Status::default(), Settings::default(), Page::Main),
        ("own", false, 1.25, (820, 620), live.clone(), Settings { hotkeys: Default::default(), ..chosen.clone() }, Page::Category("own")),
        ("empty", true, 1.0, (960, 700), live.clone(), chosen.clone(), Page::Category("own")),
        ("small", false, 1.0, (820, 620), Status { output: OutputState::NotInstalled, ..live.clone() }, chosen.clone(), Page::Settings),
        ("network", true, 1.0, SIZE, Status { camera: CameraState::Failed(goofcam::network::REFUSED.into()), ..live.clone() }, Settings { camera: Some(NETWORK.into()), ..chosen.clone() }, Page::Settings),
        ("settings", true, 1.0, SIZE, Status { camera: CameraState::Failed("0xC00D3704".into()), output: OutputState::NotInstalled, ..live }, chosen, Page::Settings),
    ];
    for (name, turkish, scale, points, status, mut settings, page) in scenes {
        let size = ((points.0 as f32 * scale) as u32, (points.1 as f32 * scale) as u32);
        let target = gpu.target(size.0, size.1, BGRA).expect("target");
        let mut painter = Painter::offscreen(&gpu, &target, &preview, &soft);
        let ctx = egui::Context::default();
        ui::style(&ctx);
        let mut ui = Ui { turkish, page, recording: name == "recording", ..Ui::default() };
        let own = [fixture("user", true), fixture("with a very long name that must fit on one line", true)];
        let view = View { status: &status, cameras: &cameras, effects: if name == "own" { &own } else { &effects }, problems: &[] };
        if name == "own" {
            settings.effect = Some("user".into());
            ui.notify("Effect editor is not installed", "Efekt düzenleyici yüklü değil");
        }
        let mut actions: Vec<Action> = Vec::new();
        // Pictures load a few per pass.
        for frame in 0..12 {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(points.0 as f32, points.1 as f32))), ..Default::default() };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
            if name == "hover" {
                input.events.push(egui::Event::PointerMoved(egui::pos2(280.0, 560.0)));
            }
            if name == "menu" {
                let pos = egui::pos2(1050.0, 490.0);
                input.events.push(egui::Event::PointerMoved(pos));
                if matches!(frame, 2 | 3) {
                    input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: frame == 2, modifiers: egui::Modifiers::NONE });
                }
            }
            let output = ctx.run_ui(input, |root| actions.extend(ui.show(root, &view, &mut settings)));
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            painter.paint(output.pixels_per_point, &primitives, &output.textures_delta).expect("paint");
        }
        if name == "menu" {
            assert_eq!(actions, [Action::RefreshCameras]);
        } else {
            assert_eq!(actions, [], "{name}: nothing was clicked");
        }
        to_image(&gpu, &target).expect("read").save(out.join(format!("{name}.png"))).expect("save");
    }
}

fn fixture(id: &str, own: bool) -> effect::Effect {
    let parent = if own { goofcam::settings::effects_folder() } else { Path::new("test") };
    effect::Effect {
        id: id.into(),
        dir: parent.join(format!("test:{id}")),
        file: effect::EffectFile {
            name: effect::Names { en: format!("Effect {id}"), tr: format!("Efekt {id}") },
            category: "funny".into(), order: 0, featured: !own, author: String::new(), layers: vec![],
        },
    }
}

/// Clicks through the window the way a person would.
#[test]
fn clicks_and_keys_do_what_they_say() {
    use egui::{Event, Key, Modifiers, PointerButton, pos2};
    let mut beta = fixture("beta", false);
    beta.file.layers.push(effect::Layer::Mosh { mode: effect::MoshMode::Break, repeats: 4, opacity: 0.5 });
    let effects = [fixture("alpha", false), beta, fixture("user", true)];
    let status = Status { camera: CameraState::On, output: OutputState::Ready, people: 1, faces: 1, ..Status::default() };
    let view = View { status: &status, cameras: &[], effects: &effects, problems: &[] };
    let ctx = egui::Context::default();
    ui::style(&ctx);
    let mut ui = Ui::default();
    let mut settings = Settings::default();
    let pass = |ui: &mut Ui, settings: &mut Settings, events: Vec<Event>| {
        let mut actions = Vec::new();
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 820.0))), events, ..Default::default() };
        let _ = ctx.run_ui(input, |root| actions.extend(ui.show(root, &view, settings)));
        actions
    };
    let click = |ui: &mut Ui, settings: &mut Settings, x: f32, y: f32| {
        let button = |pressed| Event::PointerButton { pos: pos2(x, y), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        // The page may have changed since the last click, so everything is laid out once first.
        pass(ui, settings, vec![Event::PointerMoved(pos2(x, y))]);
        let mut all = pass(ui, settings, vec![button(true)]);
        all.extend(pass(ui, settings, vec![button(false)]));
        all
    };
    assert_eq!(click(&mut ui, &mut settings, 1150.0, 367.0), [Action::Editor(None)]);
    // A card, its star, and the card again.
    assert_eq!(click(&mut ui, &mut settings, 141.0, 560.0), [Action::Effect(Some("alpha".into()))]);
    settings.effect = Some("alpha".into());
    assert_eq!(click(&mut ui, &mut settings, 83.0, 488.0), [Action::SettingsChanged]);
    assert_eq!(settings.favorites, ["alpha"]);
    assert_eq!(click(&mut ui, &mut settings, 141.0, 600.0), [Action::Effect(None)]);
    // Arrows go round the list.
    assert_eq!(click(&mut ui, &mut settings, 936.0, 173.0), [Action::Effect(Some("beta".into()))]);
    assert_eq!(click(&mut ui, &mut settings, 303.0, 173.0), [Action::Effect(Some("user".into()))]);
    // The cross on the current effect.
    assert_eq!(click(&mut ui, &mut settings, 536.0, 367.0), [Action::Effect(None)]);
    // Favorites, settings, and back.
    assert_eq!(click(&mut ui, &mut settings, 359.0, 432.0), []);
    assert_eq!(ui.page, Page::Favorites);
    assert_eq!(click(&mut ui, &mut settings, 1210.0, 30.0), []);
    assert_eq!(ui.page, Page::Settings);
    // A network camera: type the address, press Enter, take it away again.
    assert_eq!(click(&mut ui, &mut settings, 1000.0, 554.0), []);
    pass(&mut ui, &mut settings, vec![Event::Text("admin:secret@192.168.1.20/live".into())]);
    let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    assert_eq!(pass(&mut ui, &mut settings, vec![enter]), [Action::Camera(NETWORK.into())]);
    assert_eq!(settings.network, [NETWORK]);
    assert!(ui.address.is_empty());
    settings.camera = Some(NETWORK.into());
    assert_eq!(click(&mut ui, &mut settings, 833.0, 492.0), [Action::ForgetCamera]);
    settings.camera = None;
    assert_eq!(click(&mut ui, &mut settings, 1100.0, 684.0), [Action::Editor(None)]);
    assert_eq!(click(&mut ui, &mut settings, 979.0, 684.0), [Action::Reload]);
    assert_eq!(click(&mut ui, &mut settings, 1019.0, 684.0), [Action::OpenEffectFolder]);
    assert_eq!(click(&mut ui, &mut settings, 81.0, 432.0), []);
    assert_eq!(ui.page, Page::Main);
    assert_eq!(click(&mut ui, &mut settings, 1158.0, 34.0), [Action::SettingsChanged]);
    assert!(!settings.mirror);
    // Own effects are editable both in the gallery and on their own page.
    assert_eq!(click(&mut ui, &mut settings, 509.0, 488.0), [Action::Editor(Some(effects[2].dir.clone()))]);
    assert_eq!(click(&mut ui, &mut settings, 480.0, 432.0), []);
    assert_eq!(ui.page, Page::Category("own"));
    assert_eq!(click(&mut ui, &mut settings, 111.0, 481.0), [Action::Editor(None)]);
    assert_eq!(click(&mut ui, &mut settings, 243.0, 481.0), [Action::Reload]);
    assert_eq!(click(&mut ui, &mut settings, 185.0, 544.0), [Action::Editor(Some(effects[2].dir.clone()))]);
    assert_eq!(click(&mut ui, &mut settings, 218.0, 432.0), []);
    assert_eq!(ui.page, Page::Categories);
    assert_eq!(click(&mut ui, &mut settings, 172.0, 531.0), []);
    assert_eq!(ui.page, Page::Category("funny"));
    assert_eq!(click(&mut ui, &mut settings, 1020.0, 430.0), []);
    pass(&mut ui, &mut settings, vec![Event::Text("beta".into())]);
    assert_eq!(ui.search, "beta");
    assert_eq!(click(&mut ui, &mut settings, 141.0, 560.0), [Action::Effect(Some("beta".into()))]);
    assert_eq!(click(&mut ui, &mut settings, 81.0, 432.0), []);
    assert!(ui.search.is_empty());
    assert_eq!(ui.page, Page::Main);
    // Recording keys.
    assert_eq!(click(&mut ui, &mut settings, 600.0, 353.0), []);
    assert!(ui.recording);
    let press = |ui: &mut Ui, settings: &mut Settings, key, modifiers| pass(ui, settings, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
    let held = Modifiers { ctrl: true, shift: true, command: true, ..Modifiers::NONE };
    assert_eq!(press(&mut ui, &mut settings, Key::K, held), [Action::Hotkey("alpha".into(), Some("Ctrl+Shift+K".into()))]);
    ui.recording = true;
    assert_eq!(press(&mut ui, &mut settings, Key::F7, Modifiers::NONE), [Action::Hotkey("alpha".into(), Some("F7".into()))]);
    ui.recording = true;
    assert_eq!(press(&mut ui, &mut settings, Key::A, Modifiers::NONE), []);
    assert!(!ui.recording && ui.notice.is_some());
    settings.hotkeys.insert("alpha".into(), "Ctrl+K".into());
    assert_eq!(click(&mut ui, &mut settings, 909.0, 367.0), [Action::Hotkey("alpha".into(), None)]);
    assert_eq!(click(&mut ui, &mut settings, 657.0, 367.0), []);
    assert!(ui.recording);
    assert_eq!(press(&mut ui, &mut settings, Key::Escape, Modifiers::NONE), []);
    assert!(!ui.recording);
    settings.effect = Some("beta".into());
    assert_eq!(click(&mut ui, &mut settings, 1159.0, 220.0), [Action::Mosh(Some([false, false, true]))]);
    assert_eq!(click(&mut ui, &mut settings, 1159.0, 258.0), [Action::Mosh(None)]);
    // First-run controls work without either a camera or a virtual output.
    let offline = Status::default();
    let input = |events| egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 820.0))), events, ..Default::default() };
    let mut actions = Vec::new();
    let mut settings = Settings::default();
    for pos in [pos2(80.0, 366.0), pos2(620.0, 217.0)] {
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for event in [Event::PointerMoved(pos), button(true), button(false)] {
            let _ = ctx.run_ui(input(vec![event]), |root| actions.extend(ui.show(root, &View { status: &offline, ..view }, &mut settings)));
        }
    }
    assert_eq!(actions, [Action::InstallOutput]);
    assert_eq!(ui.page, Page::Settings);
}
