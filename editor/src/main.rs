//! The editor's window. Usage: `goofcam-editor [effect folder or package]`.
//! `--self-test` draws a few pictures in a window nobody sees, then quits; the exit code tells whether it worked.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use egui_winit::State;
use goofcam::gpu::Gpu;
use goofcam::painter::Painter;
use goofcam::{capture, settings, ui};
use goofcam_editor::{Editor, Next, Purpose, Request, Source, files, schema};
use windows::Win32::Foundation::HWND;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SIGDN_FILESYSPATH, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface as _, w};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

enum Event {
    /// A new camera picture.
    Frame,
    Chosen(Purpose, Vec<PathBuf>),
}

fn main() {
    std::panic::set_hook(Box::new(|info| settings::log(&format!("editor panic: {info}"))));
    let argument = std::env::args_os().nth(1);
    let test = argument.as_ref().is_some_and(|a| a == "--self-test");
    let result = run(argument.filter(|_| !test).map(PathBuf::from), test);
    files::clean_up();
    if let Err(e) = result {
        settings::log(&format!("editor error: {e:?}"));
        if !test {
            // SAFETY: Valid strings, no owner window.
            unsafe { MessageBoxW(None, &HSTRING::from(format!("{e:#}")), w!("Goofcam"), MB_ICONERROR) };
        }
        std::process::exit(1);
    }
}

fn run(open: Option<PathBuf>, test: bool) -> Result<()> {
    capture::init_window_thread()?;
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    // SAFETY: Plain query.
    let turkish = unsafe { GetUserDefaultUILanguage() } & 0x3FF == 0x1F;
    let gpu = Gpu::new()?;
    let wake = proxy.clone();
    let mut editor = Editor::new(&gpu, turkish, files::own_effects(), move || {
        let _ = wake.send_event(Event::Frame);
    })?;
    let chosen = settings::Settings::load();
    editor.mirror = chosen.mirror;
    if test {
        editor.set_source(Source::Person(0, 0))?;
    } else {
        editor.use_camera(chosen.camera);
    }
    if let Some(path) = open {
        editor.open(&path, false);
    } else if test {
        editor.start_from(&schema::TEMPLATES[5]);
    }
    let egui = egui::Context::default();
    ui::style(&egui);
    let mut app = App { gpu, editor, egui, proxy, shown: None, repaint_at: None, waiting: false, error: None, test: test.then_some(10) };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

struct Shown {
    painter: Painter,
    input: State,
    window: Arc<Window>,
    handle: isize,
    title: String,
}

struct App {
    gpu: Arc<Gpu>,
    editor: Editor,
    egui: egui::Context,
    proxy: EventLoopProxy<Event>,
    shown: Option<Shown>,
    repaint_at: Option<Instant>,
    /// A file window is open.
    waiting: bool,
    error: Option<anyhow::Error>,
    /// Pictures left to draw in a self-test.
    test: Option<u32>,
}

impl App {
    fn show(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attributes = Window::default_attributes().with_title("Goofcam").with_visible(self.test.is_none()).with_inner_size(winit::dpi::LogicalSize::new(1360.0, 860.0)).with_min_inner_size(winit::dpi::LogicalSize::new(1000.0, 640.0));
        let window = Arc::new(event_loop.create_window(attributes)?);
        let RawWindowHandle::Win32(raw) = window.window_handle()?.as_raw() else { anyhow::bail!("unexpected window type") };
        let handle = raw.hwnd.get();
        let size = window.inner_size();
        let painter = Painter::new(&self.gpu, HWND(handle as *mut _), (size.width.max(1), size.height.max(1)), &self.editor.preview, &self.editor.soft)?;
        let input = State::new(self.egui.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(8192));
        window.request_redraw();
        self.shown = Some(Shown { painter, input, window, handle, title: String::new() });
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let Some(shown) = &mut self.shown else { return Ok(()) };
        let size = shown.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        shown.painter.resize((size.width, size.height))?;
        self.editor.tick()?;
        let raw = shown.input.take_egui_input(&shown.window);
        let mut requests = Vec::new();
        let output = self.egui.run_ui(raw, |root| requests.extend(self.editor.ui(root)));
        shown.input.handle_platform_output(&shown.window, output.platform_output);
        let primitives = self.egui.tessellate(output.shapes, output.pixels_per_point);
        shown.painter.paint(output.pixels_per_point, &primitives, &output.textures_delta)?;
        let title = self.editor.title();
        if title != shown.title {
            shown.window.set_title(&title);
            shown.title = title;
        }
        let mut delay = output.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(std::time::Duration::MAX);
        if self.editor.moving() {
            delay = delay.min(std::time::Duration::from_millis(33));
        }
        self.repaint_at = Instant::now().checked_add(delay);
        for request in requests {
            match request {
                Request::Close => event_loop.exit(),
                Request::ShowFolder(dir) => {
                    // SAFETY: Opens a folder in Explorer.
                    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_path()), None, None, SW_SHOWNORMAL) };
                }
                Request::Files(purpose) => self.ask(purpose),
            }
        }
        Ok(())
    }

    /// File windows run on their own thread, so the preview keeps moving.
    fn ask(&mut self, purpose: Purpose) {
        let Some(shown) = self.shown.as_ref().filter(|_| !self.waiting) else { return };
        self.waiting = true;
        let (proxy, handle) = (self.proxy.clone(), shown.handle);
        std::thread::spawn(move || {
            let paths = choose(&purpose, handle).unwrap_or_default();
            let _ = proxy.send_event(Event::Chosen(purpose, paths));
        });
    }

    fn check(&mut self, event_loop: &ActiveEventLoop, result: Result<()>) {
        if let Err(e) = result {
            self.error = Some(e);
            event_loop.exit();
        }
    }
}

