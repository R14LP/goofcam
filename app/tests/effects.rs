//! Renders every built-in effect over synthetic portraits. Pictures land in target/effects for a look by eye.

use std::path::Path;
use std::time::Instant;

use goofcam::effect;
use goofcam::gpu::{BGRA, Gpu, Texture};
use goofcam::render::{HEIGHT, Renderer, WIDTH, to_image};

fn load(gpu: &Gpu, name: &str) -> Texture {
    upload(gpu, &image::open(format!("{}/tests/data/{name}.png", env!("CARGO_MANIFEST_DIR"))).expect("picture").to_rgba8())
}

/// Two different people side by side.
fn pair(gpu: &Gpu) -> Texture {
    let mut scene = image::RgbaImage::from_pixel(WIDTH, HEIGHT, image::Rgba([150, 170, 186, 255]));
    for (file, x) in [("2_smile", 0), ("3_neutral", 640)] {
        let person = image::open(format!("{}/tests/data/people/{file}.webp", env!("CARGO_MANIFEST_DIR"))).expect("person").to_rgba8();
        image::imageops::overlay(&mut scene, &image::imageops::crop_imm(&person, 320, 0, 640, 720).to_image(), x, 0);
    }
    upload(gpu, &scene)
}

fn upload(gpu: &Gpu, image: &image::RgbaImage) -> Texture {
    assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
    let texture = gpu.sampled(WIDTH, HEIGHT, BGRA).expect("texture");
    let bytes: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    gpu.lock().upload(&texture, None, &bytes, WIDTH * 4);
    texture
}

#[test]
fn a_short_opening_drives_the_lick_but_the_cat_closes_immediately() {
    let gpu = Gpu::new().expect("gpu");
    let calm = load(&gpu, "neutral");
    let open = load(&gpu, "open");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/effects");
    for id in ["dog", "popcat"] {
        renderer.reset();
        renderer.set_effect(Some(effect::Effect::load(&root.join(id)).expect(id))).expect("set");
        let mut counts = Vec::new();
        for i in 0..68 {
            let source = if (12..22).contains(&i) { &open } else { &calm };
            let frame = renderer.process(source, f64::from(i)/30.0).expect("process");
            if [11, 21, 36, 67].contains(&i) {
                let picture = to_image(&gpu, &frame).expect("read frame");
                // The tongue is deep pink, the cat's open mouth is nearly black.
                let pixels = image::imageops::crop_imm(&picture, 495, 240, 290, 465);
                let count = pixels.to_image().pixels().filter(|p| {
                    let [r,g,b,_] = p.0;
                    if id == "dog" { r > 130 && b > 62 && r.saturating_sub(g) > 70 && b > g }
                    else { r < 74 && g < 46 && b < 46 }
                }).count();
                counts.push(count);
            }
        }
        assert!(counts[1] > counts[0]+3000, "{id}: no opening {counts:?}");
        if id == "dog" {
            assert!(counts[2] > counts[0]+4000, "lick was cut short {counts:?}");
        } else {
            assert!(counts[2] < counts[1]/2, "cat stayed open {counts:?}");
        }
        assert!(counts[3] < counts[0]+1500, "{id}: did not settle {counts:?}");
    }
}

#[test]
fn cat_returns_to_closed_on_first_released_frame() {
    let gpu = Gpu::new().expect("gpu");
    let camera = load(&gpu, "neutral");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/effects/popcat");
    renderer.set_effect(Some(effect::Effect::load(&root).expect("cat"))).expect("set");
    let faces = renderer.studio_faces(&camera, 0.0, 10).expect("track");
    let jaw = goofcam::tracker::EXPRESSIONS.iter().position(|s| *s == "jawOpen").expect("jaw");
    let mut render = |frame, value| {
        let pose = goofcam::render::studio::Pose { expressions: vec![(jaw, value)], ..Default::default() };
        let (picture, _) = renderer.studio_frame(&camera, &faces, &pose, f64::from(frame)/30.0).expect("pose");
        to_image(&gpu, &picture).expect("read")
    };
    let closed = render(0, 0.0);
    assert!(closed != render(1, 0.8));
    assert!(closed == render(2, 0.0));
}

#[test]
fn every_effect_renders() {
    let gpu = Gpu::new().expect("gpu");
    let pictures = [load(&gpu, "neutral"), load(&gpu, "smile"), load(&gpu, "open"), pair(&gpu)];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (effects, problems) = effect::load_all(&root.join("../assets/effects"));
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(effects.len() > 40);
    let out = root.join("../target/effects");
    std::fs::create_dir_all(&out).expect("folder");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    let mut nv12 = Vec::new();
    for e in effects {
        let (id, people) = (e.id.clone(), e.people());
        // Show expression effects on the face that triggers them.
        let text = std::fs::read_to_string(e.dir.join("effect.json")).expect("effect file");
        let pose = if people == 2 { 3 } else if text.contains("jawOpen") { 2 } else { usize::from(text.contains("mouthSmile")) };
        let source = &pictures[pose];
        renderer.set_effect(None).expect("clear");
        let plain = renderer.process(source, 0.0).and_then(|t| to_image(&gpu, &t)).expect("plain");
        renderer.reset();
        let mosh = e.mosh_mode().is_some();
        renderer.set_effect(Some(e)).expect("set");
        if mosh {
            renderer.process(&pictures[2], -1.0 / 30.0).expect("prime mosh");
        }
        let mut times = Vec::new();
        let mut picture = None;
        let mut lick = None;
        for i in 0..40 {
            let start = Instant::now();
            let p = renderer.process(source, f64::from(i) / 30.0).expect("process");
            renderer.nv12(&p, &mut nv12).expect("nv12");
            times.push(start.elapsed().as_secs_f64() * 1e3);
            if id == "dog" && i == 20 {
                lick = Some(to_image(&gpu, &p).expect("mid-lick"));
            }
            picture = Some(p);
        }
        times.sort_by(f64::total_cmp);
        assert_eq!(nv12.len(), (WIDTH * HEIGHT * 3 / 2) as usize);
        if people > 0 {
            assert_eq!(renderer.faces, people, "{id}: face not found");
        }
        let result = to_image(&gpu, &picture.expect("picture")).expect("read back");
        assert_ne!(result.as_raw(), plain.as_raw(), "{id} changed nothing");
        println!("{id:12} median {:5.2} ms  p95 {:5.2} ms", times[20], times[37]);
        lick.unwrap_or(result).save(out.join(format!("{id}.png"))).expect("save");
    }
}
