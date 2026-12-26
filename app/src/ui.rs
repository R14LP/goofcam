//! The window's contents: the picture on top, effects to choose from below.

use std::collections::HashMap;

use egui::{Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Mesh, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, TextureHandle, UiBuilder, Vec2, pos2, vec2};

use crate::APP_NAME;
use crate::capture::CameraInfo;
use crate::effect::Effect;
use crate::engine::{CameraState, OutputState, Status};
use crate::network;
use crate::painter::{PREVIEW, SOFT};
use crate::settings::Settings;

pub const ACCENT: Color32 = rgb(255, 211, 107);
pub const SHEET: Color32 = rgb(17, 19, 18);
pub const PANEL: Color32 = rgb(27, 30, 29);
pub const CARD: Color32 = rgb(40, 44, 42);
pub const CARD_HOVER: Color32 = rgb(58, 63, 60);
pub const TEXT: Color32 = rgb(245, 244, 236);
pub const FAINT: Color32 = rgb(173, 180, 175);
pub const GOOD: Color32 = rgb(111, 229, 175);
pub const WARN: Color32 = rgb(255, 157, 116);
const GLASS: Color32 = Color32::from_rgba_premultiplied(15, 17, 16, 192);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(28, 28, 28, 28);

/// Space around a tile's picture that the selection frame takes.
const EDGE: f32 = 6.0;
const NAME: f32 = 71.0;
const GAP: f32 = 12.0;
/// New pictures read from disk per pass, so scrolling stays smooth.
const LOADS: u32 = 6;

/// Category id, names, and the two colours of its card.
type Category = (&'static str, &'static str, &'static str, [Color32; 2]);
const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
const CATEGORIES: [Category; 8] = [
    ("funny", "Funny", "Eğlenceli", [rgb(255, 176, 46), rgb(255, 94, 58)]),
    ("characters", "Characters", "Karakterler", [rgb(64, 201, 128), rgb(10, 128, 140)]),
    ("cute", "Cute", "Sevimli", [rgb(255, 143, 186), rgb(214, 71, 160)]),
    ("beauty", "Beauty", "Güzellik", [rgb(255, 158, 128), rgb(222, 72, 104)]),
    ("dark", "Dark Side", "Karanlık Taraf", [rgb(168, 26, 36), rgb(38, 8, 18)]),
    ("color", "Color Effect", "Renk Efektleri", [rgb(229, 142, 71), rgb(236, 178, 49)]),
    ("background", "Backgrounds", "Arka Planlar", [rgb(50, 118, 214), rgb(22, 38, 96)]),
    ("own", "Your Effects", "Kendi Efektlerin", [rgb(92, 98, 116), rgb(48, 52, 64)]),
];

/// What the user asked for during one pass over the interface.
#[derive(Debug, PartialEq)]
pub enum Action {
    Mosh(Option<[bool; 3]>),
    Camera(String),
    Effect(Option<String>),
    /// A new key combination for an effect, or none.
    Hotkey(String, Option<String>),
    SettingsChanged,
    RefreshCameras,
    /// Takes the chosen network camera off the list.
    ForgetCamera,
    InstallOutput,
    OpenEffectFolder,
    Editor(Option<std::path::PathBuf>),
    Reload,
}

/// What the lower half shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
pub enum Page {
    #[default]
    Main,
    Categories,
    Category(&'static str),
    Favorites,
    Settings,
}

#[derive(Default)]
pub struct Ui {
    pub mosh: [bool; 3],
    pub turkish: bool,
    pub search: String,
    /// The network camera address being typed.
    pub address: String,
    pub page: Page,
    /// Waiting for the user to press a key combination.
    pub recording: bool,
    /// Something to tell about the last key combination.
    pub notice: Option<String>,
    pub toast: Option<(&'static str, std::time::Instant)>,
    /// Pictures by effect and file name, read when first needed. `None`: the effect has no such picture.
    pub pictures: HashMap<(String, &'static str), Option<TextureHandle>>,
    /// Pictures read during this pass.
    pub loads: u32,
}

pub struct View<'a> {
    pub status: &'a Status,
    pub cameras: &'a [CameraInfo],
    pub effects: &'a [Effect],
    pub problems: &'a [String],
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Uses the fonts Windows already has, so nothing extra is shipped.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let folder = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut heavy = fallback.clone();
    for (file, list) in [("segoeui.ttf", &mut fallback), ("seguisb.ttf", &mut heavy)] {
        if let Ok(bytes) = std::fs::read(folder.join(file)) {
            fonts.font_data.insert(file.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            list.insert(0, file.into());
        }
    }
    let mut icons = fallback.clone();
    for file in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Ok(bytes) = std::fs::read(folder.join(file)) {
            fonts.font_data.insert(file.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            icons.insert(0, file.into());
            break;
        }
    }
    fonts.families.insert(FontFamily::Name("symbols".into()), icons);
    fonts.families.insert(FontFamily::Proportional, fallback);
    fonts.families.insert(FontFamily::Name("bold".into()), heavy);
    fonts
}

pub fn style(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = SHEET;
        v.window_fill = CARD;
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(12);
        v.window_stroke = Stroke::new(1.0, CARD_HOVER);
        v.extreme_bg_color = SHEET;
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        style.animation_time = 0.14;
        style.text_styles.insert(egui::TextStyle::Button, bold(13.5));
        style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        v.override_text_color = Some(TEXT);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        for (w, fill) in [(&mut v.widgets.inactive, CARD), (&mut v.widgets.hovered, CARD_HOVER), (&mut v.widgets.active, CARD_HOVER), (&mut v.widgets.open, CARD_HOVER)] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.corner_radius = CornerRadius::same(6);
            w.bg_stroke = Stroke::new(1.0, LINE);
            w.expansion = 0.0;
        }
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.inactive.bg_fill = rgb(91, 98, 94);
        v.widgets.hovered.bg_fill = rgb(150, 147, 124);
        v.widgets.active.bg_fill = ACCENT;
        v.selection.bg_fill = rgb(143, 106, 38);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size.y = 36.0;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
    });
}

/// Symbols come from the local Windows installation, like the text faces.
pub fn symbol(p: &Painter, center: Pos2, code: char, size: f32, ink: Color32) {
    p.text(center, Align2::CENTER_CENTER, code, FontId::new(size, FontFamily::Name("symbols".into())), ink);
}

pub fn surface(p: &Painter, rect: Rect, radius: f32, fill: Color32) {
    p.rect_filled(rect.translate(vec2(0.0, 1.5)), radius, Color32::from_black_alpha(78));
    p.rect_filled(rect, radius, fill);
    p.rect_stroke(rect, radius, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    p.hline(rect.left() + radius..=rect.right() - radius, rect.top() + 0.5, Stroke::new(1.0, Color32::from_white_alpha(22)));
}

pub fn tool(ui: &mut egui::Ui, code: char, hint: &str, active: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hot = ui.ctx().animate_bool_with_time(r.id.with("hot"), r.hovered(), 0.12);
    let down = r.is_pointer_button_down_on();
    let rect = rect.shrink(if down { 2.0 } else { 0.0 });
    if active {
        surface(ui.painter(), rect, 7.0, ACCENT);
    } else {
        ui.painter().rect_filled(rect, 7.0, Color32::from_white_alpha((hot * 32.0) as u8));
    }
    symbol(ui.painter(), rect.center(), code, if down { 15.0 } else { 17.0 }, if !ui.is_enabled() { FAINT } else if active { SHEET } else { TEXT });
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint)
}

fn whole() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
}

