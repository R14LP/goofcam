//! Folders, pictures and packages.

use std::collections::BTreeSet;
use std::io::{Read as _, Seek, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context as _, Result, bail, ensure};
use image::{AnimationDecoder as _, ImageDecoder as _, RgbaImage, imageops};
use serde_json::{Value, json};

use crate::doc::{Doc, clean};
use crate::schema::Template;

/// The program refuses larger pictures.
pub const MAX_SIDE: u32 = 4096;
pub const MAX_FRAMES: usize = 256;
/// Limits for packages, which may come from strangers.
const MAX_FILES: usize = 64;
const MAX_BYTES: u64 = 64 << 20;
pub const PACKAGE: &str = "goofcam.zip";

/// Where the program looks for people's own effects.
pub fn own_effects() -> PathBuf {
    goofcam::settings::folder().join("effects")
}

pub use goofcam::effect::built_in;

fn work_root() -> PathBuf {
    std::env::temp_dir().join("goofcam-editor").join(std::process::id().to_string())
}

fn new_work() -> Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let dir = work_root().join(COUNT.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Removes this copy's temporary files.
pub fn clean_up() {
    let _ = std::fs::remove_dir_all(work_root());
}

/// A file name that is safe on every system and that the program accepts.
pub fn safe_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            'ı' => Some('i'),
            'ş' => Some('s'),
            'ğ' => Some('g'),
            'ç' => Some('c'),
            'ö' => Some('o'),
            'ü' => Some('u'),
            // The dot that lower-casing a Turkish capital İ leaves behind.
            '\u{307}' => None,
            c if c.is_ascii_alphanumeric() => Some(c),
            _ => Some('-'),
        })
        .collect();
    let short = plain.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").chars().take(40).collect::<String>();
    let short = short.trim_end_matches('-').to_owned();
    // Windows keeps these names for devices.
    let device = matches!(short.as_str(), "con" | "prn" | "aux" | "nul") || (short.len() == 4 && (short.starts_with("com") || short.starts_with("lpt")) && short.ends_with(|c: char| c.is_ascii_digit()));
    if short.is_empty() || device { format!("effect{}{short}", if device { "-" } else { "" }) } else { short }
}

fn free_name(dir: &Path, stem: &str, extension: &str) -> String {
    let dot = if extension.is_empty() { "" } else { "." };
    (1..).map(|n| if n == 1 { format!("{stem}{dot}{extension}") } else { format!("{stem}-{n}{dot}{extension}") }).find(|n| !dir.join(n).exists()).expect("endless")
}

/// Every picture the effect mentions.
pub fn pictures(value: &Value) -> BTreeSet<String> {
    let layers = value.get("layers").and_then(Value::as_array).into_iter().flatten();
    layers.flat_map(|l| ["texture", "image"].into_iter().filter_map(|k| l.get(k)?.as_str())).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && !name.starts_with('.')
}

// ---- opening and saving ----

pub fn from_template(template: &Template) -> Result<Doc> {
    let work = new_work()?;
    let layers: Value = serde_json::from_str(template.layers).context("template")?;
    let value = json!({ "name": { "en": "", "tr": "" }, "category": "funny", "author": "", "layers": layers, "_card": true });
    let doc = Doc::new(value, work, None);
    for name in pictures(&doc.value) {
        if name == "paint.png" { RgbaImage::new(1024, 1024) } else { placeholder() }.save(doc.work.join(name))?;
    }
    Ok(doc)
}

/// Opens an effect's folder. `copy` makes a new effect out of it.
pub fn open(dir: &Path, copy: bool) -> Result<Doc> {
    let path = dir.join("effect.json");
    let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).with_context(|| format!("mistake in {}", path.display()))?;
    ensure!(value.is_object(), "{}: not an effect", path.display());
    let work = new_work()?;
    for name in pictures(&value).into_iter().chain(["icon.png".to_owned(), "card.jpg".to_owned()]) {
        if plain(&name) && dir.join(&name).is_file() {
            std::fs::copy(dir.join(&name), work.join(&name))?;
        }
    }
    let map = value.as_object_mut().expect("checked");
    // Drawn again on every save, unless the effect came with a picture of its own.
    map.insert("_card".into(), json!(copy || !dir.join("card.jpg").is_file()));
    if copy {
        for key in ["order", "featured"] {
            map.remove(key);
        }
        for key in ["en", "tr"] {
            if let Some(Value::String(name)) = map.get_mut("name").and_then(|n| n.get_mut(key)) {
                name.push_str(" 2");
            }
        }
    }
    Ok(Doc::new(value, work, (!copy).then(|| dir.to_owned())))
}

