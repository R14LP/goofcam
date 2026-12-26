//! Goofcam: face effects for any program that uses a webcam.
#![windows_subsystem = "windows"]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context as _, Result};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::{Code, HotKey, Modifiers}};
use goofcam::capture::{self, CameraInfo};
use goofcam::effect::{self, Effect};
use goofcam::engine::{Command, Engine};
use goofcam::gpu::Gpu;
use goofcam::painter::Painter;
use goofcam::settings::{self, Settings};
use goofcam::ui::{Action, Ui, View};
use goofcam::{APP_NAME, output, ui};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, w};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Icon, Window, WindowId};

const KEYS: [Code; 10] = [Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4, Code::Digit5, Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9];

enum Event {
    /// New preview picture or status.
    Frame,
    Show,
    Quit,
    HotKey(u32),
    /// The elevated installer finished.
    Installed,
}

fn main() {
    std::panic::set_hook(Box::new(|info| settings::log(&format!("panic: {info}"))));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("--install-camera") => output::install(),
        Some("--uninstall-camera") => capture::init_thread().and_then(|()| output::uninstall()),
        _ => run(args.iter().any(|a| a == "--hidden"), args.iter().any(|a| a == "--restarted")),
    };
    if let Err(e) = result {
        settings::log(&format!("error: {e:?}"));
        if !args.iter().any(|a| a == "--quiet") {
            // SAFETY: Valid strings, no owner window.
            unsafe { MessageBoxW(None, &HSTRING::from(format!("{e:#}")), &HSTRING::from(APP_NAME), MB_ICONERROR) };
        }
        std::process::exit(1);
    }
}

fn run(hidden: bool, restarted: bool) -> Result<()> {
    if restarted {
        // Give the previous copy time to leave, or we would only wake it up.
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    // The installer looks for this name to know whether the program is running.
    // SAFETY: Named mutex, kept open for the process lifetime.
    let _running = unsafe { CreateMutexW(None, false, w!("GoofcamRunning")) };
    // SAFETY: Named auto-reset event, kept open for the process lifetime.
    let (wake, second) = unsafe {
        let wake = CreateEventW(None, false, false, w!("Local\\GoofcamShowWindow"))?;
        (wake, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if second {
        // Already running: bring that window up instead.
        // SAFETY: Live event handle.
        return unsafe { SetEvent(wake).context("cannot reach the running copy") };
    }
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let (wake, sender) = (wake.0 as usize, proxy.clone());
    std::thread::spawn(move || {
        // SAFETY: The event handle is never closed.
        while unsafe { WaitForSingleObject(HANDLE(wake as *mut _), INFINITE) }.0 == 0 {
            if sender.send_event(Event::Show).is_err() {
                return;
            }
        }
    });
    let mut app = App::new(proxy, hidden)?;
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

// Effect files and images are direct children of each effect folder. On Windows
// directory enumeration already gives us sizes and write times. No image reads,
// background watchers, or work on frame events.
type Files = BTreeMap<std::ffi::OsString, (u64, Option<std::time::SystemTime>)>;
type Snapshot = BTreeMap<PathBuf, Files>;

fn snapshot(root: &Path) -> Snapshot {
    let mut dirs = Snapshot::new();
    for dir in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = dir.path();
        let Ok(entries) = std::fs::read_dir(&path) else { continue };
        let mut files = Files::new();
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                files.insert(entry.file_name(), (meta.len(), meta.modified().ok()));
            }
        }
        dirs.insert(path, files);
    }
    dirs
}

#[derive(Default)]
struct Gallery {
    effects: Vec<Effect>,
    problems: Vec<String>,
    builtins: usize,
    builtin_problems: usize,
    files: Snapshot,
}

impl Gallery {
    /// Manual reload also picks up new built-ins and edits with preserved timestamps.
    fn reload(&mut self, root: &Path, own: &Path, force: bool, ui: &mut Ui, selected: Option<&str>) -> bool {
        let next = snapshot(own);
        if !force && next == self.files {
            return false;
        }
        let mut reapply = force && selected.is_some();
        if force {
            (self.effects, self.problems) = effect::load_all(root);
            self.builtins = self.effects.len();
            self.builtin_problems = self.problems.len();
            ui.pictures.clear();
        } else {
            for e in &self.effects[self.builtins..] {
                if next.get(&e.dir) != self.files.get(&e.dir) {
                    reapply |= selected == Some(&e.id);
                    for file in ["card.jpg", "icon.png"] {
                        ui.pictures.remove(&(e.id.clone(), file));
                    }
                }
            }
            self.effects.truncate(self.builtins);
            self.problems.truncate(self.builtin_problems);
        }
        self.files = next;
        let (mut added, problems) = effect::load_all(own);
        for e in &mut added {
            // Preserve existing ids unless the folder would shadow a built-in.
            if self.effects.iter().any(|b| b.id == e.id) {
                e.id.insert_str(0, "own:");
            }
        }
        self.effects.extend(added);
        self.problems.extend(problems);
        reapply
    }
}

fn editor_command(exe: &Path, dir: Option<&Path>) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe.with_file_name("goofcam-editor.exe"));
    cmd.args(dir);
    cmd
}

