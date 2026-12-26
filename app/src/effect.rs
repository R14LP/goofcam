//! The effect file format: a folder with `effect.json` and its images.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

/// Images larger than this only waste memory at 720p.
const MAX_IMAGE: u32 = 4096;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectFile {
    pub name: Names,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub order: i32,
    /// Shown on the first page.
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub author: String,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Names {
    pub en: String,
    pub tr: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoshMode { Stretch, Glide, Break }

impl MoshMode {
    pub fn switches(self) -> [bool; 3] {
        [self == Self::Stretch, self == Self::Glide, self == Self::Break]
    }
}

fn four() -> u8 { 4 }
fn half() -> f32 { 0.5 }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    Cartoon,
    Neon,
    Glitch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Add,
}

/// One landmark, or the middle of several.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Anchor {
    One(usize),
    Middle(Vec<usize>),
}

/// Fades a layer in when an expression gets strong enough.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub expression: String,
    pub above: f32,
}

/// Follow this instead of an expression to show an object from the side the head turns to, in degrees.
pub const HEAD_YAW: &str = "headYaw";

/// Picks an animation frame from the strength of an expression, or from `headYaw`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    pub expression: String,
    /// Strength that shows the first frame, and the last.
    pub from: f32,
    pub to: f32,
}

/// An oval on the face. Sizes and shifts are in face widths along the face's own axes.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub at: Anchor,
    pub size: [f32; 2],
    #[serde(default)]
    pub shift: [f32; 2],
    /// Two face points whose distance is added to the height, so an open mouth still fits.
    #[serde(default)]
    pub stretch: Option<[usize; 2]>,
}

/// A piece of the camera picture drawn again somewhere else.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Middle of the piece to copy.
    pub at: Anchor,
    pub size: [f32; 2],
    #[serde(default)]
    pub stretch: Option<[usize; 2]>,
    /// How far in front of the target point it floats, in face widths.
    #[serde(default)]
    pub depth: f32,
    /// Where it goes, seen from `to`, or from its old place without one.
    #[serde(default)]
    pub to: Option<Anchor>,
    /// Normalized screen x/y and a reference width in frame heights.
    #[serde(default)]
    pub screen: Option<[f32; 3]>,
    /// Confine a mouth patch to the tracked outer lip line and its soft margin.
    #[serde(default, rename = "lipMask")]
    pub lip_mask: bool,
    #[serde(default)]
    pub shift: [f32; 2],
    #[serde(default = "one")]
    pub scale: f32,
    /// Degrees, clockwise.
    #[serde(default)]
    pub turn: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WarpPoint {
    pub at: Anchor,
    /// Face widths.
    pub radius: f32,
    /// Positive magnifies, negative shrinks.
    #[serde(default)]
    pub bulge: f32,
    /// Moves the area, in face widths along the face's own axes.
    #[serde(default)]
    pub shift: [f32; 2],
}