/// Writes the effect to its folder, choosing one for a new effect.
pub fn save(doc: &mut Doc, root: &Path) -> Result<PathBuf> {
    let title = [doc.name(false), doc.name(true)].into_iter().find(|n| !n.trim().is_empty()).context("the effect has no name")?.to_owned();
    std::fs::create_dir_all(root)?;
    let target = doc.target.clone().unwrap_or_else(|| root.join(free_name(root, &safe_name(&title), "")));
    std::fs::create_dir_all(&target)?;
    let value = doc.clean();
    for name in pictures(&value).into_iter().chain(["icon.png".to_owned(), "card.jpg".to_owned()]) {
        ensure!(plain(&name), "a picture name cannot contain a path: {name}");
        let source = doc.work.join(&name);
        if source.is_file() {
            std::fs::copy(source, target.join(&name)).with_context(|| format!("cannot write {name}"))?;
        }
    }
    // Last and in one go, so the program never sees half an effect.
    let temp = target.join("effect.json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(&value)? + "\n")?;
    std::fs::rename(&temp, target.join("effect.json"))?;
    doc.target = Some(target.clone());
    doc.settle();
    doc.dirty = false;
    Ok(target)
}

// ---- pictures ----

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    // Larger ones are made smaller, but nothing may eat all the memory.
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(1 << 30);
    limits
}

fn read_picture(path: &Path) -> Result<RgbaImage> {
    let mut reader = image::ImageReader::open(path).with_context(|| format!("cannot open {}", path.display()))?.with_guessed_format()?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().with_context(|| format!("cannot read {}", path.display()))?;
    let turn = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).with_context(|| format!("cannot read {}", path.display()))?;
    // Phones store photos sideways and note the turn.
    picture.apply_orientation(turn);
    Ok(picture.into_rgba8())
}

fn fitted(picture: RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = picture.dimensions();
    let scale = f64::from(side) / f64::from(w.max(h));
    if scale >= 1.0 {
        return picture;
    }
    imageops::resize(&picture, ((f64::from(w) * scale) as u32).max(1), ((f64::from(h) * scale) as u32).max(1), imageops::FilterType::Lanczos3)
}

fn stem(path: &Path) -> String {
    safe_name(path.file_stem().and_then(|s| s.to_str()).unwrap_or("picture"))
}

/// A picture as it goes into an effect: its name, and how its frames are laid out if it moves.
#[derive(Debug)]
pub struct Imported {
    pub name: String,
    pub frames: u32,
    pub columns: u32,
    pub fps: Option<f64>,
}

fn store(work: &Path, stem: &str, picture: &RgbaImage) -> Result<String> {
    let name = free_name(work, stem, "webp");
    // Without loss, and much smaller than PNG.
    picture.save(work.join(&name)).with_context(|| format!("cannot write {name}"))?;
    Ok(name)
}

/// Copies pictures into the effect. One moving picture, or several still ones, become an animation.
pub fn import(work: &Path, paths: &[PathBuf]) -> Result<Imported> {
    let first = paths.first().context("no picture")?;
    let (frames, fps) = if paths.len() == 1 { read_frames(first)? } else {
        let mut paths = paths.to_vec();
        paths.sort_by_key(|p| natural(p));
        ensure!(paths.len() <= MAX_FRAMES, "at most {MAX_FRAMES} frames");
        (paths.iter().map(|p| read_picture(p)).collect::<Result<Vec<_>>>()?, None)
    };
    if let [single] = &frames[..] {
        return Ok(Imported { name: store(work, &stem(first), &fitted(single.clone(), MAX_SIDE))?, frames: 1, columns: 1, fps: None });
    }
    let (sheet, columns) = sheet(&frames)?;
    Ok(Imported { name: store(work, &stem(first), &sheet)?, frames: frames.len() as u32, columns, fps })
}