struct Shown {
    egui: egui::Context,
    painter: Painter,
    input: egui_winit::State,
    window: Arc<Window>,
}

struct App {
    proxy: EventLoopProxy<Event>,
    gpu: Arc<Gpu>,
    engine: Engine,
    settings: Settings,
    cameras: Vec<CameraInfo>,
    gallery: Gallery,
    ui: Ui,
    shown: Option<Shown>,
    start_hidden: bool,
    tray: Option<TrayIcon>,
    quit_id: Option<tray_icon::menu::MenuId>,
    hotkeys: Option<GlobalHotKeyManager>,
    repaint_at: Option<Instant>,
    error: Option<anyhow::Error>,
    started: Instant,
}

impl App {
    fn new(proxy: EventLoopProxy<Event>, start_hidden: bool) -> Result<Self> {
        capture::init_window_thread()?;
        let gpu = Gpu::new()?;
        let sender = proxy.clone();
        let engine = Engine::start(&gpu, move || {
            let _ = sender.send_event(Event::Frame);
        })?;
        // SAFETY: Plain query.
        let turkish = unsafe { GetUserDefaultUILanguage() } & 0x3FF == 0x1F;
        let mut app = Self {
            proxy,
            gpu,
            engine,
            settings: Settings::load(),
            cameras: Vec::new(),
            gallery: Gallery::default(),
            ui: Ui { turkish, ..Ui::default() },
            shown: None,
            start_hidden,
            tray: None,
            quit_id: None,
            hotkeys: None,
            repaint_at: None,
            error: None,
            started: Instant::now(),
        };
        app.cameras = capture::all_cameras(&app.settings.network);
        app.find_camera();
        app.gallery.reload(&effect::built_in(), settings::effects_folder(), true, &mut app.ui, None);
        app.choose(app.settings.effect.clone());
        Ok(app)
    }

    /// With no choice yet, or an unplugged camera, takes the first one that is not itself virtual.
    fn find_camera(&mut self) {
        if !self.cameras.iter().any(|c| Some(&c.link) == self.settings.camera.as_ref())
            && let Some(first) = self.cameras.iter().find(|c| c.link.contains("usb#")).or(self.cameras.first())
        {
            self.settings.camera = Some(first.link.clone());
        }
        self.engine.send(Command::Camera(self.settings.camera.clone()));
    }