/// Asks for files. Empty when cancelled.
fn choose(purpose: &Purpose, owner: isize) -> windows::core::Result<Vec<PathBuf>> {
    let path = |item: &IShellItem| -> windows::core::Result<PathBuf> {
        // SAFETY: The returned string is copied, then freed.
        unsafe {
            let text = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = text.to_string().map(PathBuf::from).unwrap_or_default();
            CoTaskMemFree(Some(text.0.cast()));
            Ok(path)
        }
    };
    let owner = Some(HWND(owner as *mut _));
    let pictures = COMDLG_FILTERSPEC { pszName: w!("PNG, WebP, JPEG, GIF, BMP"), pszSpec: w!("*.png;*.webp;*.jpg;*.jpeg;*.gif;*.bmp") };
    let packages = COMDLG_FILTERSPEC { pszName: w!("Goofcam (*.zip)"), pszSpec: w!("*.zip") };
    let png = COMDLG_FILTERSPEC { pszName: w!("PNG"), pszSpec: w!("*.png") };
    // SAFETY: Standard dialog use on a thread with its own apartment.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Purpose::Export(name) | Purpose::Template(name) = purpose {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let export = matches!(purpose, Purpose::Export(_));
            dialog.SetFileTypes(&[if export { packages } else { png }])?;
            dialog.SetDefaultExtension(if export { w!("zip") } else { w!("png") })?;
            dialog.SetFileName(&HSTRING::from(name.as_str()))?;
            dialog.Show(owner)?;
            return Ok(vec![path(&dialog.GetResult()?)?]);
        }
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&[if *purpose == Purpose::Package { packages } else { pictures }])?;
        let many = matches!(purpose, Purpose::Picture { .. } | Purpose::Layer(_));
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | if many { FOS_ALLOWMULTISELECT } else { Default::default() })?;
        dialog.Show(owner)?;
        let items = dialog.GetResults()?;
        (0..items.GetCount()?).map(|i| path(&items.GetItemAt(i)?.cast()?)).collect()
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.shown.is_none() {
            let result = self.show(event_loop);
            self.check(event_loop, result);
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: Event) {
        if let Event::Chosen(purpose, paths) = event {
            self.waiting = false;
            self.editor.chosen(purpose, paths);
        }
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(shown) = &mut self.shown else { return };
        let repaint = shown.input.on_window_event(&shown.window, &event).repaint;
        match event {
            WindowEvent::CloseRequested => {
                self.editor.leave(Next::Close);
                shown.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => self.editor.set_visible(!hidden),
            WindowEvent::Resized(size) => self.editor.set_visible(size.width > 0),
            WindowEvent::RedrawRequested => {
                let result = self.redraw(event_loop);
                self.check(event_loop, result);
                return;
            }
            _ => {}
        }
        if repaint && let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // An unseen window is never asked to redraw itself.
        if let Some(left) = self.test {
            let result = self.redraw(event_loop);
            self.check(event_loop, result);
            self.test = Some(left.saturating_sub(1));
            if left == 0 {
                event_loop.exit();
            }
            return event_loop.set_control_flow(ControlFlow::Poll);
        }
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

