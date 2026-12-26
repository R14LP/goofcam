//! The background thread: camera in, effects, virtual camera out.
//!
//! It does real work only while someone is looking: either the window is open
//! or another program uses the virtual camera. Otherwise the webcam is off.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::capture::{self, Camera};
use crate::effect::Effect;
use crate::gpu::{BGRA, Gpu, Texture};
use crate::network;
use crate::output::{self, Output};
use crate::render::{BACKDROP, HEIGHT, Renderer, WIDTH};

pub enum Command {
    Camera(Option<String>),
    Effect(Option<Box<Effect>>),
    Mosh(Option<[bool; 3]>),
    /// Whether the preview is on screen.
    Visible(bool),
    /// The virtual camera was just installed.
    RetryOutput,
    Quit,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum CameraState {
    #[default]
    Off,
    Starting,
    On,
    /// The effect editor has it.
    Lent,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum OutputState {
    #[default]
    NotInstalled,
    Ready,
    InUse,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub camera: CameraState,
    pub output: OutputState,
    pub effect_error: Option<String>,
    /// How many people the effect needs.
    pub people: usize,
    pub faces: usize,
    /// Average time our own work takes per frame.
    pub frame_ms: f32,
    pub fps: f32,
}

pub struct Engine {
    commands: Sender<Command>,
    status: Arc<Mutex<Status>>,
    pub preview: Texture,
    /// The preview again, tiny and soft, for the window background.
    pub backdrop: Texture,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `on_frame` runs on the engine thread after every new preview picture or status change.
    pub fn start(gpu: &Arc<Gpu>, on_frame: impl Fn() + Send + 'static) -> Result<Self> {
        let preview = gpu.target(WIDTH, HEIGHT, BGRA)?;
        let backdrop = gpu.target(BACKDROP.0, BACKDROP.1, BGRA)?;
        let (commands, inbox) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let (renderer, gpu, picture, soft, shared) = (Renderer::new(gpu)?, gpu.clone(), preview.clone(), backdrop.clone(), status.clone());
        let thread = std::thread::Builder::new().name("engine".into()).spawn(move || {
            // Built here because camera objects must stay on one thread.
            let worker = Worker {
                renderer,
                gpu,
                preview: picture,
                backdrop: soft,
                status: shared,
                on_frame: Box::new(on_frame),
                inbox,
                link: None,
                camera: None,
                camera_retry: Instant::now(),
                share: false,
                visible: false,
                output: None,
                output_retry: Instant::now(),
                in_use: false,
                last_needed: Instant::now(),
                started: Instant::now(),
                nv12: Vec::new(),
                window: (Instant::now(), 0, 0.0),
            };
            worker.run();
        })?;
        Ok(Self { commands, status, preview, backdrop, thread: Some(thread) })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long the webcam stays on after the last viewer left.
const LINGER: Duration = Duration::from_secs(2);
const IDLE_POLL: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(2);
/// After a wrong password, so the camera does not lock the account. Choosing the camera again tries at once.
const REFUSED_RETRY: Duration = Duration::from_secs(600);

struct Worker {
    gpu: Arc<Gpu>,
    renderer: Renderer,
    preview: Texture,
    backdrop: Texture,
    status: Arc<Mutex<Status>>,
    on_frame: Box<dyn Fn() + Send>,
    inbox: Receiver<Command>,
    link: Option<String>,
    camera: Option<Camera>,
    camera_retry: Instant,
    /// Join the camera instead of controlling it; tried when somebody else has it.
    share: bool,
    visible: bool,
    output: Option<Output>,
    output_retry: Instant,
    in_use: bool,
    last_needed: Instant,
    started: Instant,
    nv12: Vec<u8>,
    /// Start, frames and busy milliseconds of the current measuring window.
    window: (Instant, u32, f32),
}

impl Worker {
    fn set(&self, change: impl FnOnce(&mut Status)) {
        let changed = {
            let mut status = self.status.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = status.clone();
            change(&mut status);
            *status != before
        };
        if changed {
            (self.on_frame)();
        }
    }

    fn run(mut self) {
        if let Err(e) = capture::init_thread() {
            self.set(|s| s.camera = CameraState::Failed(format!("{e:#}")));
        }
        loop {
            // While the camera runs, its frames set the pace; otherwise wait here.
            let wait = if self.camera.is_some() { Duration::ZERO } else { IDLE_POLL };
            match self.inbox.recv_timeout(wait) {
                Ok(command) => {
                    if !self.handle(command) {
                        return;
                    }
                    // Take everything that is queued before doing slow work.
                    while let Ok(command) = self.inbox.try_recv() {
                        if !self.handle(command) {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.check_output();
            self.check_camera();
            self.frame();
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Mosh(Some([stretch, glide, freeze])) => self.renderer.set_mosh(stretch, glide, freeze),
            Command::Mosh(None) => self.renderer.clean_mosh(),
            Command::Quit => return false,
            Command::Visible(visible) => self.visible = visible,
            Command::RetryOutput => {
                self.output = None;
                self.output_retry = Instant::now();
            }
            Command::Camera(link) => {
                // Also when somebody chooses a failed camera once more.
                if link != self.link || self.camera.is_none() {
                    self.camera = None;
                    self.link = link;
                    self.share = false;
                    self.camera_retry = Instant::now();
                    self.renderer.reset();
                    self.set(|s| s.camera = CameraState::Off);
                }
            }
            Command::Effect(effect) => {
                let people = effect.as_ref().map_or(0, |e| e.people());
                let error = self.renderer.set_effect(effect.map(|e| *e)).err().map(|e| format!("{e:#}"));
                self.set(|s| (s.effect_error, s.people) = (error, people));
            }
        }
        true
    }

    fn check_output(&mut self) {
        if self.output.is_none() && Instant::now() >= self.output_retry {
            self.output_retry = Instant::now() + RETRY;
            if !output::installed() {
                self.set(|s| s.output = OutputState::NotInstalled);
                return;
            }
            match Output::open() {
                Ok(output) => self.output = Some(output),
                Err(e) => self.set(|s| s.output = OutputState::Failed(format!("{e:#}"))),
            }
        }
        let Some(output) = &mut self.output else { return };
        match output.in_use() {
            Ok(in_use) => {
                self.in_use = in_use;
                self.set(|s| s.output = if in_use { OutputState::InUse } else { OutputState::Ready });
            }
            Err(e) => self.output_failed(&e),
        }
    }

    fn output_failed(&mut self, e: &anyhow::Error) {
        self.output = None;
        self.in_use = false;
        self.output_retry = Instant::now() + RETRY;
        self.set(|s| s.output = OutputState::Failed(format!("{e:#}")));
    }

    fn check_camera(&mut self) {
        let now = Instant::now();
        let lent = !self.in_use && capture::lent();
        if self.in_use || (self.visible && !lent) {
            self.last_needed = now;
        }
        let needed = !lent && now - self.last_needed < LINGER;
        if !needed && self.camera.take().is_some() {
            self.renderer.reset();
            self.set(|s| s.camera = CameraState::Off);
        }
        if lent {
            // Back at once, and in our own format, when the editor is done.
            (self.camera_retry, self.share) = (now, false);
            self.set(|s| s.camera = CameraState::Lent);
        } else {
            self.set(|s| if s.camera == CameraState::Lent { s.camera = CameraState::Off });
        }
        if needed && self.camera.is_none() && now >= self.camera_retry
            && let Some(link) = self.link.clone()
        {
            // While trying again the reason stays readable; a network camera takes seconds to fail.
            self.set(|s| if !matches!(s.camera, CameraState::Failed(_)) { s.camera = CameraState::Starting });
            match Camera::open(&self.gpu, &link, self.share) {
                Ok(camera) => {
                    self.camera = Some(camera);
                    self.window = (Instant::now(), 0, 0.0);
                }
                Err(e) => self.camera_failed(&e),
            }
        }
    }

    fn camera_failed(&mut self, e: &anyhow::Error) {
        self.camera = None;
        self.share = !self.share;
        self.camera_retry = Instant::now() + if network::refused(e) { REFUSED_RETRY } else { RETRY };
        self.renderer.reset();
        self.set(|s| s.camera = CameraState::Failed(format!("{e:#}")));
    }

    fn frame(&mut self) {
        let Some(camera) = &mut self.camera else { return };
        let picture = match camera.next_frame() {
            Ok(Some(picture)) => picture,
            Ok(None) => return,
            Err(e) => return self.camera_failed(&e),
        };
        let busy = Instant::now();
        let time = self.started.elapsed().as_secs_f64();
        let done = match self.renderer.process(&picture, time) {
            Ok(done) => done,
            Err(e) => return self.camera_failed(&e),
        };
        if self.visible {
            self.gpu.lock().copy(&self.preview, &done);
            if let Err(e) = self.renderer.backdrop(&done, &self.backdrop) {
                return self.camera_failed(&e);
            }
        }
        if self.in_use
            && let Err(e) = self.publish(&done)
        {
            self.output_failed(&e);
        }
        self.window.1 += 1;
        self.window.2 += busy.elapsed().as_secs_f32() * 1e3;
        let faces = self.renderer.faces;
        let (start, frames, ms) = self.window;
        self.set(|s| {
            s.camera = CameraState::On;
            s.faces = faces;
            if start.elapsed() > Duration::from_secs(1) {
                s.fps = frames as f32 / start.elapsed().as_secs_f32();
                s.frame_ms = ms / frames as f32;
            }
        });
        if start.elapsed() > Duration::from_secs(1) {
            self.window = (Instant::now(), 0, 0.0);
        }
        if self.visible {
            (self.on_frame)();
        }
    }

    fn publish(&mut self, picture: &Texture) -> Result<()> {
        self.renderer.nv12(picture, &mut self.nv12)?;
        if let Some(output) = &mut self.output {
            output.write(&self.nv12)?;
        }
        Ok(())
    }
}