    /// Gives an effect its own key combination, or takes it away.
    fn set_hotkey(&mut self, id: String, keys: Option<String>) {
        let Some(manager) = &self.hotkeys else { return };
        let tr = self.ui.turkish;
        self.ui.notice = None;
        if let Some(keys) = &keys {
            let taken = self.settings.hotkeys.iter().any(|(other, k)| *other != id && k == keys);
            let Ok(key) = keys.parse::<HotKey>() else {
                return self.ui.notice = Some(if tr { "Bu tuşlar kullanılamıyor" } else { "These keys cannot be used" }.into());
            };
            if self.settings.hotkeys.get(&id) == Some(keys) {
                return;
            }
            if taken || manager.register(key).is_err() {
                return self.ui.notice = Some(if tr { "Bu tuşlar zaten kullanılıyor" } else { "These keys are already taken" }.into());
            }
        }
        let old = match keys {
            Some(keys) => self.settings.hotkeys.insert(id, keys),
            None => self.settings.hotkeys.remove(&id),
        };
        if let Some(old) = old.and_then(|k| k.parse().ok()) {
            let _ = manager.unregister(old);
        }
    }

    fn choose(&mut self, id: Option<String>) {
        (self.ui.recording, self.ui.notice) = (false, None);
        let effect = id.as_ref().and_then(|id| self.gallery.effects.iter().find(|e| e.id == *id));
        self.ui.mosh = effect.and_then(Effect::mosh_mode).map_or([false; 3], |mode| mode.switches());
        self.settings.effect = effect.map(|e| e.id.clone());
        self.engine.send(Command::Effect(effect.cloned().map(Box::new)));
    }

    fn reload(&mut self, force: bool) {
        let selected = self.settings.effect.clone();
        if self.gallery.reload(&effect::built_in(), settings::effects_folder(), force, &mut self.ui, selected.as_deref()) {
            self.choose(selected);
            if self.settings.effect.is_none() {
                self.settings.save();
                return self.ui.notify("Selected effect is no longer available", "Seçili efekt artık kullanılamıyor");
            }
        }
        if force {
            if self.gallery.problems.is_empty() {
                self.ui.notify("Effects reloaded", "Efektler yenilendi");
            } else {
                self.ui.notify("Some effects could not be loaded", "Bazı efektler yüklenemedi");
            }
        }
    }

