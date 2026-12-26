//! Makes the effect icons, or shows an effect over time.
//!
//! cargo run --profile fast --example icons                 writes assets/effects/*/icon.png
//! cargo run --profile fast --example icons -- dog popcat   writes target/look/<id>.png, eight moments each
//! Add --angles to inspect a head turn on two people, or --poses to see neutral, smiling and open mouths on different people.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use goofcam::effect::{self, Effect};
use goofcam::gpu::{BGRA, Gpu, Texture};
use goofcam::render::{HEIGHT, Renderer, WIDTH, to_image};
use image::{RgbaImage, imageops};

/// Background pairs (middle, edge) that keep neighbouring cards apart.
const COLORS: [([f32; 3], [f32; 3]); 7] = [
    ([214.0, 206.0, 192.0], [120.0, 108.0, 96.0]),
    ([150.0, 206.0, 240.0], [50.0, 104.0, 170.0]),
    ([250.0, 190.0, 160.0], [190.0, 92.0, 80.0]),
    ([170.0, 214.0, 170.0], [58.0, 118.0, 86.0]),
    ([212.0, 190.0, 240.0], [104.0, 74.0, 160.0]),
    ([250.0, 216.0, 150.0], [206.0, 134.0, 52.0]),
    ([190.0, 200.0, 212.0], [70.0, 82.0, 100.0]),
];
const PEOPLE: usize = 6;

/// The test person in the room, or one of the card people in front of a colour.
fn portrait(gpu: &Gpu, pose: &str, number: Option<usize>) -> Result<Texture> {
    shifted_portrait(gpu, pose, number, 0)
}

fn shifted_portrait(gpu: &Gpu, pose: &str, number: Option<usize>, shift: i32) -> Result<Texture> {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
    let file_pose = if pose == "room" { "neutral" } else { pose };
    let image = image::open(number.map_or_else(|| format!("{data}/{pose}.png"), |n| format!("{data}/people/{}_{file_pose}.webp", n % PEOPLE)))?.into_rgba8();
    let room = if number.is_none() { None } else if pose == "room" {
        Some(image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/effects/studio/studio.webp"))?.resize_to_fill(WIDTH, HEIGHT, imageops::FilterType::Triangle).into_rgb8())
    } else { None };
    let mut bytes = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for (x, y, _) in image.enumerate_pixels() {
        let p = image.get_pixel((x as i32 - shift).clamp(0, WIDTH as i32 - 1) as u32, y);
        let (inner, outer) = COLORS[number.unwrap_or(0) % COLORS.len()];
        let far = ((x as f32 - 640.0).hypot(y as f32 - 280.0) / 430.0).min(1.0);
        let a = f32::from(p[3]) / 255.0;
        bytes.extend([2, 1, 0].map(|c| (f32::from(p[c]) * a + room.as_ref().map_or(inner[c] + (outer[c] - inner[c]) * far, |im| f32::from(im.get_pixel(x, y)[c])) * (1.0 - a)) as u8));
        bytes.push(255);
    }
    let texture = gpu.sampled(WIDTH, HEIGHT, BGRA)?;
    gpu.lock().upload(&texture, None, &bytes, WIDTH * 4);
    Ok(texture)
}

/// The pose that shows an effect at its best.
fn pose(effect: &Effect) -> &'static str {
    let text = std::fs::read_to_string(effect.dir.join("effect.json")).unwrap_or_default();
    match effect.id.as_str() {
        "mega-mouth" | "big-mouth" | "derp" | "no-nose" | "potato" | "funny-potato" | "pickle" | "hearts" | "flowers" | "icecream" | "peanut" | "cartoon" | "warp" | "pizza" | "jellyfish" => "smile",
        "blur" => "room",
        "banana" | "broccoli" | "big-nose" => "neutral",
        _ if text.contains("jawOpen") => "open",
        _ => "neutral",
    }
}

/// Keep the finished composite, including live features and headwear.
fn badge(picture: &RgbaImage, id: &str) -> RgbaImage {
    let (side, y) = match id {
        "dog" | "puppy" | "bunny" | "rainbow" | "tongue-tied" => (600, 110),
        "king" | "gentleman" | "devil" => (536, 18),
        "flowers" | "slime" | "cat" => (510, 89),
        "face-swap" => (382, 222),
        "banana" | "potato" | "pickle" | "jellyfish" | "icecream" | "peanut" => (560, 76),
        "night-city" | "space" | "studio" | "blur" => (660, 34),
        _ => (430, 156),
    };
    let cut = imageops::crop_imm(picture, 640-side/2, y, side, side).to_image();
    imageops::resize(&cut, 128, 128, imageops::FilterType::Lanczos3)
}