fn picture(paint: &Painter, rect: Rect, radius: f32, texture: egui::TextureId, uv: Rect, tint: Color32) {
    paint.add(egui::epaint::RectShape::filled(rect, radius, tint).with_texture(texture, uv));
}

impl Ui {
    fn t(&self, en: &'static str, tr: &'static str) -> &'static str {
        if self.turkish { tr } else { en }
    }

    pub fn notify(&mut self, en: &'static str, tr: &'static str) {
        self.toast = Some((self.t(en, tr), std::time::Instant::now() + std::time::Duration::from_secs(3)));
    }

    pub fn name<'e>(&self, effect: &'e Effect) -> &'e str {
        if self.turkish { &effect.file.name.tr } else { &effect.file.name.en }
    }

    /// One of an effect's pictures, from disk the first time.
    fn load(&mut self, ctx: &egui::Context, effect: &Effect, file: &'static str) -> Option<egui::TextureId> {
        if let Some(known) = self.pictures.get(&(effect.id.clone(), file)) {
            return known.as_ref().map(TextureHandle::id);
        }
        if self.loads >= LOADS {
            ctx.request_repaint();
            return None;
        }
        self.loads += 1;
        let texture = effect.open_image(file).ok().map(|image| {
            let size = [image.width() as usize, image.height() as usize];
            ctx.load_texture(format!("{}/{file}", effect.id), egui::ColorImage::from_rgba_unmultiplied(size, &image), egui::TextureOptions::LINEAR)
        });
        let id = texture.as_ref().map(TextureHandle::id);
        self.pictures.insert((effect.id.clone(), file), texture);
        id
    }

    pub fn show(&mut self, root: &mut egui::Ui, view: &View, settings: &mut Settings) -> Vec<Action> {
        self.loads = 0;
        let mut actions = Vec::new();
        let all = root.max_rect();
        let split = all.min.y + (all.height() * 0.49).min(all.height() - 330.0).clamp(230.0, 570.0).min((all.width() - 374.0) * 9.0 / 16.0 + 84.0);
        let stage = Rect::from_min_max(all.min, pos2(all.max.x, split));
        let sheet = Rect::from_min_max(pos2(all.min.x, split), all.max);
        let preview = self.stage(root, stage, view, settings, &mut actions);
        if let Some((text, until)) = self.toast {
            if let Some(delay) = until.checked_duration_since(std::time::Instant::now()) {
                bubble(root.painter(), stage.center_top() + vec2(0.0, 44.0), text, TEXT);
                root.ctx().request_repaint_after(delay);
            } else {
                self.toast = None;
            }
        }
        root.painter().rect_filled(sheet, 0.0, SHEET);
        root.painter().hline(sheet.x_range(), split, Stroke::new(1.0, LINE));
        let mut below = root.new_child(UiBuilder::new().max_rect(sheet).layout(Layout::top_down(Align::Min)));
        below.set_clip_rect(sheet);
        let list = self.sheet(&mut below, view, settings, &mut actions);
        if !list.is_empty() {
            Self::arrows(root, preview, view, settings, &list, &mut actions);
        }
        actions
    }

    // ---- upper half ----

    fn stage(&mut self, ui: &mut egui::Ui, stage: Rect, view: &View, settings: &mut Settings, actions: &mut Vec<Action>) -> Rect {
        let paint = ui.painter().clone();
        let on = view.status.camera == CameraState::On;
        let uv = if settings.mirror { Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0)) } else { whole() };
        paint.rect_filled(stage, 0.0, PANEL);
        if on {
            // Zoomed in, so the edges of the picture do not show.
            let zoom = |v: f32| 0.5 + (v - 0.5) * 0.8;
            let near = Rect::from_min_max(pos2(zoom(uv.min.x), 0.2), pos2(zoom(uv.max.x), 0.8));
            paint.image(SOFT, stage, near, Color32::from_gray(154));
        }
        let mut shade = Mesh::default();
        for (p, a) in [(stage.left_top(), 88), (stage.right_top(), 88), (stage.left_bottom(), 182), (stage.right_bottom(), 182)] {
            shade.colored_vertex(p, Color32::from_rgba_unmultiplied(9, 13, 11, a));
        }
        shade.add_triangle(0, 1, 2);
        shade.add_triangle(1, 2, 3);
        paint.add(shade);

        let bar = 68.0;
        let height = stage.height() - 16.0 - bar;
        let width = (height * 16.0 / 9.0).min(stage.width() - 374.0).max(160.0);
        let rect = Rect::from_center_size(pos2(stage.center().x, stage.min.y + 14.0 + height / 2.0), vec2(width, width * 9.0 / 16.0));
        paint.add(egui::epaint::Shadow { offset: [0, 5], blur: 32, spread: 2, color: Color32::from_black_alpha(100) }.as_shape(rect, 10.0));
        paint.rect_filled(rect.expand(1.0), 11.0, Color32::from_black_alpha(180));
        if on {
            picture(&paint, rect, 10.0, PREVIEW, uv, Color32::WHITE);
            let missing = match (view.status.people, view.status.faces) {
                (2, 0 | 1) => Some(self.t("This one needs two people", "Bu efekt için iki kişi gerekli")),
                (1, 0) => Some(self.t("Looking for your face…", "Yüzün aranıyor…")),
                _ => None,
            };
            if let Some(error) = &view.status.effect_error {
                bubble(&paint, rect.center_bottom() - vec2(0.0, 26.0), self.t("Effect failed · See settings", "Efekt yüklenemedi · Ayarlara bak"), WARN);
                ui.interact(rect, ui.scope_id().with("effect-error"), Sense::hover()).on_hover_text(error);
            } else if let Some(text) = missing {
                bubble(&paint, rect.center_bottom() - vec2(0.0, 26.0), text, TEXT);
            }
        } else {
            self.no_picture(&paint, rect, view, settings);
            if ui.interact(rect, ui.scope_id().with("pick-camera"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(self.t("Camera settings", "Kamera ayarları")).clicked() {
                self.go(Page::Settings);
            }
        }

        let brand = stage.min + vec2(38.0, 34.0);
        mask(&paint, brand);
        paint.text(brand + vec2(23.0, -1.0), Align2::LEFT_CENTER, APP_NAME, bold(20.0), TEXT);
        let gear = stage.right_top() + vec2(-36.0, 34.0);
        let flip = gear - vec2(46.0, 0.0);
        let dock = Rect::from_center_size(gear - vec2(23.0, 0.0), vec2(88.0, 38.0));
        surface(&paint, dock, 19.0, GLASS);
        paint.vline(dock.center().x, gear.y - 9.0..=gear.y + 9.0, Stroke::new(1.0, LINE));
        if round_button(ui, flip, "mirror", self.t("Mirror preview", "Önizlemeyi aynala"), false).clicked() {
            settings.mirror = !settings.mirror;
            actions.push(Action::SettingsChanged);
        }
        let color = if settings.mirror { ACCENT } else { TEXT };
        paint.vline(flip.x, flip.y - 9.0..=flip.y + 9.0, Stroke::new(1.5, color));
        for dir in [-1.0, 1.0] {
            let end = flip + vec2(9.0 * dir, 6.0);
            let shape = vec![flip + vec2(3.0 * dir, -6.0), flip + vec2(3.0 * dir, 6.0), end];
            paint.add(Shape::convex_polygon(shape, if dir < 0.0 { color } else { Color32::TRANSPARENT }, Stroke::new(1.5, color)));
        }
        if round_button(ui, gear, "settings", self.t("Settings", "Ayarlar"), false).clicked() {
            self.go(if self.page == Page::Settings { Page::Main } else { Page::Settings });
        }
        symbol(&paint, gear, '\u{e713}', 19.0, if self.page == Page::Settings { ACCENT } else { TEXT });
        let create = Rect::from_center_size(pos2(stage.right() - 90.0, stage.bottom() - 35.0), vec2(144.0, 36.0));
        let r = ui.interact(create, ui.scope_id().with("studio"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        surface(&paint, create.shrink(if r.is_pointer_button_down_on() { 1.0 } else { 0.0 }), 18.0, if r.hovered() { CARD_HOVER } else { GLASS });
        symbol(&paint, create.left_center() + vec2(21.0, 0.0), '\u{e70f}', 16.0, ACCENT);
        paint.text(create.center() + vec2(10.0, 0.0), Align2::CENTER_CENTER, self.t("Effect editor", "Efekt editörü"), bold(13.5), TEXT);
        if r.clicked() {
            actions.push(Action::Editor(None));
        }
        self.output_state(ui, stage, view, actions);
        let row = pos2(stage.center().x, stage.max.y - bar / 2.0 - 1.0);
        match view.effects.iter().find(|e| Some(&e.id) == settings.effect.as_ref()) {
            Some(effect) => {
                if effect.mosh_mode().is_some() {
                    self.mosh_controls(ui, stage, actions);
                }
                let width = (stage.width() - 352.0).min(618.0);
                let bar = Rect::from_center_size(row, vec2(width, 44.0));
                surface(&paint, bar, 12.0, GLASS);
                let keys = (width * 0.60).max(268.0);
                let divider = bar.right() - keys;
                paint.vline(divider, row.y - 13.0..=row.y + 13.0, Stroke::new(1.0, LINE));
                self.current(ui, Rect::from_min_max(bar.min, pos2(divider, bar.bottom())), effect, settings, actions);
                self.trigger_bar(ui, Rect::from_min_max(pos2(divider, bar.top()), bar.max), effect, settings, actions);
            }
            None => {
                self.recording = false;
                let text = if view.status.output == OutputState::NotInstalled {
                    self.t("Install the virtual camera to use Goofcam in other apps", "Goofcam’i diğer uygulamalarda kullanmak için sanal kamerayı kur")
                } else {
                    self.t("Choose Goofcam in your video app", "Görüntülü görüşme uygulamanda Goofcam’i seç")
                };
                paint.text(row, Align2::CENTER_CENTER, text, FontId::proportional(14.0), Color32::from_gray(190));
            }
        }
        rect
    }

    fn arrows(ui: &mut egui::Ui, rect: Rect, view: &View, settings: &Settings, list: &[usize], actions: &mut Vec<Action>) {
        let paint = ui.painter().clone();
        // Steps through the effects that are listed below.
        for (side, step) in [(-1.0, -1_isize), (1.0, 1)] {
            let center = pos2(rect.center().x + side * (rect.width() / 2.0 + 34.0), rect.center().y);
            let r = ui.interact(Rect::from_center_size(center, vec2(40.0, 64.0)), ui.scope_id().with(("step", step)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            paint.circle_filled(center, 19.0, if r.hovered() { CARD_HOVER } else { Color32::from_black_alpha(86) });
            chevron(&paint, center, 6.5, side, TEXT);
            if r.clicked() {
                let now = list.iter().position(|&i| Some(&view.effects[i].id) == settings.effect.as_ref());
                let next = now.map_or(if step > 0 { 0 } else { list.len() - 1 }, |n| (n as isize + step).rem_euclid(list.len() as isize) as usize);
                actions.push(Action::Effect(Some(view.effects[list[next]].id.clone())));
            }
        }
    }

    fn no_picture(&self, paint: &Painter, rect: Rect, view: &View, settings: &Settings) {
        paint.rect_filled(rect, 10.0, PANEL);
        let (title, detail) = match &view.status.camera {
            CameraState::Failed(e) => {
                let detail = if e.contains(network::REFUSED) {
                    self.t("Wrong user name or password. Correct the address in the settings.", "Kullanıcı adı veya parola yanlış. Adresi ayarlardan düzelt.").to_owned()
                } else if e.contains(network::NO_H265) {
                    self.t("This camera sends H.265. Switch it to H.264, or install “HEVC Video Extensions” from the Microsoft Store.", "Bu kamera H.265 gönderiyor. Kamerayı H.264’e al veya Microsoft Store’dan “HEVC Video Uzantıları”nı kur.").to_owned()
                } else if settings.camera.as_deref().is_some_and(network::is_network) {
                    format!("{}\n{e}", self.t("Check the address and that the camera is on. Trying again…", "Adresi ve kameranın açık olduğunu kontrol et. Yeniden deneniyor…"))
                } else {
                    format!("{}\n{e}", self.t("Another program may be using it. Trying again…", "Başka bir program kullanıyor olabilir. Yeniden deneniyor…"))
                };
                (self.t("The camera could not be opened", "Kamera açılamadı"), detail)
            }
            CameraState::Lent => (self.t("The effect editor is using the camera", "Kamera şu an efekt editöründe"), String::new()),
            _ if settings.camera.is_none() => (self.t("No camera selected", "Kamera seçilmedi"), String::new()),
            _ => (self.t("Starting the camera…", "Kamera açılıyor…"), String::new()),
        };
        let c = rect.center() - vec2(0.0, 40.0);
        symbol(paint, c, '\u{e714}', 32.0, FAINT);
        paint.text(rect.center() + vec2(0.0, 2.0), Align2::CENTER_CENTER, title, bold(18.0), TEXT);
        if settings.camera.is_none() && detail.is_empty() {
            let button = Rect::from_center_size(rect.center() + vec2(0.0, 44.0), vec2(156.0, 36.0));
            paint.rect_filled(button, 10.0, ACCENT);
            paint.text(button.center(), Align2::CENTER_CENTER, self.t("Choose camera", "Kamera seç"), bold(14.0), SHEET);
        }
        let mut job = egui::text::LayoutJob::simple(detail, FontId::proportional(13.0), FAINT, rect.width() - 32.0);
        job.halign = Align::Center;
        job.wrap.max_rows = ((rect.height() * 0.5 - 24.0) / 18.0).max(2.0) as usize;
        let galley = paint.layout_job(job);
        paint.galley(pos2(rect.center().x, rect.center().y + 18.0), galley, FAINT);
    }

    /// Lower left: whether other programs can see and use us.
    fn output_state(&self, ui: &mut egui::Ui, stage: Rect, view: &View, actions: &mut Vec<Action>) {
        let (color, text, more) = match &view.status.output {
            OutputState::InUse => (GOOD, self.t("Live", "Yayında"), self.t("Another program is using the camera", "Kamerayı şu anda bir program kullanıyor").to_owned()),
            OutputState::Ready => (FAINT, self.t("Ready", "Hazır"), self.t("Waiting for a program to use the camera", "Bir programın kamerayı kullanması bekleniyor").to_owned()),
            OutputState::NotInstalled => (WARN, self.t("Install the camera", "Kamerayı kur"), self.t("Other programs cannot see the camera yet", "Diğer programlar kamerayı henüz göremiyor").to_owned()),
            OutputState::Failed(e) => (WARN, self.t("Camera problem", "Kamera sorunu"), e.clone()),
        };
        let galley = ui.painter().layout_no_wrap(text.into(), bold(13.0), TEXT);
        let rect = Rect::from_min_size(pos2(stage.min.x + 22.0, stage.max.y - 52.0), galley.size() + vec2(42.0, 16.0));
        let install = view.status.output == OutputState::NotInstalled;
        let r = ui.interact(rect, ui.scope_id().with("output"), if install { Sense::click() } else { Sense::hover() }).on_hover_text(more);
        ui.painter().rect_filled(rect, rect.height() / 2.0, if install && r.hovered() { CARD_HOVER } else { GLASS });
        let r = if install {
            ui.painter().rect_stroke(rect, rect.height() / 2.0, Stroke::new(1.0, WARN.gamma_multiply(0.55)), egui::StrokeKind::Inside);
            r.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else { r };
        let dot = rect.left_center() + vec2(17.0, 0.0);
        ui.painter().circle_filled(dot, 4.5, color);
        ui.painter().galley(pos2(dot.x + 12.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
        if r.clicked() {
            actions.push(Action::InstallOutput);
        }
    }

    fn mosh_controls(&mut self, ui: &mut egui::Ui, stage: Rect, actions: &mut Vec<Action>) {
        use egui::Key;
        let labels = [self.t("Stretch · S", "Uzat · S"), self.t("Glide · G", "Kaydır · G"),
            self.t("Break · B", "Dondur · B"), self.t("Clean · C", "Temizle · C")];
        let keys = !self.recording && ui.memory(|m| m.focused().is_none());
        let step = ((stage.height() - 112.0) / 4.0).min(38.0);
        for (n, key) in [Key::S, Key::G, Key::B, Key::C].into_iter().enumerate() {
            let center = stage.right_center() + vec2(-81.0, (n as f32 - 1.5) * step);
            let rect = Rect::from_center_size(center, vec2(112.0, step - 4.0));
            let r = ui.interact(rect, ui.scope_id().with(("mosh", n)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let active = self.mosh.get(n).copied().unwrap_or(false);
            surface(ui.painter(), rect, 12.0, if active { ACCENT } else if r.hovered() { CARD_HOVER } else { GLASS });
            ui.painter().text(center, Align2::CENTER_CENTER, labels[n], bold(13.0), if active { SHEET } else { TEXT });
            let down = keys && ui.input(|i| i.modifiers.is_none() && i.key_pressed(key));
            if n == 3 {
                if down || r.clicked() { actions.push(Action::Mosh(None)); }
            } else {
                let next = if r.clicked() { !active } else if down { true } else if keys && ui.input(|i| i.key_released(key)) { false } else { active };
                if next != active {
                    self.mosh[n] = next;
                    actions.push(Action::Mosh(Some(self.mosh)));
                }
            }
        }
    }

    fn current(&mut self, ui: &mut egui::Ui, rect: Rect, effect: &Effect, settings: &mut Settings, actions: &mut Vec<Action>) {
        let icon = self.load(ui.ctx(), effect, "icon.png");
        let paint = ui.painter().clone();
        disc(&paint, rect.left_center() + vec2(24.0, 0.0), 16.0, icon, self.name(effect));
        let off = rect.right_center() - vec2(20.0, 0.0);
        let name = Rect::from_min_max(rect.min + vec2(46.0, 0.0), rect.max - vec2(70.0, 0.0));
        label(&paint, name.center() - vec2(0.0, 10.0), self.name(effect), bold(14.0), TEXT, name.width());
        ui.interact(name, ui.scope_id().with("current"), Sense::hover()).on_hover_text(self.name(effect));
        if round_button(ui, off, "off", self.t("Turn the effect off", "Efekti kapat"), false).clicked() {
            actions.push(Action::Effect(None));
        }
        cross(&paint, off, 4.0, TEXT);
        let star = off - vec2(32.0, 0.0);
        self.star(ui, star, effect, settings, actions);
    }

    /// The key combination that switches to this effect from anywhere.
    fn trigger_bar(&mut self, ui: &mut egui::Ui, rect: Rect, effect: &Effect, settings: &Settings, actions: &mut Vec<Action>) {
        let center = rect.center();
        let paint = ui.painter().clone();
        let r = ui.interact(rect, ui.scope_id().with("shortcut"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let hot = ui.ctx().animate_bool(r.id, r.hovered());
        paint.rect_filled(rect.shrink(3.0), 9.0, Color32::from_white_alpha((hot * 24.0) as u8));
        if self.recording {
            paint.rect_stroke(rect, 10.0, Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
        }
        symbol(&paint, rect.left_center() + vec2(23.0, 0.0), '\u{e765}', 21.0, ACCENT);
        let title = if rect.width() > 330.0 && !self.recording && self.notice.is_none() {
            paint.text(rect.left_center() + vec2(44.0, 0.0), Align2::LEFT_CENTER, self.t("Shortcut", "Kısayol"), bold(14.0), TEXT)
        } else {
            Rect::from_min_size(rect.min, vec2(32.0, 0.0))
        };
        let known = settings.hotkeys.get(&effect.id);
        let (text, color) = if self.recording {
            (self.t("Press keys…  Esc to cancel", "Tuşlara bas…  Esc ile vazgeç").to_owned(), ACCENT)
        } else if let Some(n) = &self.notice {
            (n.clone(), WARN)
        } else {
            known.map_or((self.t("Set a key combination", "Tuş kombinasyonu seç").to_owned(), FAINT), |k| (k.clone(), TEXT))
        };
        let field = Rect::from_min_max(pos2(title.max.x + 10.0, rect.min.y), pos2(rect.max.x - 46.0, rect.max.y));
        let galley = paint.layout(text, FontId::proportional(14.0), color, f32::INFINITY);
        if known.is_some() && !self.recording && self.notice.is_none() {
            let key = Rect::from_center_size(field.center(), galley.size() + vec2(20.0, 6.0));
            surface(&paint, key, 6.0, CARD_HOVER);
        }
        paint.with_clip_rect(field).galley(field.center() - galley.size() / 2.0, galley, color);
        let pen = pos2(rect.max.x - 22.0, center.y);
        paint.vline(rect.max.x - 44.0, rect.y_range(), Stroke::new(1.0, Color32::from_white_alpha(18)));

        let color = if r.hovered() || self.recording { TEXT } else { FAINT };
        if self.recording || known.is_some() { cross(&paint, pen, 5.0, color) } else { pencil(&paint, pen, color) }
        let remove = !self.recording && known.is_some() && r.hover_pos().is_some_and(|p| p.x > rect.max.x - 44.0);
        let hint = if remove { self.t("Remove shortcut", "Kısayolu kaldır") } else { self.t("Use Ctrl or Alt with a letter, or a function key", "Ctrl veya Alt ile bir harfe ya da bir işlev tuşuna bas") };
        let r = r.on_hover_text(hint);
        if r.clicked() {
            self.notice = None;
            if !self.recording && known.is_some() && r.interact_pointer_pos().is_some_and(|p| p.x > rect.max.x - 44.0) {
                actions.push(Action::Hotkey(effect.id.clone(), None));
            } else {
                self.recording = !self.recording;
            }
        } else if r.clicked_elsewhere() {
            self.recording = false;
        } else if self.recording {
            // Copy, cut and paste arrive as such, not as keys; nobody should lose those.
            if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)))) {
                self.recording = false;
                self.notice = Some(self.t("These keys are reserved", "Bu tuşlar başka yerde kullanılıyor").to_owned());
                return;
            }
            let pressed = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }));
            match pressed {
                Some((egui::Key::Escape, _)) => self.recording = false,
                Some((key, m)) => {
                    let function = key.name().len() > 1 && key.name().starts_with('F') && key.name()[1..].chars().all(|c| c.is_ascii_digit());
                    // Without Ctrl or Alt it would swallow normal typing everywhere.
                    if function || ((m.ctrl || m.alt) && key.name().len() == 1) {
                        let mut combination = String::new();
                        for (held, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
                            if held {
                                combination += name;
                            }
                        }
                        self.recording = false;
                        actions.push(Action::Hotkey(effect.id.clone(), Some(combination + key.name())));
                    } else {
                        self.notice = Some(self.t("Use Ctrl or Alt with a letter", "Ctrl veya Alt ile bir harf seç").to_owned());
                        self.recording = false;
                    }
                }
                None => {}
            }
        }
    }

    // ---- lower half ----

    fn go(&mut self, page: Page) {
        self.page = page;
        self.search.clear();
        self.recording = false;
    }

    /// Effects of the current page, in order.
    fn listed(&self, view: &View, settings: &Settings) -> Vec<usize> {
        let all = 0..view.effects.len();
        if !self.search.trim().is_empty() {
            let fold = |text: &str| text.replace(['İ', 'ı'], "i").to_lowercase();
            let needle = fold(self.search.trim());
            return all.filter(|&i| {
                let e = &view.effects[i];
                [&e.file.name.en, &e.file.name.tr, &e.id].iter().any(|name| fold(name).contains(&needle))
            }).collect();
        }
        match self.page {
            Page::Main | Page::Categories | Page::Settings => {
                let featured = |&i: &usize| view.effects[i].file.featured;
                all.clone().filter(featured).chain(all.filter(|i| !featured(i))).collect()
            }
            Page::Category(c) => all.filter(|&i| category(&view.effects[i]) == c).collect(),
            Page::Favorites => settings.favorites.iter().filter_map(|id| view.effects.iter().position(|e| e.id == *id)).collect(),
        }
    }

    fn sheet(&mut self, ui: &mut egui::Ui, view: &View, settings: &mut Settings, actions: &mut Vec<Action>) -> Vec<usize> {
        let space = ui.max_rect();
        // Fit a complete first row, including captions, even at minimum window size.
        let width = (space.width() - (space.width() * 0.09).clamp(48.0, 144.0)).min(1530.0);
        let target = ((space.height() - 172.0) * 0.6).clamp(104.0, (width * 0.12).clamp(120.0, 160.0));
        let columns = ((width + GAP) / (target + EDGE * 2.0 + GAP)).round().max(3.0) as usize;
        let tile = ((width + GAP) / columns as f32 - GAP - EDGE * 2.0).floor();
        let width = (tile + GAP + EDGE * 2.0) * columns as f32 - GAP;
        let left = (space.center().x - width / 2.0).round();
        let top = space.min.y.round();
        let mut head = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left + EDGE, top + 12.0), vec2(width - EDGE * 2.0, 36.0))).layout(Layout::left_to_right(Align::Center)));
        let changed = self.header(&mut head);
        let list = self.listed(view, settings);
        let body = Rect::from_min_max(pos2(left, top + 62.0), pos2(left + width + 16.0, space.max.y));
        let mut body = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
        let searching = !self.search.trim().is_empty();
        let mut scroll = egui::ScrollArea::vertical().id_salt(("sheet", self.page, searching)).auto_shrink([false, false]);
        if searching && changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(&mut body, |ui| {
            ui.set_width(width);
            if !searching {
                match self.page {
                    Page::Settings => return self.settings_page(ui, view, settings, actions),
                    Page::Categories => return self.categories(ui, view),
                    Page::Category("own") => {
                        ui.horizontal(|ui| {
                            ui.add_space(EDGE);
                            self.editor_buttons(ui, actions);
                        });
                        for problem in view.problems {
                            ui.label(RichText::new(problem).size(13.0).color(WARN));
                        }
                        ui.add_space(4.0);
                    }
                    _ => {}
                }
            }
            if list.is_empty() {
                let (title, text) = match self.page {
                    _ if searching => (self.t("No matching effects", "Eşleşen efekt yok"), self.t("Try another name or clear the search.", "Başka bir ad dene veya aramayı temizle.")),
                    Page::Favorites => (self.t("No favorites yet", "Henüz favorin yok"), self.t("Click the star on an effect to add it here.", "Bir efekti buraya eklemek için yıldızına tıkla.")),
                    Page::Category("own") => (self.t("Create your first effect", "İlk efektini oluştur"), self.t("Start in the editor or add an effect to the folder.", "Editörü aç veya klasöre bir efekt ekle.")),
                    _ => (self.t("No effects here yet", "Henüz efekt yok"), self.t("Try another category.", "Başka bir kategori dene.")),
                };
                ui.add_space(36.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(title).font(bold(18.0)));
                    ui.label(RichText::new(text).size(14.0).color(FAINT));
                });
            }
            // Reserve the editor toolbar before sizing the first row. Crop
            // portraits vertically on short displays instead of stretching them.
            let toolbar = if !searching && self.page == Page::Category("own") { 56.0 } else { 0.0 };
            let height = (tile * 5.0 / 3.0).round().min((space.height() - 148.0 - toolbar).max(120.0));
            for row in list.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for &i in row {
                        self.tile(ui, &view.effects[i], settings, actions, vec2(tile, height));
                    }
                });
            }
            ui.add_space(20.0);
        });
        list
    }

    fn header(&mut self, ui: &mut egui::Ui) -> bool {
        let compact = ui.available_width() < 890.0;
        let search = !self.search.trim().is_empty();
        let crumb = match self.page {
            _ if search => Some(self.t("Search results", "Arama sonuçları")),
            Page::Settings => Some(self.t("Settings", "Ayarlar")),
            Page::Category(id) if id != "own" => CATEGORIES.iter().find(|c| c.0 == id).map(|c| self.t(c.1, c.2)),
            _ => None,
        };
        if let Some(title) = crumb {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            let close = round_button(ui, rect.center(), "back", self.t("Back", "Geri"), true);
            cross(ui.painter(), rect.center(), 5.0, TEXT);
            let parent = if !search && matches!(self.page, Page::Category(_)) { Page::Categories } else { Page::Main };
            let link = if parent == Page::Categories { self.t("Categories", "Kategoriler") } else { self.t("Home", "Ana sayfa") };
            let home = ui.add(egui::Label::new(RichText::new(link).font(bold(15.0)).color(FAINT)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            chevron(ui.painter(), rect.center(), 5.0, 1.0, FAINT);
            ui.label(RichText::new(title).font(bold(17.0)));
            if close.clicked() || home.clicked() {
                self.go(parent);
            }
        } else {
            ui.spacing_mut().item_spacing.x = if compact { 16.0 } else { 30.0 };
            for (page, title) in [
                (Page::Main, self.t("Effects", "Efektler")),
                (Page::Categories, self.t("Categories", "Kategoriler")),
                (Page::Favorites, self.t("Favorites", "Favoriler")),
                (Page::Category("own"), self.t("Your Effects", "Kendi Efektlerin")),
            ] {
                let active = self.page == page;
                let paint = ui.painter().clone();
                let galley = paint.layout_no_wrap(title.into(), bold(if compact { 14.0 } else { 16.0 }), TEXT);
                let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 27.0, 36.0), Sense::click());
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                let at = rect.left_center() + vec2(10.0, 0.0);
                let color = if active { ACCENT } else if r.hovered() { TEXT } else { FAINT };
                let glyph = match page {
                    Page::Main => '\u{e7aa}',
                    Page::Categories => '\u{f0e2}',
                    Page::Favorites => '\u{e734}',
                    _ => '\u{e8b7}',
                };
                symbol(&paint, at, glyph, 17.0, color);
                paint.galley_with_override_text_color(rect.left_center() + vec2(27.0, -galley.size().y / 2.0), galley, if active || r.hovered() { TEXT } else { FAINT });
                let selected = ui.ctx().animate_bool_with_time(r.id.with("tab"), active, 0.16);
                if selected > 0.0 {
                    let line = Rect::from_center_size(rect.center_bottom() + vec2(0.0, 4.0), vec2(rect.width() * selected, 2.0));
                    paint.rect_filled(line, 1.0, ACCENT);
                }
                if r.clicked() {
                    self.go(page);
                }
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let hint = RichText::new(self.t("Search effects", "Efekt ara")).size(14.0).color(FAINT);
            let width = (ui.available_width() - 74.0).clamp(60.0, if compact { 134.0 } else { 204.0 });
            ui.spacing_mut().interact_size.y = 20.0;
            Frame::new().fill(Color32::from_black_alpha(88)).stroke(Stroke::new(1.0, LINE)).corner_radius(17.0).inner_margin(Margin { left: 36, right: 30, top: 7, bottom: 7 }).show(ui, |ui| {
                let field = ui.add(egui::TextEdit::singleline(&mut self.search).id(egui::Id::unique("search")).font(FontId::proportional(14.0)).hint_text(hint).frame(Frame::NONE).min_size(vec2(0.0, 20.0)).align(Align2::LEFT_CENTER).desired_width(width));
                let lens = field.rect.left_center() - vec2(18.0, 1.0);
                let color = if field.has_focus() { ACCENT } else { FAINT };
                ui.painter().circle_stroke(lens, 5.3, Stroke::new(1.7, color));
                ui.painter().line_segment([lens + vec2(3.5, 3.5), lens + vec2(7.5, 7.5)], Stroke::new(1.7, color));
                if !self.search.is_empty() {
                    let at = field.rect.right_center() + vec2(13.0, 0.0);
                    let clear = ui.interact(Rect::from_center_size(at, Vec2::splat(25.0)), field.id.with("clear"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    cross(ui.painter(), at, 4.0, if clear.hovered() { TEXT } else { FAINT });
                    if clear.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.search.clear();
                    }
                }
                field.changed()
            }).inner
        }).inner
    }

    fn editor_buttons(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let label = RichText::new(self.t("Effect editor", "Efekt editörü")).font(bold(14.0)).color(SHEET);
        let open = ui.add(egui::Button::new(label).min_size(vec2(114.0, 36.0)).fill(ACCENT)).on_hover_cursor(egui::CursorIcon::PointingHand);
        if open.clicked() {
            actions.push(Action::Editor(None));
        }
        if tool(ui, '\u{e8b7}', self.t("Open folder", "Klasörü aç"), false).clicked() {
            actions.push(Action::OpenEffectFolder);
        }
        if tool(ui, '\u{e72c}', self.t("Reload", "Yenile"), false).clicked() {
            actions.push(Action::Reload);
        }
    }

    /// A tall picture with a round badge, the name, and who made it.
    fn tile(&mut self, ui: &mut egui::Ui, effect: &Effect, settings: &mut Settings, actions: &mut Vec<Action>, tile: Vec2) {
        let (rect, response) = ui.allocate_exact_size(tile + vec2(EDGE * 2.0, EDGE + NAME), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = settings.effect.as_ref() == Some(&effect.id);
        let (card, icon) = (self.load(ui.ctx(), effect, "card.jpg"), self.load(ui.ctx(), effect, "icon.png"));
        let over = ui.ctx().animate_bool_with_time(response.id.with("over"), response.contains_pointer(), 0.12);
        let paint = ui.painter().clone();
        let select = ui.ctx().animate_bool_with_time(response.id.with("selected"), selected, 0.16);
        let press = ui.ctx().animate_bool_with_time(response.id.with("press"), response.is_pointer_button_down_on(), 0.08);
        let photo = Rect::from_min_size(rect.min + Vec2::splat(EDGE), tile).shrink(press * 2.0);
        if select > 0.0 {
            paint.rect_stroke(photo.expand(3.5), 15.0, Stroke::new(2.5, ACCENT.gamma_multiply(select)), egui::StrokeKind::Middle);
        }
        paint.rect_filled(photo, 12.0, CARD.lerp_to_gamma(CARD_HOVER, over));
        if let Some(card) = card {
            let zoom = 0.04 * over;
            let crop = (0.5 - 0.30 * tile.y / tile.x).max(0.0);
            let uv = whole().shrink2(vec2(zoom, crop + zoom));
            picture(&paint, photo, 12.0, card, uv, Color32::from_gray((255.0 - 72.0 * select) as u8));
        } else if self.pictures.contains_key(&(effect.id.clone(), "card.jpg")) {
            gradient(&paint, photo, 12.0, [CARD_HOVER, PANEL], 1.0 + 0.15 * over);
            mask(&paint, photo.center());
        }
        paint.rect_stroke(photo, 12.0, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        let radius = tile.x * (0.222 + 0.025 * over);
        let badge = photo.center_bottom() - vec2(0.0, radius * 0.55);
        if selected {
            paint.circle_filled(badge, radius + 2.5, ACCENT);
        }
        disc(&paint, badge, radius, icon, self.name(effect));
        let line = photo.max.y + 24.0;
        if response.hovered() {
            response.clone().on_hover_text(self.name(effect));
        }
        label(&paint, pos2(rect.center().x, line), self.name(effect), bold(15.0), if selected { ACCENT } else { TEXT }, tile.x);
        let own = is_own(effect);
        let by = if !effect.file.author.is_empty() { format!("{}{}", self.t("by ", ""), effect.file.author) } else if own { self.t("by you", "senin efektin").to_owned() } else { format!("{}{APP_NAME}", self.t("by ", "")) };
        label(&paint, pos2(rect.center().x, line + 20.0), &by, FontId::proportional(13.0), FAINT, tile.x);
        let known = settings.favorites.contains(&effect.id);
        let mut star = false;
        if known || selected || response.contains_pointer() {
            star = self.star(ui, photo.min + Vec2::splat(18.0), effect, settings, actions);
        }
        let mut edit = false;
        if own {
            let at = photo.right_top() + vec2(-18.0, 18.0);
            let r = ui.interact(Rect::from_center_size(at, Vec2::splat(30.0)), response.id.with("edit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(self.t("Edit effect", "Efekti düzenle"));
            paint.circle_filled(at, 14.0, if r.hovered() { CARD_HOVER } else { GLASS });
            pencil(&paint, at, TEXT);
            edit = r.clicked();
            if edit {
                actions.push(Action::Editor(Some(effect.dir.clone())));
            }
        }
        if let Some(keys) = settings.hotkeys.get(&effect.id) {
            let mut job = egui::text::LayoutJob::simple_singleline(keys.clone(), bold(11.0), TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(photo.width() - 18.0);
            let galley = paint.layout_job(job);
            let size = galley.size() + vec2(12.0, 6.0);
            let below = own || size.x > photo.width() - 42.0;
            let center = if below {
                photo.center_bottom() - vec2(0.0, radius * 1.55 + 16.0)
            } else {
                photo.right_top() + vec2(-size.x * 0.5 - 6.0, 18.0)
            };
            let tag = Rect::from_center_size(center, size);
            paint.rect_filled(tag, tag.height() / 2.0, GLASS);
            paint.galley(tag.min + vec2(6.0, 3.0), galley, TEXT);
        }
        if response.clicked() && !star && !edit {
            // A second click turns the effect off again.
            actions.push(Action::Effect((!selected).then(|| effect.id.clone())));
            self.notice = None;
        }
    }

    /// The favorite switch. True when it was clicked.
    fn star(&self, ui: &mut egui::Ui, center: Pos2, effect: &Effect, settings: &mut Settings, actions: &mut Vec<Action>) -> bool {
        let place = settings.favorites.iter().position(|f| *f == effect.id);
        let r = ui.interact(Rect::from_center_size(center, Vec2::splat(28.0)), ui.scope_id().with(("star", &effect.id, center.x as i32)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let paint = ui.painter();
        paint.circle_filled(center, 13.0, Color32::from_black_alpha(if r.hovered() { 190 } else { 120 }));
        symbol(paint, center, if place.is_some() { '\u{e735}' } else { '\u{e734}' }, 15.0, if place.is_some() { ACCENT } else { TEXT });
        let text = match place {
            Some(p) if p < 9 => format!("{} (Ctrl+Alt+{})", self.t("Remove from favorites", "Favorilerden çıkar"), p + 1),
            Some(_) => self.t("Remove from favorites", "Favorilerden çıkar").to_owned(),
            None => self.t("Add to favorites", "Favorilere ekle").to_owned(),
        };
        if r.on_hover_text(text).clicked() {
            match place {
                Some(p) => {
                    settings.favorites.remove(p);
                }
                None => settings.favorites.push(effect.id.clone()),
            }
            actions.push(Action::SettingsChanged);
            return true;
        }
        false
    }

    fn categories(&mut self, ui: &mut egui::Ui, view: &View) {
        let per_row = if ui.available_width() < 1000.0 { 2 } else { 4 };
        let width = (ui.available_width() - EDGE * 2.0 - 12.0 * (per_row - 1) as f32) / per_row as f32;
        for row in CATEGORIES.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(EDGE);
                for (n, (id, en, tr, colors)) in row.iter().enumerate() {
                    if n > 0 {
                        ui.add_space(12.0);
                    }
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 116.0), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let paint = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    // Keep the title over the darker end of the gradient.
                    let colors = [PANEL, colors[0].lerp_to_gamma(colors[1], 0.35).lerp_to_gamma(SHEET, 0.68)];
                    gradient(&paint, rect, 14.0, colors, if r.hovered() { 1.16 } else { 1.0 });
                    let inside = view.effects.iter().filter(|e| category(e) == *id);
                    let count = inside.clone().count();
                    let preview: Vec<_> = inside.take(if width < 280.0 { 2 } else { 3 }).collect();
                    if preview.is_empty() && *id == "own" {
                        let at = rect.right_center() - vec2(44.0, 0.0);
                        paint.circle_filled(at, 26.0, Color32::from_white_alpha(22));
                        symbol(&paint, at, '\u{e8b7}', 21.0, TEXT);
                    }
                    for (k, effect) in preview.into_iter().enumerate().rev() {
                        let icon = self.load(ui.ctx(), effect, "icon.png");
                        let at = pos2(rect.max.x - 34.0 - k as f32 * 34.0, rect.center().y + if k % 2 == 0 { 14.0 } else { -14.0 });
                        disc(&paint, at, 27.0, icon, self.name(effect));
                    }
                    let galley = paint.layout(self.t(en, tr).to_owned(), bold(18.0), Color32::WHITE, width - if width < 280.0 { 109.0 } else { 144.0 });
                    let at = rect.left_center() + vec2(16.0, -(galley.size().y + 21.0) / 2.0);
                    let sub = if count == 0 && *id == "own" {
                        self.t("Create an effect", "Efekt oluştur").to_owned()
                    } else {
                        let unit = if count == 1 { self.t("effect", "efekt") } else { self.t("effects", "efekt") };
                        format!("{count} {unit}")
                    };
                    paint.text(at + vec2(0.0, galley.size().y + 3.0), Align2::LEFT_TOP, sub, FontId::proportional(14.0), Color32::from_white_alpha(215));
                    paint.galley(at, galley, Color32::WHITE);
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.go(Page::Category(id));
                    }
                }
            });
            ui.add_space(4.0);
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, view: &View, settings: &mut Settings, actions: &mut Vec<Action>) {
        let row = |ui: &mut egui::Ui, title: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            Frame::new().fill(PANEL).corner_radius(5.0).inner_margin(Margin::symmetric(18, 10)).outer_margin(Margin::symmetric(EDGE as i8, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).font(bold(14.5)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| add(ui));
                });
            });
        };
        let current = view.cameras.iter().find(|c| Some(&c.link) == settings.camera.as_ref()).map_or(self.t("Choose a camera", "Kamera seç"), |c| c.name.as_str());
        let chosen = settings.camera.clone();
        let none = self.t("No camera found", "Kamera bulunamadı");
        let forget = self.t("Remove this network camera", "Bu ağ kamerasını kaldır");
        row(ui, self.t("Camera", "Kamera"), &mut |ui| {
            ui.visuals_mut().widgets.inactive.weak_bg_fill = CARD_HOVER;
            let list = egui::ComboBox::from_id_salt("camera").width(300.0).truncate().selected_text(current).show_ui(ui, |ui| {
                for camera in view.cameras {
                    if ui.selectable_label(Some(&camera.link) == chosen.as_ref(), &camera.name).clicked() {
                        actions.push(Action::Camera(camera.link.clone()));
                    }
                }
                if view.cameras.is_empty() {
                    ui.label(none);
                }
            });
            if list.response.clicked() {
                actions.push(Action::RefreshCameras);
            }
            if chosen.as_deref().is_some_and(network::is_network) && tool(ui, '\u{e74d}', forget, false).clicked() {
                actions.push(Action::ForgetCamera);
            }
        });
        let mut address = std::mem::take(&mut self.address);
        let mut done = false;
        row(ui, self.t("Network camera (RTSP)", "Ağ kamerası (RTSP)"), &mut |ui| {
            let add = ui.add_enabled(!address.trim().is_empty(), egui::Button::new(self.t("Add", "Ekle")).min_size(vec2(64.0, 36.0)));
            let field = ui.add(egui::TextEdit::singleline(&mut address).id(egui::Id::unique("address")).hint_text("rtsp://user:password@192.168.1.20:554/stream").margin(Margin::symmetric(10, 9)).desired_width(300.0));
            done = add.clicked() || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !address.trim().is_empty());
        });
        if done {
            if let Some(link) = network::address(&address) {
                address.clear();
                if !settings.network.contains(&link) {
                    settings.network.push(link.clone());
                }
                actions.push(Action::Camera(link));
            } else {
                self.notify("This is not an RTSP address", "Bu bir RTSP adresi değil");
            }
        }
        self.address = address;
        row(ui, self.t("Mirror the preview (others see you the right way round)", "Önizlemeyi aynala (karşı taraf seni düz görür)"), &mut |ui| {
            if toggle(ui, &mut settings.mirror).clicked() {
                actions.push(Action::SettingsChanged);
            }
        });
        row(ui, self.t("Your Effects", "Kendi Efektlerin"), &mut |ui| {
            self.editor_buttons(ui, actions);
        });
        ui.add_space(6.0);
        let mut lines = vec![
            self.t("Ctrl+Alt+1…9 switches to your favorites from anywhere, Ctrl+Alt+0 turns the effect off.", "Ctrl+Alt+1…9 her yerden favorilerine geçer, Ctrl+Alt+0 efekti kapatır.").to_owned(),
            self.t("Closing the window keeps the program running next to the clock. The real camera is off while nobody uses it.", "Pencereyi kapatınca program saatin yanında çalışmaya devam eder. Kimse kullanmıyorken gerçek kamera kapalıdır.").to_owned(),
        ];
        let mut last = format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
        if view.status.camera == CameraState::On && view.status.fps > 0.0 {
            last += &format!("  ·  {:.0} fps  ·  {:.1} ms", view.status.fps, view.status.frame_ms);
        }
        lines.push(last);
        for (text, color) in lines.iter().map(|l| (l, FAINT)).chain(view.status.effect_error.iter().map(|e| (e, WARN))) {
            ui.horizontal(|ui| {
                ui.add_space(EDGE);
                ui.label(RichText::new(text).size(13.0).color(color));
            });
        }
    }
}