    fn open_editor(&mut self, dir: Option<PathBuf>) {
        let result = std::env::current_exe().and_then(|exe| editor_command(&exe, dir.as_deref()).spawn());
        if let Err(e) = result {
            if e.kind() == std::io::ErrorKind::NotFound {
                self.ui.notify("Effect editor is not installed", "Efekt editörü yüklü değil");
            } else {
                settings::log(&format!("editor: {e}"));
                self.ui.notify("Could not start the effect editor", "Efekt editörü açılamadı");
            }
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Camera(link) => {
                self.settings.camera = Some(link);
                // It may be a network camera that was just added.
                self.cameras = capture::all_cameras(&self.settings.network);
                self.engine.send(Command::Camera(self.settings.camera.clone()));
            }
            Action::Mosh(state) => self.engine.send(Command::Mosh(state)),
            Action::Effect(id) => self.choose(id),
            Action::RefreshCameras => return self.cameras = capture::all_cameras(&self.settings.network),
            Action::ForgetCamera => {
                let gone = self.settings.camera.take();
                self.settings.network.retain(|link| Some(link) != gone.as_ref());
                self.cameras = capture::all_cameras(&self.settings.network);
                self.find_camera();
            }
            Action::SettingsChanged => {}
            Action::Hotkey(id, keys) => self.set_hotkey(id, keys),
            Action::InstallOutput => return self.install_output(),
            Action::Editor(dir) => return self.open_editor(dir),
            Action::Reload => return self.reload(true),
            Action::OpenEffectFolder => {
                let dir = settings::effects_folder();
                let _ = std::fs::create_dir_all(dir);
                // SAFETY: Opens a folder in Explorer.
                unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir), None, None, SW_SHOWNORMAL) };
                return;
            }
        }
        self.settings.save();
    }

    /// Runs ourselves elevated for the one step that needs it.
    fn install_output(&self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let file = HSTRING::from(exe.as_path());
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS,
                lpVerb: w!("runas"),
                lpFile: windows::core::PCWSTR(file.as_ptr()),
                lpParameters: w!("--install-camera"),
                nShow: SW_HIDE.0,
                ..Default::default()
            };
            // SAFETY: Strings outlive the call; the process handle is only waited on.
            unsafe {
                if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
                    WaitForSingleObject(info.hProcess, INFINITE);
                    let _ = proxy.send_event(Event::Installed);
                }
            }
        });
    }

    fn setup(&mut self) -> Result<()> {
        let proxy = self.proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = proxy.send_event(Event::Show);
            }
        }));
        let show = MenuItem::new(if self.ui.turkish { "Göster" } else { "Show" }, true, None);
        let quit = MenuItem::new(if self.ui.turkish { "Çık" } else { "Quit" }, true, None);
        let (proxy, quit_id) = (self.proxy.clone(), quit.id().clone());
        self.quit_id = Some(quit_id.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let _ = proxy.send_event(if event.id == quit_id { Event::Quit } else { Event::Show });
        })));
        let menu = Menu::new();
        menu.append_items(&[&show, &quit])?;
        let (rgba, w, h) = icon();
        self.tray = TrayIconBuilder::new().with_tooltip(APP_NAME).with_icon(tray_icon::Icon::from_rgba(rgba, w, h)?).with_menu(Box::new(menu)).with_menu_on_left_click(false).build().ok();

        let proxy = self.proxy.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                let _ = proxy.send_event(Event::HotKey(event.id()));
            }
        }));
        if let Ok(manager) = GlobalHotKeyManager::new() {
            for key in KEYS {
                // Another program may own a combination; the others still work.
                let _ = manager.register(hotkey(key));
            }
            for keys in self.settings.hotkeys.values() {
                let _ = keys.parse().map(|k: HotKey| manager.register(k));
            }
            self.hotkeys = Some(manager);
        }
        Ok(())
    }

    fn show(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        if let Some(shown) = &self.shown {
            shown.window.set_minimized(false);
            shown.window.focus_window();
            return Ok(());
        }
        let (rgba, w, h) = icon();
        let attributes = Window::default_attributes()
            .with_title(APP_NAME)
            .with_inner_size(winit::dpi::LogicalSize::new(1240.0, 820.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(820.0, 620.0))
            .with_window_icon(Icon::from_rgba(rgba, w, h).ok());
        let window = Arc::new(event_loop.create_window(attributes)?);
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else { anyhow::bail!("unexpected window type") };
        let size = window.inner_size();
        let painter = Painter::new(&self.gpu, HWND(handle.hwnd.get() as *mut _), (size.width.max(1), size.height.max(1)), &self.engine.preview, &self.engine.backdrop)?;
        // The font atlas and texture handles belong to this painter's lifetime.
        let egui = egui::Context::default();
        ui::style(&egui);
        let input = egui_winit::State::new(egui.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(8192));
        self.engine.send(Command::Visible(true));
        window.request_redraw();
        self.repaint_at = Some(Instant::now());
        self.shown = Some(Shown { egui, painter, input, window });
        Ok(())
    }

    fn hide(&mut self) {
        // Dropping the window frees its buffers; the engine keeps serving other programs.
        self.engine.send(Command::Visible(false));
        self.shown = None;
        self.repaint_at = None;
        self.ui.recording = false;
        self.ui.pictures.clear();
    }

    fn redraw(&mut self) -> Result<()> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        let size = shown.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        shown.painter.resize((size.width, size.height))?;
        let raw = shown.input.take_egui_input(&shown.window);
        let status = self.engine.status();
        let view = View { status: &status, cameras: &self.cameras, effects: &self.gallery.effects, problems: &self.gallery.problems };
        let mut actions = Vec::new();
        let output = shown.egui.run_ui(raw, |root| actions.extend(self.ui.show(root, &view, &mut self.settings)));
        shown.input.handle_platform_output(&shown.window, output.platform_output);
        let primitives = shown.egui.tessellate(output.shapes, output.pixels_per_point);
        shown.painter.paint(output.pixels_per_point, &primitives, &output.textures_delta)?;
        let delay = output.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(std::time::Duration::MAX);
        self.repaint_at = Instant::now().checked_add(delay);
        if !actions.is_empty() {
            shown.window.request_redraw();
        }
        for action in actions {
            self.act(action);
        }
        Ok(())
    }

    /// Starts over after the graphics driver was reset or updated.
    fn check_gpu(&mut self, event_loop: &ActiveEventLoop) {
        // Shortly after starting it is a real fault, and restarting would loop.
        if self.error.is_none() && self.gpu.lost() && self.started.elapsed().as_secs() > 15 {
            settings::log("graphics device lost, restarting");
            if let Ok(exe) = std::env::current_exe() {
                let mut next = std::process::Command::new(exe);
                next.arg("--restarted").args(self.shown.is_none().then_some("--hidden"));
                let _ = next.spawn();
            }
            event_loop.exit();
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, result: Result<()>) {
        if result.is_err() {
            self.check_gpu(event_loop);
            if event_loop.exiting() {
                return;
            }
        }
        if let Err(e) = result {
            self.error = Some(e);
            event_loop.exit();
        }
    }
}