fn play(gpu: &Arc<Gpu>, renderer: &mut Renderer, effect: &Effect, pose: &str, colors: Option<usize>, moments: &[f64]) -> Result<Vec<RgbaImage>> {
    let (calm, face) = (portrait(gpu, "neutral", colors)?, portrait(gpu, pose, colors)?);
    renderer.reset();
    renderer.set_effect(Some(effect.clone()))?;
    for i in 0..12 {
        renderer.process(&calm, f64::from(i) / 30.0)?;
    }
    let (mut out, mut frame) = (Vec::new(), 0);
    for &moment in moments {
        while f64::from(frame) / 30.0 < moment {
            renderer.process(&face, 0.4 + f64::from(frame) / 30.0)?;
            frame += 1;
        }
        out.push(to_image(gpu, &renderer.process(&face, 0.4 + moment)?)?);
    }
    Ok(out)
}

/// Two people side by side, small enough to share a card.
fn two_people(gpu: &Arc<Gpu>, renderer: &mut Renderer, effect: &Effect) -> Result<RgbaImage> {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/people");
    let mut scene = RgbaImage::from_pixel(WIDTH, HEIGHT, image::Rgba([150, 170, 186, 255]));
    for (file, x, y) in [("1_smile", 318, 180), ("0_neutral", 540, 180)] {
        let person = image::open(format!("{data}/{file}.webp"))?.into_rgba8();
        let small = imageops::resize(&imageops::crop_imm(&person, 280, 0, 720, 720).to_image(), 420, 420, imageops::FilterType::Triangle);
        imageops::overlay(&mut scene, &small, x, y);
    }
    let bytes: Vec<u8> = scene.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    let texture = gpu.sampled(WIDTH, HEIGHT, BGRA)?;
    gpu.lock().upload(&texture, None, &bytes, WIDTH * 4);
    renderer.reset();
    renderer.set_effect(Some(effect.clone()))?;
    let mut last = None;
    for i in 0..40 {
        last = Some(renderer.process(&texture, f64::from(i) / 30.0)?);
    }
    anyhow::ensure!(renderer.faces == 2, "{}: found {} faces", effect.id, renderer.faces);
    to_image(gpu, &last.context("picture")?)
}

