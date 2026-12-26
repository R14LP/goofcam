//! A pretend webcam showing the drawn test person, swaying gently. For trying the app without a real face.
//!
//! cargo run --release --example fakecam -- [seconds] [neutral|smile|open]

use std::time::{Duration, Instant};

use virtualcam::{AppId, FrameRate, ManagedCameraManager, MediaFoundationRegistration, PixelFormat, VideoFormat};

const W: usize = 1280;
const H: usize = 720;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let seconds: f32 = args.next().map_or(Ok(30.0), |s| s.parse())?;
    let name = args.next().unwrap_or_else(|| "neutral".into());
    let image = image::open(format!("{}/tests/data/{name}.png", env!("CARGO_MANIFEST_DIR")))?.into_rgb8();
    let err = |e: virtualcam::Error| anyhow::anyhow!("{e}");
    let manager = ManagedCameraManager::for_app(AppId::new("goofcam-test").map_err(err)?);
    for old in manager.list().map_err(err)? {
        manager.unregister(old.id).map_err(err)?;
    }
    let info = manager.register(MediaFoundationRegistration::single("TestFace", VideoFormat::new(PixelFormat::Nv12, W as u32, H as u32, FrameRate::fps(30)))).map_err(err)?;
    goofcam::capture::init_thread()?;
    let link = goofcam::capture::cameras().into_iter().find(|c| c.name.starts_with("TestFace")).map(|c| c.link);
    println!("{}", link.unwrap_or_default());
    let mut camera = manager.open_registered(info.id).map_err(err)?;
    let start = Instant::now();
    let mut frame = vec![0_u8; W * H * 3 / 2];
    let mut count = 0_u32;
    while start.elapsed().as_secs_f32() < seconds {
        let shift = ((start.elapsed().as_secs_f32() * 1.5).sin() * 40.0) as i32 * 2;
        let pixel = |x: usize, y: usize| image.get_pixel((x as i32 + shift).clamp(0, W as i32 - 1) as u32, y as u32).0.map(f32::from);
        for y in 0..H {
            for x in 0..W {
                let [r, g, b] = pixel(x, y);
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                frame[y * W + x] = (16.0 + luma * 219.0 / 255.0) as u8;
                if y % 2 == 0 && x % 2 == 0 {
                    let at = W * H + y / 2 * W + x;
                    frame[at] = (128.0 + (b - luma) / 1.8556 * 224.0 / 255.0) as u8;
                    frame[at + 1] = (128.0 + (r - luma) / 1.5748 * 224.0 / 255.0) as u8;
                }
            }
        }
        camera.write_host(&frame).map_err(err)?;
        count += 1;
        if let Some(wait) = (start + Duration::from_micros(33_333) * count).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    drop(camera);
    manager.unregister(info.id).map_err(err)
}
