//! Network cameras, played by a tiny RTSP server in this file that sends `data/clip.h264`:
//! red, green and blue quarters, and a moving test picture in the last one.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use goofcam::capture::{self, Camera};
use goofcam::gpu::{Gpu, Texture};
use goofcam::network;
use goofcam::render::to_image;

static CLIP: &[u8] = include_bytes!("data/clip.h264");
/// Its first picture, a little lower, with the standard Huffman tables that RTP expects.
static STILL: &[u8] = include_bytes!("data/clip.jpg");
/// admin:p@ss
const LOGIN: &str = "Authorization: Basic YWRtaW46cEBzcw==";

#[derive(Default)]
struct Seen {
    logins: AtomicUsize,
    teardown: AtomicBool,
}

struct Server {
    port: u16,
    seen: Arc<Seen>,
}

/// Hangs up after `frames` pictures. Sends either the clip or `STILL` over and over.
fn serve(frames: usize, jpeg: bool) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("port");
    let (port, seen) = (listener.local_addr().expect("address").port(), Arc::new(Seen::default()));
    let shared = seen.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let seen = shared.clone();
            std::thread::spawn(move || talk(client, port, frames, jpeg, &seen));
        }
    });
    Server { port, seen }
}

fn talk(mut out: TcpStream, port: u16, frames: usize, jpeg: bool, seen: &Arc<Seen>) -> Option<()> {
    let mut input = BufReader::new(out.try_clone().ok()?).lines();
    loop {
        let head: Vec<String> = input.by_ref().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
        let method = head.first()?.split(' ').next()?;
        let number = head.iter().find(|l| l.starts_with("CSeq"))?;
        let mut answer = |status: &str, more: &str| write!(out, "RTSP/1.0 {status}\r\n{number}\r\n{more}\r\n").ok();
        if head.iter().any(|l| l.starts_with("Authorization")) {
            seen.logins.fetch_add(1, Ordering::Relaxed);
        }
        if !head.iter().any(|l| l.eq_ignore_ascii_case(LOGIN)) {
            answer("401 Unauthorized", "WWW-Authenticate: Basic realm=\"cam\"\r\n")?;
            continue;
        }
        match method {
            "DESCRIBE" => {
                let video = if jpeg { "26\r\n" } else { "96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1\r\n" };
                let sdp = format!("v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=cam\r\nt=0 0\r\nm=audio 0 RTP/AVP 0\r\na=control:a\r\nm=video 0 RTP/AVP {video}a=control:v\r\n");
                answer("200 OK", &format!("Content-Type: application/sdp\r\nContent-Base: rtsp://127.0.0.1:{port}/live/\r\nContent-Length: {}\r\n\r\n{}", sdp.len(), sdp.trim_end_matches("\r\n")))?;
            }
            "SETUP" => answer("200 OK", "Session: 1\r\nTransport: RTP/AVP/TCP;unicast;interleaved=0-1\r\n")?,
            "PLAY" => {
                answer("200 OK", "Session: 1\r\n")?;
                break;
            }
            _ => answer("200 OK", "")?,
        }
    }
    let watch = seen.clone();
    std::thread::spawn(move || for line in input.map_while(Result::ok) {
        if line.starts_with("TEARDOWN") {
            watch.teardown.store(true, Ordering::Relaxed);
        }
    });
    // One picture per slice; the parameter sets go with the picture after them.
    let units: Vec<&[u8]> = if jpeg { vec![STILL] } else { split(CLIP) };
    let (mut sequence, mut sent) = (0_u16, 0_usize);
    for unit in units.iter().cycle() {
        let picture = jpeg || matches!(unit[0] & 31, 1 | 5);
        let parts: Vec<Vec<u8>> = if jpeg {
            jpeg_parts(unit)
        } else if unit.len() <= 1200 {
            vec![unit.to_vec()]
        } else {
            let count = unit[1..].chunks(1200).count();
            unit[1..].chunks(1200).enumerate().map(|(i, c)| {
                let edge = u8::from(i == 0) << 7 | u8::from(i + 1 == count) << 6;
                [&[unit[0] & 0xE0 | 28, edge | unit[0] & 31], c].concat()
            }).collect()
        };
        for (i, part) in parts.iter().enumerate() {
            let last = picture && i + 1 == parts.len();
            let time = (sent as u32 * 6000).to_be_bytes();
            let mut packet = vec![b'$', 0];
            packet.extend((part.len() as u16 + 12).to_be_bytes());
            packet.extend([0x80, if jpeg { 26 } else { 96 } | u8::from(last) << 7]);
            packet.extend(sequence.to_be_bytes());
            packet.extend(time);
            packet.extend([0, 0, 0, 7]);
            packet.extend(part);
            out.write_all(&packet).ok()?;
            sequence = sequence.wrapping_add(1);
        }
        if picture {
            sent += 1;
            std::thread::sleep(Duration::from_millis(15));
        }
        if sent == frames {
            break;
        }
    }
    out.shutdown(std::net::Shutdown::Both).ok()
}

/// RFC 2435: size and quantisation tables in small headers, then the bare picture data.
fn jpeg_parts(file: &[u8]) -> Vec<Vec<u8>> {
    let (mut tables, mut size, mut at) = (Vec::new(), [0, 0], 2);
    loop {
        let (marker, length) = (file[at + 1], usize::from(file[at + 2]) << 8 | usize::from(file[at + 3]));
        let body = &file[at + 4..at + 2 + length];
        at += 2 + length;
        match marker {
            0xDB => body.chunks(65).for_each(|t| tables.extend(&t[1..])),
            0xC0 => size = [&body[3..5], &body[1..3]].map(|v| ((usize::from(v[0]) << 8 | usize::from(v[1])) / 8) as u8),
            0xDA => break,
            _ => {}
        }
    }
    if tables.len() == 64 {
        tables.extend_from_within(..);
    }
    file[at..file.len() - 2].chunks(1200).enumerate().map(|(i, data)| {
        let offset = (i as u32 * 1200).to_be_bytes();
        let mut part = vec![0, offset[1], offset[2], offset[3], 1, 255, size[0], size[1]];
        if i == 0 {
            part.extend([0, 0, 0, 128]);
            part.extend(&tables);
        }
        part.extend(data);
        part
    }).collect()
}

