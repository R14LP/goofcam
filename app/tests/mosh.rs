//! Read each result before the renderer reuses its textures on the next frame.

use std::path::Path;

use goofcam::effect::Effect;
use goofcam::gpu::{BGRA, Gpu};
use goofcam::render::{HEIGHT, Renderer, WIDTH, to_image};

fn preset(id: &str) -> Effect {
    Effect::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/effects").join(id)).expect(id)
}

fn check(gpu: &Gpu, renderer: &mut Renderer, tick: u32, gray: impl Fn(u32) -> u8, expected: u8) {
    let source = gpu.sampled(WIDTH, HEIGHT, BGRA).expect("texture");
    let row: Vec<_> = (0..WIDTH).flat_map(|x| {
        let v = gray(x);
        [v, v, v, 255]
    }).collect();
    gpu.lock().upload(&source, None, &row.repeat(HEIGHT as usize), WIDTH * 4);
    let frame = renderer.process(&source, f64::from(tick) / 30.0).expect("process");
    let image = to_image(gpu, &frame).expect("read");
    for y in [100, 360, 604] {
        let pixel = image.get_pixel(720, y);
        assert!(pixel.0[..3].iter().all(|v| v.abs_diff(expected) <= 2),
            "frame {tick} at (720, {y}): expected gray {expected}, got {pixel:?}");
    }
}

#[test]
fn stretch_applies_the_motion_four_times() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    renderer.set_effect(Some(preset("mosh-stretch"))).expect("set");
    // At x=720 the ramp has 80 pixels of headroom before the nearest wrap.
    // Moving it left by 12 gives an exact block match with zero residual.
    let ramp = |x: u32| 64 + (x % 160) as u8;
    check(&gpu, &mut renderer, 0, ramp, 144);
    check(&gpu, &mut renderer, 1, |x| ramp(x + 12), 192);
}

#[test]
fn glide_replays_the_second_frames_delta_until_cleaned() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    renderer.set_effect(Some(preset("mosh-glide"))).expect("set");
    check(&gpu, &mut renderer, 0, |_| 40, 40);
    check(&gpu, &mut renderer, 1, |_| 60, 60);
    check(&gpu, &mut renderer, 2, |_| 180, 80);
    check(&gpu, &mut renderer, 3, |_| 10, 100);
    renderer.clean_mosh();
    check(&gpu, &mut renderer, 4, |_| 160, 160);
    check(&gpu, &mut renderer, 5, |_| 130, 130);
    check(&gpu, &mut renderer, 6, |_| 200, 100);
}

#[test]
fn break_holds_the_first_frame_until_reset_or_effect_change() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    renderer.set_effect(Some(preset("mosh-break"))).expect("set");
    check(&gpu, &mut renderer, 0, |_| 20, 20);
    check(&gpu, &mut renderer, 1, |_| 100, 60);
    check(&gpu, &mut renderer, 2, |_| 220, 120);
    renderer.reset();
    check(&gpu, &mut renderer, 3, |_| 180, 180);
    check(&gpu, &mut renderer, 4, |_| 60, 120);
    renderer.set_effect(Some(preset("mosh-glide"))).expect("switch");
    check(&gpu, &mut renderer, 5, |_| 30, 30);
    check(&gpu, &mut renderer, 6, |_| 70, 70);
    check(&gpu, &mut renderer, 7, |_| 200, 110);
}

#[test]
fn disabling_modes_keeps_decoding_until_clean_restores_passthrough() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    renderer.set_effect(Some(preset("mosh-break"))).expect("set");
    renderer.set_mosh(false, false, true);
    check(&gpu, &mut renderer, 0, |_| 40, 40);
    check(&gpu, &mut renderer, 1, |_| 120, 80);
    renderer.clean_mosh();
    check(&gpu, &mut renderer, 2, |_| 200, 200);
    check(&gpu, &mut renderer, 3, |_| 100, 150);
    renderer.set_mosh(false, false, false);
    check(&gpu, &mut renderer, 4, |_| 10, 110);
    renderer.clean_mosh();
    check(&gpu, &mut renderer, 5, |_| 10, 10);
    check(&gpu, &mut renderer, 6, |_| 80, 80);
}

#[test]
fn break_overrides_glide_and_glide_replays_motion_once_over_stretch() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    renderer.set_effect(Some(preset("mosh-stretch"))).expect("set");
    let ramp = |x: u32| 64 + (x % 160) as u8;
    renderer.set_mosh(true, false, false);
    check(&gpu, &mut renderer, 0, ramp, 144);
    check(&gpu, &mut renderer, 1, |x| ramp(x + 12), 192);
    renderer.set_mosh(true, true, true);
    check(&gpu, &mut renderer, 2, ramp, 168);
    // The live ramp is now stationary. Glide must still move the frozen 192 by 12.
    renderer.set_mosh(true, true, false);
    check(&gpu, &mut renderer, 3, ramp, 204);
    check(&gpu, &mut renderer, 4, ramp, 216);
}

#[test]
#[ignore = "GPU timing with NV12 readback"]
fn speed_mosh_presets() {
    let gpu = Gpu::new().expect("gpu");
    let mut renderer = Renderer::new(&gpu).expect("renderer");
    let portraits = ["2_smile", "3_neutral"].map(|name| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/people/{name}.webp"));
        let image = image::open(path).expect("portrait").to_rgba8();
        assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
        let bytes: Vec<_> = image.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let source = gpu.sampled(WIDTH, HEIGHT, BGRA).expect("texture");
        gpu.lock().upload(&source, None, &bytes, WIDTH * 4);
        source
    });
    let mut nv12 = Vec::new();
    for id in ["mosh-stretch", "mosh-glide", "mosh-break"] {
        renderer.set_effect(Some(preset(id))).expect("set");
        let mut ms = Vec::with_capacity(40);
        for tick in 0..44 {
            let start = std::time::Instant::now();
            let frame = renderer.process(&portraits[tick % 2], tick as f64 / 30.0).expect("process");
            renderer.nv12(&frame, &mut nv12).expect("nv12");
            if tick >= 4 {
                ms.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        ms.sort_unstable_by(f64::total_cmp);
        println!("{id} (40 frames): median {:.2} ms, p95 {:.2} ms", (ms[19] + ms[20]) / 2.0, ms[37]);
    }
}