/// Sorts frame-2 before frame-10.
fn natural(path: &Path) -> (String, u64) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_lowercase();
    let digits = stem.chars().rev().take_while(char::is_ascii_digit).count();
    let (text, number) = stem.split_at(stem.len() - digits);
    (text.to_owned(), number.parse().unwrap_or(0))
}

fn read_frames(path: &Path) -> Result<(Vec<RgbaImage>, Option<f64>)> {
    let open = || Ok::<_, anyhow::Error>(std::io::BufReader::new(std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?));
    let mut frames = match image::ImageReader::new(open()?).with_guessed_format()?.format() {
        Some(image::ImageFormat::Gif) => {
            let mut decoder = image::codecs::gif::GifDecoder::new(open()?)?;
            decoder.set_limits(limits())?;
            decoder.into_frames()
        }
        Some(image::ImageFormat::WebP) => {
            let decoder = image::codecs::webp::WebPDecoder::new(open()?)?;
            if !decoder.has_animation() {
                return Ok((vec![read_picture(path)?], None));
            }
            decoder.into_frames()
        }
        _ => return Ok((vec![read_picture(path)?], None)),
    };
    let (mut pictures, mut time) = (Vec::new(), 0.0);
    // Kept small while reading, so a long animation does not fill the memory.
    for frame in frames.by_ref().take(MAX_FRAMES) {
        let frame = frame.with_context(|| format!("cannot read {}", path.display()))?;
        let (ms, per) = frame.delay().numer_denom_ms();
        time += f64::from(ms) / f64::from(per.max(1)) / 1000.0;
        pictures.push(fitted(frame.into_buffer(), 512));
    }
    ensure!(!pictures.is_empty(), "{}: no picture inside", path.display());
    let fps = (time > 0.0).then(|| (pictures.len() as f64 / time).clamp(1.0, 60.0).round());
    Ok((pictures, fps))
}

/// Puts frames into rows on one picture. Returns the picture and the frames per row.
pub fn sheet(frames: &[RgbaImage]) -> Result<(RgbaImage, u32)> {
    let count = frames.len() as u32;
    let (w, h) = frames.iter().fold((1, 1), |(w, h), f| (w.max(f.width()), h.max(f.height())));
    // The most square layout wastes the least.
    let columns = (1..=count).min_by_key(|c| (c * w).max(count.div_ceil(*c) * h)).context("no frames")?;
    let rows = count.div_ceil(columns);
    let scale = (f64::from(MAX_SIDE) / f64::from(columns * w)).min(f64::from(MAX_SIDE) / f64::from(rows * h)).min(1.0);
    let (cw, ch) = (((f64::from(w) * scale) as u32).max(1), ((f64::from(h) * scale) as u32).max(1));
    let mut out = RgbaImage::new(columns * cw, rows * ch);
    for (i, frame) in (0..).zip(frames) {
        let small;
        let frame = if scale < 1.0 {
            small = imageops::resize(frame, ((f64::from(frame.width()) * scale) as u32).clamp(1, cw), ((f64::from(frame.height()) * scale) as u32).clamp(1, ch), imageops::FilterType::Triangle);
            &small
        } else {
            frame
        };
        // Smaller frames sit in the middle of their cell.
        let (x, y) = (i % columns * cw + (cw - frame.width()) / 2, i / columns * ch + (ch - frame.height()) / 2);
        imageops::replace(&mut out, frame, i64::from(x), i64::from(y));
    }
    Ok((out, columns))
}

/// Stands in until people choose their own picture.
pub fn placeholder() -> RgbaImage {
    RgbaImage::from_fn(512, 512, |x, y| {
        let edge = x.min(y).min(511 - x).min(511 - y);
        let line = edge < 10 || x.abs_diff(y) < 3 || (511 - x).abs_diff(y) < 3;
        if line { image::Rgba([255, 255, 255, 235]) } else if (x / 32 + y / 32) % 2 == 0 { image::Rgba([58, 160, 255, 130]) } else { image::Rgba([30, 90, 160, 130]) }
    })
}

/// A photo to try the effect on.
pub fn photo(path: &Path) -> Result<RgbaImage> {
    Ok(fitted(read_picture(path)?, 2560))
}