fn hotkey(key: Code) -> HotKey {
    HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), key)
}

/// A small mask, drawn in code: rounded face, two eye holes.
fn icon() -> (Vec<u8>, u32, u32) {
    let n = 64_u32;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let mut hits = [0.0_f32; 2];
            for s in 0..16 {
                let (u, v) = ((x as f32 + (s % 4) as f32 / 4.0 + 0.125) / n as f32 * 2.0 - 1.0, (y as f32 + (s / 4) as f32 / 4.0 + 0.125) / n as f32 * 2.0 - 1.0);
                let mask = (u / 0.96).powi(2) + ((v - 0.05 * (1.0 - u * u)) / (0.62 - 0.18 * (1.0 - u.abs()).powi(3))).powi(2) < 1.0;
                let eye = ((u.abs() - 0.42) / 0.27).powi(2) + ((v + 0.02) / 0.19).powi(2) < 1.0;
                hits[0] += f32::from(u8::from(mask && !eye)) / 16.0;
                hits[1] += v / 16.0;
            }
            let shade = 1.0 - (hits[1] + 0.6) * 0.18;
            out.extend([(255.0 * shade) as u8, (107.0 * shade) as u8, (107.0 * shade) as u8, (hits[0] * 255.0) as u8]);
        }
    }
    (out, n, n)
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            let result = self.setup();
            self.fail(event_loop, result);
            // Without a tray icon a hidden start would be unreachable.
            if !self.start_hidden || self.tray.is_none() {
                let result = self.show(event_loop);
                self.fail(event_loop, result);
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Frame => {
                self.check_gpu(event_loop);
                if let Some(shown) = &self.shown {
                    shown.window.request_redraw();
                }
            }
            Event::Show => {
                let result = self.show(event_loop);
                self.fail(event_loop, result);
            }
            Event::Quit => event_loop.exit(),
            Event::Installed => self.engine.send(Command::RetryOutput),
            Event::HotKey(id) => {
                let own = self.settings.hotkeys.iter().find(|(_, k)| k.parse().is_ok_and(|k: HotKey| k.id() == id)).map(|(e, _)| e.clone());
                if own.is_some() {
                    self.act(Action::Effect(own));
                } else if let Some(n) = KEYS.iter().position(|k| hotkey(*k).id() == id) {
                    let choice = n.checked_sub(1).map(|i| self.settings.favorites.get(i).cloned());
                    match choice {
                        None => self.act(Action::Effect(None)),
                        Some(Some(id)) => self.act(Action::Effect(Some(id))),
                        Some(None) => {}
                    }
                }
                if let Some(shown) = &self.shown {
                    shown.window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(shown) = &mut self.shown else { return };
        let repaint = shown.input.on_window_event(&shown.window, &event).repaint;
        match event {
            WindowEvent::Focused(true) => {
                shown.window.request_redraw();
                self.reload(false);
                return;
            }
            WindowEvent::Focused(false) => self.ui.recording = false,
            WindowEvent::CloseRequested => {
                if self.tray.is_some() { self.hide() } else { event_loop.exit() }
                return;
            }
            WindowEvent::Occluded(hidden) => self.engine.send(Command::Visible(!hidden)),
            WindowEvent::Resized(size) => self.engine.send(Command::Visible(size.width > 0)),
            WindowEvent::RedrawRequested => {
                let result = self.redraw();
                self.fail(event_loop, result);
                return;
            }
            _ => {}
        }
        if repaint {
            shown.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let flow = match (&self.shown, self.repaint_at) {
            (Some(shown), Some(at)) if at <= Instant::now() => {
                shown.window.request_redraw();
                self.repaint_at = None;
                ControlFlow::Wait
            }
            (Some(_), Some(at)) => ControlFlow::WaitUntil(at),
            _ => ControlFlow::Wait,
        };
        event_loop.set_control_flow(flow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_gets_only_the_optional_folder() {
        let exe = Path::new(r"C:\Program Files\Goofcam\goofcam.exe");
        let new = editor_command(exe, None);
        assert_eq!(new.get_program(), Path::new(r"C:\Program Files\Goofcam\goofcam-editor.exe"));
        assert_eq!(new.get_args().count(), 0);
        let dir = Path::new(r"C:\Effects\Yeşil gözler");
        let edit = editor_command(exe, Some(dir));
        assert_eq!(edit.get_args().collect::<Vec<_>>(), [dir.as_os_str()]);
    }

    #[test]
    fn reload_detects_edits_without_touching_unrelated_thumbnails() -> Result<()> {
        let root = std::env::temp_dir().join(format!("goofcam-gallery-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let builtin = root.join("builtin");
        let own = root.join("own");
        let dir = own.join("one");
        let mut gallery = Gallery::default();
        let mut ui = Ui::default();
        let selected = Some("one");
        let json = r#"{"name":{"en":"Test","tr":"Deneme"},"layers":[]}"#;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("effect.json"), json)?;
        assert!(!gallery.reload(&builtin, &own, true, &mut ui, None));
        assert_eq!(gallery.effects.len(), 1);
        ui.pictures.insert(("one".into(), "card.jpg"), None);
        assert!(!gallery.reload(&builtin, &own, false, &mut ui, selected));
        std::fs::create_dir(own.join("two"))?;
        std::fs::write(own.join("two/effect.json"), json)?;
        assert!(!gallery.reload(&builtin, &own, false, &mut ui, selected));
        assert_eq!(gallery.effects.len(), 2);
        assert_eq!(ui.pictures.len(), 1);
        std::fs::write(dir.join("sprite.png"), b"image")?;
        assert!(gallery.reload(&builtin, &own, false, &mut ui, selected));
        assert!(ui.pictures.is_empty());
        std::fs::write(dir.join("sprite.png"), b"changed image")?;
        assert!(gallery.reload(&builtin, &own, false, &mut ui, selected));
        std::fs::write(dir.join("effect.json"), json.replace("Test", "Edited"))?;
        assert!(gallery.reload(&builtin, &own, false, &mut ui, selected));
        assert_eq!(gallery.effects[0].file.name.en, "Edited");
        std::fs::write(dir.join("effect.json"), "{")?;
        assert!(gallery.reload(&builtin, &own, false, &mut ui, selected));
        assert_eq!(gallery.problems.len(), 1);
        assert_eq!(gallery.effects.len(), 1);
        std::fs::remove_file(dir.join("effect.json"))?;
        assert!(gallery.reload(&builtin, &own, true, &mut ui, Some("two")));
        assert!(gallery.problems.is_empty());
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    /// The window writes key names, the system hook reads them.
    #[test]
    fn recorded_keys_are_understood() {
        let single = egui::Key::ALL.iter().map(|k| k.name()).filter(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_alphanumeric()));
        for name in single.chain(["F1", "F7", "F12"]) {
            for held in ["", "Ctrl+", "Ctrl+Alt+Shift+"] {
                assert!(format!("{held}{name}").parse::<HotKey>().is_ok(), "{held}{name}");
            }
        }
        assert_ne!("Ctrl+K".parse::<HotKey>().expect("key").id(), "Ctrl+Shift+K".parse::<HotKey>().expect("key").id());
    }
}