/// The page an effect belongs to.
fn category(effect: &Effect) -> &str {
    if is_own(effect) { "own" } else { &effect.file.category }
}

fn is_own(effect: &Effect) -> bool {
    effect.dir.parent() == Some(crate::settings::effects_folder())
}

/// One centred line, shortened to fit.
fn label(paint: &Painter, top: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = paint.layout_job(job);
    paint.galley(pos2(top.x - galley.size().x / 2.0, top.y), galley, color);
}

/// A round picture with a dark line and a white ring.
fn disc(paint: &Painter, center: Pos2, radius: f32, icon: Option<egui::TextureId>, name: &str) {
    paint.circle_filled(center, radius + 1.2, rgb(12, 12, 15));
    paint.circle_filled(center, radius, TEXT);
    let inner = radius - 2.0;
    match icon {
        Some(icon) => picture(paint, Rect::from_center_size(center, Vec2::splat(inner * 2.0)), inner, icon, whole(), Color32::WHITE),
        None => {
            paint.circle_filled(center, inner, CARD_HOVER);
            paint.text(center, Align2::CENTER_CENTER, name.chars().next().unwrap_or(' '), bold(radius * 0.8), TEXT);
        }
    }
}

fn bubble(paint: &Painter, center: Pos2, text: &str, color: Color32) {
    let galley = paint.layout_no_wrap(text.into(), FontId::proportional(14.0), color);
    let rect = Rect::from_center_size(center, galley.size() + vec2(30.0, 14.0));
    paint.rect_filled(rect, rect.height() / 2.0, Color32::from_black_alpha(185));
    paint.galley(rect.min + vec2(15.0, 7.0), galley, color);
}

