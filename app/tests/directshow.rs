//! Virtual cameras of the old kind, such as the one of OBS.

use std::time::{Duration, Instant};

use goofcam::capture::{self, Camera};
use goofcam::gpu::Gpu;
use goofcam::directshow;

#[test]
fn only_software_cameras_are_listed() {
    capture::init_thread().expect("media foundation");
    let old = directshow::cameras();
    assert!(old.iter().all(|c| directshow::is_directshow(&c.link) && !c.name.is_empty()));
    // They stand in the same list as the others, each once.
    let all = capture::cameras();
    for camera in &old {
        println!("{}", camera.name);
        assert_eq!(all.iter().filter(|c| c.link == camera.link).count(), 1);
    }
    let gone = Camera::open(&Gpu::new().expect("gpu"), "@device:sw:{860BB310-5D01-11D0-BD3B-00A0C911CE86}\\gone", false);
    assert!(gone.is_err());
}

/// Opens the camera whose name contains GOOFCAM_DIRECTSHOW, twice, for three seconds each. Keeps no picture.
/// cargo test --profile fast --test directshow -- --ignored --nocapture
#[test]
#[ignore = "needs a virtual camera"]
fn a_real_virtual_camera() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let wanted = std::env::var("GOOFCAM_DIRECTSHOW").expect("GOOFCAM_DIRECTSHOW");
    let info = directshow::cameras().into_iter().find(|c| c.name.contains(&wanted)).expect("camera");
    for _ in 0..2 {
        let start = Instant::now();
        let mut camera = Camera::open(&gpu, &info.link, false).expect("open");
        let (mut count, mut last, mut first) = (0, None, None);
        while first.is_none_or(|f: Instant| f.elapsed() < Duration::from_secs(3)) {
            assert!(start.elapsed() < Duration::from_secs(20), "no pictures");
            if let Some(picture) = camera.next_frame().expect("camera") {
                first.get_or_insert_with(Instant::now);
                (count, last) = (count + 1, Some(picture));
            }
        }
        let last = last.expect("picture");
        println!("{}: {}x{}, {:.1} fps, first picture after {:?}", info.name, last.width, last.height, count as f32 / 3.0, first.expect("picture") - start);
        let closing = Instant::now();
        drop(camera);
        println!("closed after {:?}", closing.elapsed());
    }
}