fn one() -> f32 {
    1.0
}
fn one_frame() -> u32 {
    1
}
fn frame_rate() -> f32 {
    15.0
}
fn soft_edge() -> f32 {
    0.35
}
fn white() -> [f32; 3] {
    [1.0; 3]
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Layer {
    Mosh {
        mode: MoshMode,
        #[serde(default = "four")]
        repeats: u8,
        #[serde(default = "half")]
        opacity: f32,
    },
    /// Whole-picture colour look.
    Color {
        #[serde(default = "one")]
        saturation: f32,
        #[serde(default = "one")]
        contrast: f32,
        #[serde(default)]
        brightness: f32,
        #[serde(default)]
        vignette: f32,
        #[serde(default)]
        tint: [f32; 3],
        #[serde(default)]
        tint_amount: f32,
        #[serde(default)]
        shadows: [f32; 3],
        #[serde(default)]
        shadows_amount: f32,
        #[serde(default)]
        highlights: [f32; 3],
        #[serde(default)]
        highlights_amount: f32,
        #[serde(default)]
        grain: f32,
        #[serde(default)]
        posterize: f32,
        #[serde(default)]
        hue: f32,
    },
    /// Bends the picture around face points.
    Warp { points: Vec<WarpPoint> },
    /// Skin smoothing.
    Retouch {
        amount: f32,
        #[serde(default)]
        brighten: f32,
    },
    /// An image wrapped onto the face mesh (makeup, face paint).
    FaceTexture {
        texture: String,
        #[serde(default)]
        blend: BlendMode,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default = "white")]
        tint: [f32; 3],
        #[serde(default)]
        trigger: Option<Trigger>,
    },
    /// A flat image attached to the head, turning with it.
    Sprite {
        texture: String,
        at: Anchor,
        /// Face widths; the height follows from the image.
        width: f32,
        /// Right and down from the anchor, then towards the camera, in face widths.
        #[serde(default)]
        offset: [f32; 3],
        #[serde(default)]
        blend: BlendMode,
        #[serde(default = "one")]
        opacity: f32,
        /// Gentle swinging, in degrees.
        #[serde(default)]
        sway: f32,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        trigger: Option<Trigger>,
        /// The image holds this many animation frames, in rows of `columns`.
        #[serde(default = "one_frame")]
        frames: u32,
        #[serde(default)]
        columns: Option<u32>,
        /// Frames per second. The animation repeats, and starts over with every trigger.
        #[serde(default = "frame_rate")]
        fps: f32,
        /// Choose the frame by expression instead of time.
        #[serde(default)]
        follow: Option<Follow>,
        /// Finish one play even after the expression ends. Wait for release before replaying.
        #[serde(default)]
        once: bool,
        /// Freeze this clip's position on the glass from this zero-based frame.
        #[serde(default)]
        pin_at: Option<u32>,
        /// Select the second half of a headYaw sheet while this expression is held.
        #[serde(default)]
        alternate: Option<Trigger>,
        /// Response of the lower half to sudden motion.
        #[serde(default)]
        flex: f32,
        /// Edge recession as a fraction of sprite width.
        #[serde(default)]
        curve: f32,
        /// Tilt with the head but do not turn away: for images that already show the turn.
        #[serde(default)]
        billboard: bool,
    },
    /// Puts each of two faces on the other person.
    FaceSwap {},
    /// Whole-picture styles.
    Style { look: Look },
    /// Paints skin over parts of the face, then draws pieces of the camera picture elsewhere.
    FaceParts {
        #[serde(default)]
        erase: Vec<Area>,
        #[serde(default)]
        parts: Vec<Part>,
        /// How much of each piece fades out, from 0 to 1.
        #[serde(default = "soft_edge")]
        feather: f32,
        /// Lets the skin around eyes and mouth disappear, so they sit on whatever is behind.
        #[serde(default)]
        melt: f32,
    },
    /// Eye colour.
    Iris {
        color: [f32; 3],
        #[serde(default = "one")]
        opacity: f32,
    },
    /// Replaces everything behind the person: `blur`, `image` or `color`.
    Background {
        #[serde(default)]
        blur: f32,
        #[serde(default)]
        image: Option<String>,
        #[serde(default)]
        color: Option<[f32; 3]>,
    },
    /// An image over the whole picture.
    Overlay {
        texture: String,
        #[serde(default)]
        blend: BlendMode,
        #[serde(default = "one")]
        opacity: f32,
    },
}

impl Layer {
    pub fn image(&self) -> Option<&str> {
        match self {
            Self::FaceTexture { texture, .. } | Self::Sprite { texture, .. } | Self::Overlay { texture, .. } => Some(texture),
            Self::Background { image, .. } => image.as_deref(),
            _ => None,
        }
    }