/// Left to right colours in a rounded box, as vertical slices.
fn gradient(paint: &Painter, rect: Rect, radius: f32, [a, b]: [Color32; 2], light: f32) {
    let mut mesh = Mesh::default();
    let n = 48_u32;
    for k in 0..=n {
        let f = k as f32 / n as f32;
        // Slices are denser at the ends, where the corners bend.
        let f = f * f * (3.0 - 2.0 * f);
        let x = rect.min.x + rect.width() * f;
        let d = (radius - (x - rect.min.x).min(rect.max.x - x)).max(0.0);
        let inset = radius - (radius * radius - d * d).max(0.0).sqrt();
        let color = a.lerp_to_gamma(b, f);
        let color = rgb((f32::from(color.r()) * light).min(255.0) as u8, (f32::from(color.g()) * light).min(255.0) as u8, (f32::from(color.b()) * light).min(255.0) as u8);
        mesh.colored_vertex(pos2(x, rect.min.y + inset), color);
        mesh.colored_vertex(pos2(x, rect.max.y - inset), color.lerp_to_gamma(Color32::BLACK, 0.18));
        if k > 0 {
            let i = k * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    paint.add(mesh);
}

fn round_button(ui: &mut egui::Ui, center: Pos2, id: &str, hint: &str, filled: bool) -> Response {
    let r = ui.interact(Rect::from_center_size(center, Vec2::splat(34.0)), ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = ui.ctx().animate_bool(r.id.with("hover"), r.hovered());
    if filled || hot > 0.0 {
        let base = if filled { CARD } else { Color32::TRANSPARENT };
        ui.painter().circle_filled(center, if r.is_pointer_button_down_on() { 14.0 } else { 16.0 }, base.lerp_to_gamma(CARD_HOVER, hot));
    }
    r.on_hover_text(hint)
}

/// An on/off switch.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let how = ui.ctx().animate_bool(response.id, *on);
    ui.painter().rect_filled(rect, 13.0, CARD_HOVER.lerp_to_gamma(ACCENT, how));
    let center = pos2(rect.min.x + 13.0 + 18.0 * how, rect.center().y);
    ui.painter().circle_filled(center + vec2(0.0, 1.5), 10.0, Color32::from_black_alpha(76));
    ui.painter().circle_filled(center, 9.5, TEXT.lerp_to_gamma(SHEET, how));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn cross(paint: &Painter, c: Pos2, d: f32, color: Color32) {
    for (a, b) in [(vec2(-d, -d), vec2(d, d)), (vec2(-d, d), vec2(d, -d))] {
        paint.line_segment([c + a, c + b], Stroke::new(2.0, color));
    }
}

/// An arrow head pointing right for a positive `side`.
fn chevron(paint: &Painter, c: Pos2, size: f32, side: f32, color: Color32) {
    paint.add(Shape::line(vec![c + vec2(-side * size * 0.45, -size), c + vec2(side * size * 0.45, 0.0), c + vec2(-side * size * 0.45, size)], Stroke::new(2.4, color)));
}

fn pencil(paint: &Painter, c: Pos2, color: Color32) {
    symbol(paint, c, '\u{e70f}', 16.0, color);
}

/// A small version of the tray mask.
fn mask(paint: &Painter, c: Pos2) {
    let coral = ACCENT;
    paint.rect_filled(Rect::from_center_size(c, vec2(21.0, 12.0)), 5.0, coral);
    for sign in [-1.0, 1.0] {
        let eye = c + vec2(8.0 * sign, 0.0);
        paint.circle_filled(eye, 8.5, coral);
        paint.add(Shape::ellipse_filled(eye, vec2(4.4, 3.0), SHEET));
    }
}