/// The face texture's outline, to draw on in another program.
pub fn save_template(path: &Path, lines: &[[[f32; 2]; 2]]) -> Result<()> {
    const SIDE: f32 = 2048.0;
    let mut out = RgbaImage::new(SIDE as u32, SIDE as u32);
    for [a, b] in lines {
        let steps = ((a[0] - b[0]).hypot(a[1] - b[1]) * SIDE * 2.0).ceil().max(1.0);
        for i in 0..=steps as u32 {
            let t = i as f32 / steps;
            let (x, y) = ((a[0] + (b[0] - a[0]) * t) * SIDE, (a[1] + (b[1] - a[1]) * t) * SIDE);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                if let Some(p) = out.get_pixel_mut_checked(x as u32 + dx, y as u32 + dy) {
                    *p = image::Rgba([0, 0, 0, 160]);
                }
            }
        }
    }
    out.save(path).with_context(|| format!("cannot write {}", path.display()))
}

/// The two pictures of the effect list, cut from a finished 1280x720 picture.
pub fn save_card(work: &Path, picture: &RgbaImage) -> Result<()> {
    let (w, h) = picture.dimensions();
    let wide = h * 216 / 362;
    let card = imageops::resize(&imageops::crop_imm(picture, (w - wide) / 2, 0, wide, h).to_image(), 216, 362, imageops::FilterType::Lanczos3);
    let file = std::io::BufWriter::new(std::fs::File::create(work.join("card.jpg"))?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(file, 88).encode_image(&image::DynamicImage::from(card).into_rgb8())?;
    let side = h * 5 / 8;
    imageops::resize(&imageops::crop_imm(picture, (w - side) / 2, h / 8, side, side).to_image(), 128, 128, imageops::FilterType::Lanczos3).save(work.join("icon.png"))?;
    Ok(())
}

// ---- packages ----

/// Writes one file that holds the whole saved effect, for giving it to others.
pub fn export(folder: &Path, path: &Path) -> Result<()> {
    let id = folder.file_name().and_then(|n| n.to_str()).context("effect folder")?;
    let text = std::fs::read_to_string(folder.join("effect.json"))?;
    let value = clean(&serde_json::from_str(&text)?);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).with_context(|| format!("cannot write {}", path.display()))?);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for name in std::iter::once("effect.json".to_owned()).chain(pictures(&value)).chain(["icon.png".to_owned(), "card.jpg".to_owned()]) {
        let file = folder.join(&name);
        if plain(&name) && file.is_file() {
            zip.start_file(format!("{id}/{name}"), options)?;
            zip.write_all(&std::fs::read(file)?)?;
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Unpacks somebody's effect into `root`, under a name that is still free. Only known kinds of files are taken.
pub fn install(source: impl std::io::Read + Seek, root: &Path) -> Result<PathBuf> {
    let mut zip = zip::ZipArchive::new(source).context("not an effect package")?;
    ensure!(zip.len() <= MAX_FILES, "too many files in this package");
    let (mut files, mut total, mut id) = (Vec::new(), 0, None);
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        // Only the last part of a path counts, so nothing can land outside the effect's folder.
        let path = file.name()?.replace('\\', "/");
        let mut parts = path.rsplit('/');
        let name = parts.next().unwrap_or_default().to_owned();
        let known = name == "effect.json" || [".png", ".webp", ".jpg", ".jpeg"].iter().any(|e| name.to_lowercase().ends_with(e));
        if !plain(&name) || !known || name.chars().any(|c| c.is_control() || "<>\"|?*".contains(c)) {
            continue;
        }
        if name == "effect.json" {
            id = Some(safe_name(parts.next().unwrap_or("effect")));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES - total + 1).read_to_end(&mut bytes)?;
        total += bytes.len() as u64;
        ensure!(total <= MAX_BYTES, "this package is too large");
        files.push((name, bytes));
    }
    let Some(id) = id else { bail!("there is no effect in this package") };
    std::fs::create_dir_all(root)?;
    let target = root.join(free_name(root, &id, ""));
    std::fs::create_dir_all(&target)?;
    let done = files.iter().try_for_each(|(name, bytes)| std::fs::write(target.join(name), bytes)).map_err(anyhow::Error::from).and_then(|()| goofcam::effect::Effect::load(&target).map(drop));
    if let Err(e) = done {
        // Ours, made a moment ago.
        let _ = std::fs::remove_dir_all(&target);
        return Err(e);
    }
    Ok(target)
}