    /// Every expression name this layer reacts to.
    fn expressions(&self) -> impl Iterator<Item = &str> {
        let follow = if let Self::Sprite { follow: Some(f), .. } = self && f.expression != HEAD_YAW { Some(f.expression.as_str()) } else { None };
        let alternate = if let Self::Sprite { alternate: Some(t), .. } = self { Some(t.expression.as_str()) } else { None };
        self.trigger().map(|t| t.expression.as_str()).into_iter().chain(follow).chain(alternate)
    }

    fn trigger(&self) -> Option<&Trigger> {
        match self {
            Self::FaceTexture { trigger, .. } | Self::Sprite { trigger, .. } => trigger.as_ref(),
            _ => None,
        }
    }
}

/// An effect found on disk; images are only opened when it is selected.
#[derive(Clone, Debug)]
pub struct Effect {
    /// Folder name, used in settings.
    pub id: String,
    pub dir: PathBuf,
    pub file: EffectFile,
}

impl Effect {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("effect.json");
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let file: EffectFile = serde_json::from_str(&text).with_context(|| format!("mistake in {}", path.display()))?;
        let mut has_mosh = false;
        for layer in &file.layers {
            if let Layer::Mosh { repeats, opacity, .. } = layer {
                if has_mosh || !(1..=4).contains(repeats) || !(0.0..=1.0).contains(opacity) {
                    bail!("{}: only one mosh layer, repeats in 1..4 and opacity in 0..1", path.display());
                }
                has_mosh = true;
            }
            let anchors: Vec<&Anchor> = match layer {
                Layer::Sprite { at, .. } => vec![at],
                Layer::Warp { points } => points.iter().map(|p| &p.at).collect(),
                Layer::FaceParts { erase, parts, .. } => erase.iter().map(|a| &a.at).chain(parts.iter().flat_map(|p| std::iter::once(&p.at).chain(&p.to))).collect(),
                _ => Vec::new(),
            };
            if let Layer::FaceParts { erase, parts, .. } = layer
                && erase.iter().map(|a| a.stretch).chain(parts.iter().map(|p| p.stretch)).flatten().flatten().any(|i| i >= crate::tracker::LANDMARKS)
            {
                bail!("{}: face points go from 0 to 477", path.display());
            }
            for anchor in anchors {
                let list = match anchor {
                    Anchor::One(i) => std::slice::from_ref(i),
                    Anchor::Middle(list) => list,
                };
                if list.is_empty() || list.iter().any(|&i| i >= crate::tracker::LANDMARKS) {
                    bail!("{}: face points go from 0 to 477", path.display());
                }
            }
            if let Some(name) = layer.expressions().find(|n| !crate::tracker::EXPRESSIONS.contains(n)) {
                bail!("{}: unknown expression {name}", path.display());
            }
            if let Layer::FaceParts { parts, .. } = layer
                && parts.iter().any(|p| p.lip_mask && (!matches!(&p.at, Anchor::Middle(indices) if indices == &[0, 17]) || p.stretch != Some([0, 17])))
            {
                bail!("{}: lipMask requires at and stretch both set to [0,17]", path.display());
            }
            if let Layer::FaceParts { parts, .. } = layer
                && parts.iter().any(|p| p.screen.is_some_and(|[x,y,w]| p.to.is_some() || p.depth != 0.0 ||
                    !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) || !(0.001..=2.0).contains(&w)))
            {
                bail!("{}: screen needs x/y in 0..1 and width in 0.001..2, without to or depth", path.display());
            }
            if let Layer::Sprite { frames, columns, once, pin_at, alternate, trigger, follow, fps, flex, curve, .. } = layer {
                if *frames == 0 || *frames > 256 || columns.is_some_and(|c| c == 0 || c > *frames) {
                    bail!("{}: frames go from 1 to 256, columns from 1 to frames", path.display());
                }
                if !(0.0..=0.25).contains(curve) {
                    bail!("{}: curve must be in 0..0.25", path.display());
                }
                if !(0.0..=1.0).contains(flex) {
                    bail!("{}: flex must be in 0..1", path.display());
                }
                if pin_at.is_some_and(|n| !once || n >= *frames || *flex != 0.0) {
                    bail!("{}: pinAt requires once, an existing frame and no flex", path.display());
                }
                if *once && (follow.is_some() || !trigger.as_ref().is_some_and(|t| (0.01..=1.0).contains(&t.above)) || !(0.1..=120.0).contains(fps)) {
                    bail!("{}: once requires a trigger (0.01..1), fps in 0.1..120 and no follow", path.display());
                }
                if let Some(t) = alternate
                    && (trigger.is_some() || *frames < 4 || frames % 2 != 0 || !(0.01..=1.0).contains(&t.above)
                        || !follow.as_ref().is_some_and(|f| f.expression == HEAD_YAW && f.from != f.to && f.from.abs() <= 180.0 && f.to.abs() <= 180.0))
                {
                    bail!("{}: alternate needs two equal headYaw sequences, threshold 0.01..1 and no trigger", path.display());
                }
            }
        }
        let id = dir.file_name().and_then(|n| n.to_str()).context("effect folder name")?.to_owned();
        Ok(Self { id, dir: dir.to_owned(), file })
    }

    /// Opens an image that belongs to this effect. Effects may come from
    /// strangers, so names must stay inside the effect's own folder.
    pub fn open_image(&self, name: &str) -> Result<image::RgbaImage> {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
            bail!("{}: image names cannot contain a path: {name}", self.id);
        }
        open_image(&self.dir.join(name))
    }

    pub fn mosh_mode(&self) -> Option<MoshMode> {
        self.file.layers.iter().find_map(|l| match l {
            Layer::Mosh { mode, .. } => Some(*mode),
            _ => None,
        })
    }

    pub fn needs_face(&self) -> bool {
        self.file.layers.iter().any(|l| matches!(l, Layer::Warp { .. } | Layer::Retouch { .. } | Layer::FaceTexture { .. } | Layer::Sprite { .. } | Layer::Iris { .. } | Layer::FaceParts { .. } | Layer::FaceSwap {}))
    }

    pub fn needs_expressions(&self) -> bool {
        self.file.layers.iter().any(|l| l.expressions().next().is_some())
    }

    /// How many people it takes.
    pub fn people(&self) -> usize {
        if self.file.layers.iter().any(|l| matches!(l, Layer::FaceSwap {})) { 2 } else { usize::from(self.needs_face()) }
    }

    pub fn needs_segmentation(&self) -> bool {
        self.file.layers.iter().any(|l| matches!(l, Layer::Background { .. }))
    }
}

pub fn open_image(path: &Path) -> Result<image::RgbaImage> {
    let mut reader = image::ImageReader::open(path).with_context(|| format!("cannot open {}", path.display()))?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE);
    limits.max_image_height = Some(MAX_IMAGE);
    reader.limits(limits);
    Ok(reader.decode().with_context(|| format!("cannot read {}", path.display()))?.into_rgba8())
}

/// Effects that came with the program: next to it, or in the source tree while developing.
pub fn built_in() -> PathBuf {
    let installed = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("effects")));
    installed.filter(|p| p.is_dir()).unwrap_or_else(|| Path::new(env!("GOOFCAM_SOURCE")).join("../assets/effects"))
}

/// Loads every effect below `root`. Broken ones are reported, not fatal.
pub fn load_all(root: &Path) -> (Vec<Effect>, Vec<String>) {
    let (mut effects, mut problems) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if entry.path().join("effect.json").is_file() {
            match Effect::load(&entry.path()) {
                Ok(e) => effects.push(e),
                Err(e) => problems.push(format!("{e:#}")),
            }
        }
    }
    effects.sort_by(|a, b| (a.file.order, &a.id).cmp(&(b.file.order, &b.id)));
    (effects, problems)
}