fn split(stream: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> = (0..stream.len() - 3).filter(|&i| stream[i..i + 3] == [0, 0, 1]).collect();
    starts.iter().enumerate().map(|(n, &i)| {
        let end = starts.get(n + 1).copied().unwrap_or(stream.len());
        let unit = &stream[i + 3..end];
        &unit[..unit.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1)]
    }).collect()
}

/// Reads until `count` pictures came or the camera fails.
fn read(camera: &mut Camera, count: usize, mut each: impl FnMut(&Texture)) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut got = 0;
    while got < count {
        if let Some(picture) = camera.next_frame()? {
            got += 1;
            each(&picture);
        }
        anyhow::ensure!(start.elapsed() < Duration::from_secs(15), "only {got} pictures");
    }
    Ok(())
}

fn colours(image: &image::RgbaImage) {
    for (x, y, wanted) in [(80, 45, [255, 0, 0]), (240, 45, [0, 255, 0]), (80, 130, [0, 0, 255])] {
        let pixel = image.get_pixel(x, y).0;
        assert!((0..3).all(|c| i32::from(pixel[c]).abs_diff(wanted[c]) < 16), "{pixel:?} instead of {wanted:?}");
    }
}

#[test]
fn pictures_arrive_in_the_right_colours() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let server = serve(usize::MAX, false);
    let link = network::address(&format!("admin:p@ss@127.0.0.1:{}/live", server.port)).expect("address");
    let mut camera = Camera::open(&gpu, &link, false).expect("open");
    let mut moving = std::collections::HashSet::new();
    read(&mut camera, 12, |picture| {
        assert_eq!((picture.width, picture.height), (320, 180));
        let image = to_image(&gpu, picture).expect("image");
        colours(&image);
        // The lowest line is still part of the picture, not of the padding below it.
        assert!(image.get_pixel(80, 179).0[2] > 200, "{:?}", image.get_pixel(80, 179));
        moving.insert(image.as_raw().clone());
    }).expect("pictures");
    assert!(moving.len() >= 10, "only {} different pictures", moving.len());
    drop(camera);
    let start = Instant::now();
    while !server.seen.teardown.load(Ordering::Relaxed) {
        assert!(start.elapsed() < Duration::from_secs(3), "never said goodbye");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn motion_jpeg_works_too() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let server = serve(usize::MAX, true);
    let mut camera = Camera::open(&gpu, &format!("rtsp://admin:p%40ss@127.0.0.1:{}/live", server.port), false).expect("open");
    read(&mut camera, 3, |picture| {
        assert_eq!((picture.width, picture.height), (320, 176));
        colours(&to_image(&gpu, picture).expect("image"));
    }).expect("pictures");
}

#[test]
fn a_wrong_password_is_tried_once() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let server = serve(usize::MAX, false);
    let mut camera = Camera::open(&gpu, &format!("rtsp://admin:wrong@127.0.0.1:{}/live", server.port), false).expect("open");
    let error = read(&mut camera, 1, |_| {}).expect_err("must be refused");
    assert!(network::refused(&error), "{error:#}");
    assert!(!format!("{error:#}").contains("wrong@"));
    assert_eq!(server.seen.logins.load(Ordering::Relaxed), 1);
}

#[test]
fn a_lost_camera_is_noticed() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let server = serve(8, false);
    let mut camera = Camera::open(&gpu, &format!("rtsp://admin:p%40ss@127.0.0.1:{}/live", server.port), false).expect("open");
    let error = read(&mut camera, 1000, |_| {}).expect_err("the server hung up");
    assert!(!network::refused(&error) && !format!("{error:#}").contains("only"), "{error:#}");
    // Nobody listens there.
    let mut camera = Camera::open(&gpu, "rtsp://127.0.0.1:1/live", false).expect("open");
    assert!(!network::refused(&read(&mut camera, 1, |_| {}).expect_err("nothing there")));
}

/// Tries a real camera for five seconds: set GOOFCAM_RTSP to its address.
/// cargo test --profile fast --test network_camera -- --ignored --nocapture
#[test]
#[ignore = "needs a camera"]
fn a_real_camera() {
    capture::init_thread().expect("media foundation");
    let gpu = Gpu::new().expect("gpu");
    let link = network::address(&std::env::var("GOOFCAM_RTSP").expect("GOOFCAM_RTSP")).expect("address");
    let start = Instant::now();
    let mut camera = Camera::open(&gpu, &link, false).expect("open");
    let (mut first, mut count, mut last, mut busy) = (None, 0, None, Duration::ZERO);
    while first.is_none_or(|f: Instant| f.elapsed() < Duration::from_secs(5)) {
        let begin = Instant::now();
        if let Some(picture) = camera.next_frame().expect("camera") {
            first.get_or_insert_with(Instant::now);
            (count, busy) = (count + 1, busy.max(begin.elapsed()));
            last = Some(picture);
        }
    }
    let last = last.expect("picture");
    println!("{}x{}, {:.1} fps, first picture after {:?}, longest wait {busy:?}", last.width, last.height, count as f32 / 5.0, first.expect("picture") - start);
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/network.png");
    to_image(&gpu, &last).expect("image").save(out).expect("save");
}