// Feed actual movement to the same GPU pipeline as the live camera.
fn mosh_card(gpu: &Arc<Gpu>, renderer: &mut Renderer, effect: &Effect) -> Result<RgbaImage> {
    use goofcam::effect::MoshMode;
    let (person, shifts): (_, &[i32]) = match effect.mosh_mode().unwrap() {
        MoshMode::Break => (1, &[-55, 55]),
        MoshMode::Stretch => (2, &[-54, -42, -30]),
        MoshMode::Glide => (4, &[46, 34, 22, 10, -2, -14, -26, -38]),
    };
    renderer.reset();
    renderer.set_effect(Some(effect.clone()))?;
    let mut last = None;
    for (n, &offset) in shifts.iter().enumerate() {
        let texture = shifted_portrait(gpu, "smile", Some(person), offset)?;
        last = Some(renderer.process(&texture, n as f64 / 30.0)?);
    }
    to_image(gpu, &last.unwrap())
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (effects, problems) = effect::load_all(&root.join("../assets/effects"));
    anyhow::ensure!(problems.is_empty(), "{problems:#?}");
    let gpu = Gpu::new()?;
    let mut renderer = Renderer::new(&gpu)?;
    // `--open` shows everything with an open mouth.
    let (options, wanted): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    for id in &wanted {
        let effect = effects.iter().find(|e| e.id == *id).with_context(|| format!("no effect called {id}"))?;
        if effect.people() == 2 {
            std::fs::create_dir_all(root.join("../target/look"))?;
            two_people(&gpu, &mut renderer, effect)?.save(root.join(format!("../target/look/{id}.png")))?;
            continue;
        }
        let pictures = if options.iter().any(|a| a == "--angles") {
            let mut samples = Vec::new();
            for person in [1, 4] {
                let camera = portrait(&gpu, pose(effect), Some(person))?;
                renderer.reset();
                renderer.set_effect(Some(effect.clone()))?;
                let faces = renderer.studio_faces(&camera, 0.0, 10)?;
                for (i, yaw) in [-30.0, -10.0, 10.0, 30.0].into_iter().enumerate() {
                    let turn = goofcam::render::studio::Pose { yaw, pitch: yaw * 0.28, ..Default::default() };
                    let (frame, _) = renderer.studio_frame(&camera, &faces, &turn, i as f64 * 0.22)?;
                    samples.push(to_image(&gpu, &frame)?);
                }
            }
            samples
        } else if options.iter().any(|a| a == "--poses") {
            let mut samples = Vec::new();
            for (i, pose) in ["neutral", "smile", "open", "smile", "open", "neutral", "smile", "open"].iter().enumerate() {
                samples.extend(play(&gpu, &mut renderer, effect, pose, Some(i), &[0.35])?);
            }
            samples
        } else {
            play(&gpu, &mut renderer, effect, if options.is_empty() { pose(effect) } else { "open" }, None, &[0.10, 0.25, 0.4, 0.55, 0.7, 0.85, 1.0, 1.2])?
        };
        let mut sheet = RgbaImage::new(4 * 400, 2 * 400);
        for (i, p) in (0..).zip(&pictures) {
            let cut = imageops::crop_imm(p, 280, 0, 720, 720).to_image();
            imageops::replace(&mut sheet, &imageops::resize(&cut, 400, 400, imageops::FilterType::Triangle), i % 4 * 400, i / 4 * 400);
        }
        std::fs::create_dir_all(root.join("../target/look"))?;
        sheet.save(root.join(format!("../target/look/{id}.png")))?;
    }
    if !wanted.is_empty() {
        return Ok(());
    }
    let gallery = ["dog", "big-mouth", "popcat", "no-nose", "potato", "funny-potato", "pickle", "banana",
        "cat", "flowers", "hearts", "jellyfish", "slime", "pizza", "cartoon", "face-swap",
        "baby", "big-eyes", "warp", "disguise", "sunglasses", "neon", "glitch", "night-city"];
    let mut poster = RgbaImage::from_pixel(1260, 771, image::Rgba([21, 21, 25, 255]));
    let mosh_only = options.iter().any(|a| a == "--mosh");
    for (i, effect) in effects.iter().enumerate() {
        if mosh_only && effect.mosh_mode().is_none() { continue; }
        let person = match effect.id.as_str() {
            "freckles" | "glam" => 0,
            "potato" | "pickle" | "icecream" => 3,
            "dog" => 0,
            "puppy" => 1,
            _ => i,
        };
        let picture = if effect.mosh_mode().is_some() { mosh_card(&gpu, &mut renderer, effect)? } else if effect.people() == 2 { two_people(&gpu, &mut renderer, effect)? } else { play(&gpu, &mut renderer, effect, pose(effect), Some(person), &[if effect.id == "dog" { 0.36 } else { 0.95 }])?.remove(0) };
        let cut = if effect.people() == 2 {
            imageops::crop_imm(&picture, 640 - 172, 35, 344, 575).to_image()
        } else {
            imageops::crop_imm(&picture, 640 - 215, 0, 430, 720).to_image()
        };
        let card = imageops::resize(&cut, 216, 362, imageops::FilterType::Lanczos3);
        if let Some(n) = gallery.iter().position(|id| *id == effect.id) {
            let thumb = imageops::resize(&card, 144, 241, imageops::FilterType::Lanczos3);
            imageops::replace(&mut poster, &thumb, 12 + n as i64 % 8 * 156, 12 + n as i64 / 8 * 253);
        }
        badge(&picture, &effect.id).save(effect.dir.join("icon.png"))?;
        let file = std::io::BufWriter::new(std::fs::File::create(effect.dir.join("card.jpg"))?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 88).encode_image(&image::DynamicImage::from(card).into_rgb8())?;
    }
    if mosh_only { return Ok(()); }
    poster.save(root.join("../docs/effects.png"))?;
    println!("{} icons", effects.len());
    Ok(())
}
