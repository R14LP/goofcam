//! What the effect is worked on: the webcam, live, or a photo. The people that come with the program
//! are only for the pictures in the effect list and for tests.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Context as _, Result};
use goofcam::capture::{self, Camera, CameraInfo, Loan};
use goofcam::gpu::{BGRA, Gpu, Texture};
use goofcam::network;
use goofcam::render::{HEIGHT, WIDTH};
use image::{Rgba, RgbaImage, imageops};

use crate::files;

macro_rules! people {
    ($($n:literal),*) => { [$([
        include_bytes!(concat!("../../app/tests/data/people/", $n, "_neutral.webp")),
        include_bytes!(concat!("../../app/tests/data/people/", $n, "_smile.webp")),
        include_bytes!(concat!("../../app/tests/data/people/", $n, "_open.webp")),
    ]),*] };
}
/// People without a background, in three moods each.
static PEOPLE: [[&[u8]; 3]; 6] = people!("0", "1", "2", "3", "4", "5");

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Which person, and the mood: calm, smile, or open mouth.
    Person(usize, usize),
    /// Two people side by side.
    Pair,
    Photo(PathBuf),
    /// The webcam that `Editor::camera` names.
    Camera,
}


fn person(n: usize, pose: usize) -> Result<RgbaImage> {
    Ok(image::load_from_memory(PEOPLE[n % PEOPLE.len()][pose % 3]).context("person")?.into_rgba8())
}

/// A still source as a texture.
pub fn picture(gpu: &Gpu, source: &Source) -> Result<Texture> {
    let backdrop = || RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let far = ((x as f32 - 640.0).hypot(y as f32 - 300.0) / 760.0).min(1.0);
        Rgba([176.0 - 84.0 * far, 188.0 - 82.0 * far, 204.0 - 78.0 * far, 255.0].map(|v| v as u8))
    });
    let image = match source {
        Source::Photo(path) => files::photo(path)?,
        Source::Pair => {
            let mut scene = backdrop();
            for (n, pose, x) in [(2, 1, 0), (3, 0, 640)] {
                imageops::overlay(&mut scene, &imageops::crop_imm(&person(n, pose)?, 320, 0, 640, 720).to_image(), x, 0);
            }
            scene
        }
        Source::Person(n, pose) => {
            let mut scene = backdrop();
            imageops::overlay(&mut scene, &person(*n, *pose)?, 0, 0);
            scene
        }
        Source::Camera => anyhow::bail!("a camera is not a still picture"),
    };
    let texture = gpu.sampled(image.width(), image.height(), BGRA)?;
    let bytes: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    gpu.lock().upload(&texture, None, &bytes, image.width() * 4);
    Ok(texture)
}

type Mail = Arc<Mutex<Option<Result<Texture>>>>;

/// The webcams, and the network cameras from the program's settings.
pub fn cameras() -> Vec<CameraInfo> {
    capture::all_cameras(&goofcam::settings::Settings::load().network)
}

/// The camera to begin with: the one chosen in the program, else the first real one.
pub fn preferred(cameras: &[CameraInfo], chosen: Option<&str>) -> Option<String> {
    let first = cameras.iter().find(|c| Some(c.link.as_str()) == chosen).or_else(|| cameras.iter().find(|c| c.link.contains("usb#")));
    first.or(cameras.first()).map(|c| c.link.clone())
}

/// Reads the webcam on a thread of its own, so waiting for pictures never holds up the window.
pub struct Feed {
    stop: Arc<AtomicBool>,
    mail: Mail,
    thread: Option<JoinHandle<()>>,
    /// Keeps the program away from the camera meanwhile.
    _loan: Option<Loan>,
}

impl Feed {
    pub fn start(gpu: &Arc<Gpu>, link: String, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let loan = Loan::new().ok();
        let (stop, mail) = (Arc::new(AtomicBool::new(false)), Mail::default());
        let (gpu, stopped, out) = (gpu.clone(), stop.clone(), mail.clone());
        let thread = std::thread::spawn(move || {
            let read = |shared| -> Result<()> {
                let mut camera = Camera::open(&gpu, &link, shared)?;
                while !stopped.load(Ordering::Relaxed) {
                    if let Some(frame) = camera.next_frame()? {
                        *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Ok(frame));
                        wake();
                    }
                }
                Ok(())
            };
            let mut result = capture::init_thread().and_then(|()| read(false));
            // Somebody else controls it, so look over their shoulder.
            if result.is_err() && !network::is_network(&link) && !stopped.load(Ordering::Relaxed) {
                result = read(true).or(result);
            }
            if let Err(e) = result {
                *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(e));
                wake();
            }
        });
        Self { stop, mail, thread: Some(thread), _loan: loan }
    }

    /// The newest picture that was not taken yet.
    pub fn take(&self) -> Option<Result<Texture>> {
        self.mail.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Waits, so the camera is free again before it is opened anew.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
