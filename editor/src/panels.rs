//! Everything around the preview.

use egui::{Align, Button, CentralPanel, Color32, ComboBox, CornerRadius, DragValue, FontId, Frame, Key, Layout, Margin, Modifiers, Panel, Rect, RichText, ScrollArea, Sense, Slider, Stroke, TextEdit, TextureHandle, Ui, UiBuilder, Vec2, pos2, vec2};
use goofcam::effect::{self, Effect};
use goofcam::tracker::EXPRESSIONS;
use serde_json::{Value, json};

use crate::doc::{hidden, number};
use crate::schema::{self, Field, Kind, Text};
use crate::{Editor, Next, Purpose, Request, Source, Tab, Tool, complete, expression_index};

pub use goofcam::ui::{ACCENT, FAINT, WARN};
use goofcam::ui::{PANEL as BACK, CARD, CARD_HOVER as RAISED, GOOD, SHEET, TEXT, bold, surface, symbol, tool};

const BAD: Color32 = Color32::from_rgb(255, 128, 114);

fn layer_icon(id: &str) -> char {
    match id {
        "sprite" | "overlay" => '\u{eb9f}',
        "faceTexture" => '\u{e790}',
        "faceParts" | "warp" => '\u{e76e}',
        "iris" => '\u{e890}',
        "background" => '\u{e7aa}',
        "faceSwap" => '\u{e716}',
        "retouch" => '\u{e70f}',
        _ => '\u{e71c}',
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(bold(14.0)));
}

fn faint(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.5).color(FAINT)
}

fn panel(margin: i8) -> Frame {
    Frame::new().fill(BACK).inner_margin(Margin::same(margin))
}

/// Changes a field, and leaves it out of the file when it only says what is the case anyway.
fn put(object: &mut Value, field: &Field, value: Value) {
    let Some(map) = object.as_object_mut() else { return };
    if !field.required() && value == field.default_value() {
        map.remove(field.key);
    } else {
        map.insert(field.key.into(), value);
    }
}

impl Editor {
    pub fn title(&self) -> String {
        let Some(doc) = &self.doc else { return self.t(("Goofcam effect editor", "Goofcam efekt editörü")).into() };
        let name = [doc.name(self.turkish), doc.name(!self.turkish)].into_iter().find(|n| !n.is_empty()).unwrap_or(self.t(("New effect", "Yeni efekt")));
        format!("{}{name} · {}", if doc.dirty { "● " } else { "" }, self.t(("Goofcam effect editor", "Goofcam efekt editörü")))
    }

    /// Draws the whole window and says what the window has to do.
    pub fn ui(&mut self, root: &mut Ui) -> Vec<Request> {
        let dropped = root.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect::<Vec<_>>());
        if !dropped.is_empty() {
            self.dropped(dropped);
        }
        root.spacing_mut().interact_size.y = 28.0;
        root.spacing_mut().button_padding = vec2(9.0, 4.0);
        root.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let busy = self.asking.is_some();
        root.add_enabled_ui(!busy, |ui| {
            if self.doc.is_some() {
                if !busy {
                    self.keys(ui);
                }
                self.editing(ui);
            } else {
                self.start_page(ui);
            }
        });
        self.question(root);
        self.toast(root);
        // While something is held or typed, the changes still belong together.
        if !root.input(|i| i.pointer.any_down()) && !root.ctx().text_edit_focused() && let Some(doc) = &mut self.doc {
            doc.settle();
        }
        std::mem::take(&mut self.requests)
    }

    fn keys(&mut self, ui: &Ui) {
        let hit = |m: Modifiers, k: Key| ui.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::COMMAND, Key::S) {
            self.save();
        }
        if ui.ctx().text_edit_focused() {
            return;
        }
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || hit(Modifiers::COMMAND, Key::Y) {
            self.undo(false);
        }
        if hit(Modifiers::COMMAND, Key::Z) {
            self.undo(true);
        }
        if hit(Modifiers::NONE, Key::Escape) {
            self.tool = Tool::Move;
        }
        if hit(Modifiers::NONE, Key::Space) {
            self.playing = !self.playing;
        }
        if let Some(i) = self.selected {
            if hit(Modifiers::COMMAND, Key::D) {
                self.copy_layer(i);
            }
            if hit(Modifiers::NONE, Key::Delete) {
                self.remove_layer(i);
            }
            for (key, x, y) in [(Key::ArrowLeft, -0.01, 0.0), (Key::ArrowRight, 0.01, 0.0), (Key::ArrowUp, 0.0, -0.01), (Key::ArrowDown, 0.0, 0.01)] {
                let x = if self.mirrored() { -x } else { x };
                let step = if hit(Modifiers::SHIFT, key) { 5.0 } else if hit(Modifiers::NONE, key) { 1.0 } else { continue };
                if self.layer_type() == Some("sprite") && let Some(doc) = &mut self.doc {
                    let layer = &mut doc.layers_mut()[i];
                    let at = |n: usize| layer["offset"][n].as_f64().unwrap_or(0.0);
                    layer["offset"] = json!([number(at(0) + x * step), number(at(1) + y * step), number(at(2))]);
                }
            }
        }
    }

    // ---- start page ----

    fn start_page(&mut self, ui: &mut Ui) {
        CentralPanel::default().frame(panel(32).fill(SHEET)).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let width = ui.available_width() - 12.0;
                ui.set_width(width);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t(("Make your own effect", "Kendi efektini yap"))).font(bold(30.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(self.t(("Show the folder", "Klasörü göster"))).clicked() {
                            let _ = std::fs::create_dir_all(&self.root);
                            self.requests.push(Request::ShowFolder(self.root.clone()));
                        }
                        if ui.button(self.t(("Open a package…", "Paket aç…"))).on_hover_text(self.t(("An effect somebody gave you (.zip)", "Birinin sana verdiği efekt (.zip)"))).clicked() {
                            self.requests.push(Request::Files(Purpose::Package));
                        }
                    });
                });
                ui.label(faint(self.t(("Choose a template or drop an image or effect package here.", "Bir şablon seç ya da buraya bir resim veya efekt paketi bırak."))));
                ui.add_space(16.0);
                let icons = ['\u{e710}', '\u{e7c2}', '\u{e890}', '\u{e790}', '\u{e76e}', '\u{e8f2}', '\u{e734}', '\u{e7aa}', '\u{e71c}'];
                let tones = [ACCENT, GOOD, Color32::from_rgb(247, 159, 128)];
                let w = (width - 24.0) / 3.0;
                for (row, templates) in schema::TEMPLATES.chunks(3).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (col, template) in templates.iter().enumerate() {
                            let i = row * 3 + col;
                            let (rect, r) = ui.allocate_exact_size(vec2(w, 84.0), Sense::click());
                            let hot = ui.ctx().animate_bool(r.id, r.hovered());
                            let rect = rect.shrink(if r.is_pointer_button_down_on() { 1.5 } else { 0.0 });
                            let paint = ui.painter();
                            let tone = tones[(row + col) % 3];
                            surface(paint, rect, 10.0, BACK.lerp_to_gamma(tone, hot * 0.10));
                            let c = rect.left_center() + vec2(36.0, 0.0);
                            paint.circle_filled(c, 22.0 + 2.0 * hot, BACK.lerp_to_gamma(tone, 0.13));
                            symbol(paint, c, icons.get(i).copied().unwrap_or('\u{e710}'), 21.0, tone);
                            let at = rect.min + vec2(72.0, 14.0);
                            paint.text(at, egui::Align2::LEFT_TOP, self.t(template.name), bold(16.0), TEXT);
                            let caption = paint.layout(self.t(template.help).into(), FontId::proportional(13.0), FAINT, w - 84.0);
                            paint.galley(at + vec2(0.0, 24.0), caption, FAINT);
                            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.start_from(template);
                            }
                        }
                    });
                    ui.add_space(2.0);
                }
                for own in [true, false] {
                    let list = if own { self.own.clone() } else { self.built_in.clone() };
                    ui.add_space(18.0);
                    ui.label(RichText::new(if own { self.t(("Your effects", "Kendi efektlerin")) } else { self.t(("Start from a built-in effect", "Hazır bir efektten başla")) }).font(bold(18.0)));
                    if list.is_empty() {
                        ui.label(faint(self.t(("Nothing here yet", "Burada henüz bir şey yok"))));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for effect in &list {
                            let clicked = self.card(ui, effect);
                            let mut copy = false;
                            if own {
                                clicked.context_menu(|ui| {
                                    if ui.button(self.t(("Make a copy", "Kopyasını oluştur"))).clicked() {
                                        copy = true;
                                        ui.close();
                                    }
                                    if ui.button(self.t(("Show the folder", "Klasörü göster"))).clicked() {
                                        self.requests.push(Request::ShowFolder(effect.dir.clone()));
                                        ui.close();
                                    }
                                });
                            }
                            if clicked.clicked() || copy {
                                self.open(&effect.dir, !own || copy);
                            }
                        }
                    });
                }
            });
        });
    }

    fn choice(&self, ui: &mut Ui, size: Vec2, name: &str, help: &str) -> bool {
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        ui.painter().rect_filled(rect, 6.0, if r.hovered() { RAISED } else { Color32::TRANSPARENT });
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 13.0))).layout(Layout::top_down(Align::Min)));
        inner.add(egui::Label::new(RichText::new(name).font(bold(15.0))).selectable(false));
        inner.add(egui::Label::new(faint(help)).selectable(false).wrap());
        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn card(&mut self, ui: &mut Ui, effect: &Effect) -> egui::Response {
        let (rect, r) = ui.allocate_exact_size(vec2(108.0, 206.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let picture = self.cards.entry(effect.dir.clone()).or_insert_with(|| {
            let image = effect.open_image("card.jpg").ok()?;
            let size = [image.width() as usize, image.height() as usize];
            Some(ui.ctx().load_texture(effect.dir.to_string_lossy(), egui::ColorImage::from_rgba_unmultiplied(size, &image), egui::TextureOptions::LINEAR))
        });
        let top = Rect::from_min_size(rect.min, vec2(108.0, 180.0));
        let paint = ui.painter();
        paint.rect_filled(top, 12.0, CARD);
        if let Some(t) = picture {
            paint.add(egui::epaint::RectShape::filled(top, 12.0, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        }
        if r.hovered() {
            paint.rect_stroke(top, 12.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
        }
        let name = if self.turkish { &effect.file.name.tr } else { &effect.file.name.en };
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(13.0), Color32::WHITE);
        job.wrap = egui::text::TextWrapping::truncate_at_width(104.0);
        let galley = paint.layout_job(job);
        paint.galley(pos2(rect.center().x - galley.size().x / 2.0, top.max.y + 5.0), galley, Color32::WHITE);
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    // ---- editing ----

    fn editing(&mut self, ui: &mut Ui) {
        Panel::top("bar").frame(panel(10)).resizable(false).show(ui, |ui| self.bar(ui));
        // Something in the bar may have closed the effect.
        if self.doc.is_none() {
            return;
        }
        Panel::left("layers").frame(panel(12)).resizable(true).default_size(224.0).size_range(196.0..=(ui.available_width() * 0.26).min(360.0)).show(ui, |ui| self.layer_list(ui));
        Panel::right("settings").frame(panel(12)).resizable(true).default_size(328.0).size_range(300.0..=(ui.available_width() - 410.0).clamp(300.0, 480.0)).show(ui, |ui| self.settings(ui));
        Panel::top("tools").frame(panel(6).fill(SHEET)).resizable(false).show(ui, |ui| self.tools(ui));
        Panel::bottom("try").frame(panel(10)).resizable(false).show(ui, |ui| self.try_it(ui));
        CentralPanel::default().frame(Frame::new().fill(SHEET)).show(ui, |ui| self.canvas(ui));
    }

    fn tools(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if tool(ui, '\u{e7c2}', self.t(("Move and resize · Esc", "Taşı ve boyutlandır · Esc")), self.tool == Tool::Move).clicked() {
                self.tool = Tool::Move;
            }
            let paint = self.layer_type() == Some("faceTexture");
            let brush = self.t(("Paint", "Boya"));
            ui.add_enabled_ui(paint, |ui| {
                if tool(ui, '\u{e790}', brush, self.tool == Tool::Brush).clicked() {
                    self.tab = Tab::Layer;
                    self.tool = Tool::Brush;
                }
            }).response.on_disabled_hover_text(self.t(("Select a face paint layer", "Yüz boyası katmanı seç")));
            let picking = matches!(self.tool, Tool::Pick { .. });
            let anchor = self.selected.filter(|_| self.layer_type() == Some("sprite"));
            let pick = self.t(("Pick a face point", "Yüzde nokta seç"));
            ui.add_enabled_ui(picking || anchor.is_some(), |ui| {
                if tool(ui, '\u{e707}', pick, picking).clicked() {
                    self.tool = if picking { Tool::Move } else if let Some(i) = anchor {
                        Tool::Pick { at: format!("/layers/{i}"), key: "at".into() }
                    } else { Tool::Move };
                }
            }).response.on_disabled_hover_text(self.t(("Choose a point in the inspector", "Ayarlardan bir nokta seç")));
            ui.separator();
            ui.label(faint(match self.tool {
                Tool::Move => self.t(("Move", "Taşı")),
                Tool::Brush => brush,
                Tool::Pick { .. } => pick,
            }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, '\u{e71e}', self.t(("Fit picture", "Görüntüyü sığdır")), false).clicked() {
                    self.zoom = 1.0;
                    self.pan = Vec2::ZERO;
                }
                ui.label(faint(format!("{:.0}%", self.zoom * 100.0)));
                if tool(ui, '\u{f0e2}', self.t(("Guides", "Çizgiler")), self.guides).clicked() {
                    self.guides = !self.guides;
                }
            });
        });
    }

    fn bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if tool(ui, '\u{e72b}', self.t(("All effects", "Tüm efektler")), false).clicked() {
                self.leave(Next::Start);
            }
            let Some(doc) = &self.doc else { return };
            let (undo, redo, dirty) = (doc.can_undo(), doc.can_redo(), doc.dirty);
            let name = [doc.name(self.turkish), doc.name(!self.turkish)].into_iter().find(|n| !n.is_empty()).unwrap_or(self.t(("New effect", "Yeni efekt"))).to_owned();
            ui.separator();
            for (back, enabled, glyph, hint) in [
                (true, undo, '\u{e7a7}', self.t(("Undo · Ctrl+Z", "Geri al · Ctrl+Z"))),
                (false, redo, '\u{e7a6}', self.t(("Redo · Ctrl+Y", "Yinele · Ctrl+Y"))),
            ] {
                if ui.add_enabled_ui(enabled, |ui| tool(ui, glyph, hint, false)).inner.clicked() {
                    self.undo(back);
                }
            }
            ui.add_space(12.0);
            if dirty {
                ui.label(RichText::new("●").color(ACCENT)).on_hover_text(self.t(("Unsaved changes", "Kaydedilmemiş değişiklikler")));
            }
            let width = (ui.available_width() * 0.48).min(480.0);
            ui.add_sized(vec2(width, 32.0), egui::Label::new(RichText::new(&name).font(bold(16.0))).truncate().halign(Align::Min)).on_hover_text(name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new(RichText::new(self.t(("Save", "Kaydet"))).font(bold(14.0)).color(SHEET)).min_size(vec2(90.0, 32.0)).fill(ACCENT)).on_hover_text("Ctrl+S").clicked() {
                    self.save();
                }
                if tool(ui, '\u{e72d}', self.t(("Save and export a package", "Kaydet ve paket olarak dışa aktar")), false).clicked()
                    && let Some(folder) = self.save()
                {
                    let id = folder.file_name().and_then(|n| n.to_str()).unwrap_or("effect");
                    self.requests.push(Request::Files(Purpose::Export(format!("{id}.{}", crate::files::PACKAGE))));
                }
                if let Some(problem) = &self.problem {
                    ui.add(egui::Label::new(RichText::new(problem).size(12.5).color(BAD)).truncate()).on_hover_text(problem);
                }
            });
        });
    }

    fn layer_name(&self, layer: &Value) -> (String, String) {
        let kind = schema::kind(layer);
        let name = kind.map_or_else(|| layer["type"].as_str().unwrap_or("?").to_owned(), |k| self.t(k.name).to_owned());
        let detail = match layer["type"].as_str() {
            Some("warp") => format!("{} {}", layer["points"].as_array().map_or(0, Vec::len), self.t(("points", "nokta"))),
            Some("faceParts") => format!("{} {}", layer["parts"].as_array().map_or(0, Vec::len) + layer["erase"].as_array().map_or(0, Vec::len), self.t(("parts", "parça"))),
            _ => ["texture", "image", "look"].iter().find_map(|k| layer.get(*k)?.as_str()).unwrap_or_default().to_owned(),
        };
        (name, detail)
    }

    fn layer_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t(("Layers", "Katmanlar"))).font(bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button(self.t(("+ Add", "+ Ekle")), |ui| {
                    ui.set_min_width(300.0);
                    ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                        for kind in schema::LAYERS {
                            if self.choice(ui, vec2(290.0, if self.t(kind.help).is_empty() { 44.0 } else { 74.0 }), self.t(kind.name), self.t(kind.help)) {
                                self.add_layer(kind.id);
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        ui.label(faint(self.t(("Applied from top to bottom. Drag to reorder.", "Yukarıdan aşağıya uygulanır. Sırayı sürükleyerek değiştir."))));
        ui.add_space(4.0);
        let layers = self.doc.as_ref().map_or_else(Vec::new, |d| d.layers().to_vec());
        let mut moved = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, layer) in layers.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, 50.0), Sense::click_and_drag());
                let on = self.selected == Some(i);
                let off = hidden(layer);
                let paint = ui.painter().clone();
                let selected = ui.ctx().animate_bool(r.id.with("layer"), on);
                let fill = BACK.lerp_to_gamma(if r.hovered() { RAISED } else { CARD }, selected.max(if r.hovered() { 0.6 } else { 0.0 }));
                paint.rect_filled(rect, 5.0, fill);
                if on {
                    paint.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 7.0), vec2(3.0, 36.0)), 2.0, ACCENT);
                }
                symbol(&paint, rect.left_center() + vec2(21.0, 0.0), layer_icon(layer["type"].as_str().unwrap_or("")), 17.0, if on { ACCENT } else { FAINT });
                let (name, detail) = self.layer_name(layer);
                let color = if off { FAINT } else { Color32::WHITE };
                let line = |text: &str, y, font, ink| {
                    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, ink);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 77.0);
                    let galley = paint.layout_job(job);
                    let clipped = galley.elided;
                    paint.galley(rect.min + vec2(38.0, y), galley, ink);
                    clipped
                };
                let clipped = line(&name, 7.0, bold(13.5), color);
                let (detail, color) = if self.bad.contains(&i) { (self.t(("Mistake in the settings", "Ayarlarda hata var")).to_owned(), BAD) } else if !complete(layer) { (self.t(("Choose a picture", "Bir resim seç")).to_owned(), WARN) } else { (detail, FAINT) };
                if line(&detail, 26.0, FontId::proportional(12.5), color) || clipped {
                    r.clone().on_hover_text(format!("{name}\n{detail}"));
                }
                // The eye shows or hides a layer while working; it changes nothing in the effect.
                let eye = Rect::from_center_size(rect.right_center() - vec2(22.0, 0.0), Vec2::splat(28.0));
                let e = ui.interact(eye, ui.scope_id().with(("eye", i)), Sense::click()).on_hover_text(self.t(("Hide while editing. A saved effect always has all layers", "Düzenlerken gizle. Kaydedilen efektte bütün katmanlar bulunur")));
                let c = eye.center();
                let ink = if off { FAINT } else { Color32::WHITE };
                symbol(&paint, c, '\u{e890}', 16.0, if e.hovered() { ACCENT } else { ink });
                if off {
                    paint.line_segment([c + vec2(-8.0, 7.0), c + vec2(8.0, -7.0)], Stroke::new(1.6, ink));
                }
                if e.clicked() && let Some(doc) = &mut self.doc && let Some(map) = doc.layers_mut()[i].as_object_mut() {
                    if off { map.remove("_hidden"); } else { map.insert("_hidden".into(), json!(true)); }
                }
                if r.clicked() || r.drag_started() {
                    if self.selected != Some(i) {
                        self.tool = Tool::Move;
                    }
                    self.selected = Some(i);
                    self.tab = Tab::Layer;
                }
                r.dnd_set_drag_payload(i);
                if let Some(from) = r.dnd_hover_payload::<usize>() && *from != i {
                    let y = if *from < i { rect.max.y + 3.0 } else { rect.min.y - 3.0 };
                    paint.hline(rect.x_range(), y, Stroke::new(3.0, ACCENT));
                }
                if let Some(from) = r.dnd_release_payload::<usize>() {
                    moved = Some((*from, i));
                }
                r.context_menu(|ui| {
                    if ui.button(self.t(("Duplicate (Ctrl+D)", "Çoğalt (Ctrl+D)"))).clicked() {
                        self.copy_layer(i);
                        ui.close();
                    }
                    if i > 0 && ui.button(self.t(("Move up", "Yukarı taşı"))).clicked() {
                        moved = Some((i, i - 1));
                        ui.close();
                    }
                    if i + 1 < layers.len() && ui.button(self.t(("Move down", "Aşağı taşı"))).clicked() {
                        moved = Some((i, i + 1));
                        ui.close();
                    }
                    if ui.button(self.t(("Delete (Del)", "Sil (Del)"))).clicked() {
                        self.remove_layer(i);
                        ui.close();
                    }
                });
            }
            if layers.is_empty() {
                ui.label(faint(self.t(("No layers yet. Press + Add.", "Henüz katman yok. + Ekle düğmesine bas."))));
            }
        });
        if let Some((from, to)) = moved {
            self.move_layer(from, to);
        }
    }

    // ---- right side ----

    fn settings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (tab, text) in [(Tab::Layer, ("Layer", "Katman")), (Tab::About, ("Effect", "Efekt")), (Tab::Json, ("JSON", "JSON"))] {
                let (rect, r) = ui.allocate_exact_size(vec2((ui.max_rect().width() - 12.0) / 3.0, 32.0), Sense::click());
                let on = self.tab == tab;
                let t = ui.ctx().animate_bool(r.id.with("tab"), on);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, self.t(text), bold(14.0), if on || r.hovered() { TEXT } else { FAINT });
                if t > 0.0 {
                    ui.painter().rect_filled(Rect::from_center_size(rect.center_bottom(), vec2(rect.width() * t, 2.0)), 1.0, ACCENT);
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(4.0);
        // Taken out while its parts are edited, and put back after.
        let Some(mut doc) = self.doc.take() else { return };
        let mut value = std::mem::take(&mut doc.value);
        self.doc = Some(doc);
        ScrollArea::vertical().id_salt((self.selected, self.tab as u8)).auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            match self.tab {
                Tab::Layer => self.layer_settings(ui, &mut value),
                Tab::About => self.about(ui, &mut value),
                Tab::Json => {
                    ui.label(faint(self.t(("The effect as it is saved. Changes count as soon as they are valid.", "Efektin kaydedilen hâli. Değişiklikler geçerli olunca hemen uygulanır."))));
                    let mut plain = crate::doc::clean(&value);
                    if self.raw(ui, "file", &mut plain, 32) && plain.is_object() {
                        plain["_card"] = value["_card"].take();
                        value = plain;
                    }
                }
            }
        });
        if let Some(doc) = &mut self.doc {
            doc.value = value;
        }
        let count = self.doc.as_ref().map_or(0, |d| d.layers().len());
        self.selected = self.selected.filter(|i| *i < count);
    }

    fn layer_settings(&mut self, ui: &mut Ui, value: &mut Value) {
        let Some((i, layer)) = self.selected.and_then(|i| Some((i, value.get_mut("layers")?.get_mut(i)?))) else {
            ui.label(faint(self.t(("Choose a layer on the left", "Soldan bir katman seç"))));
            return;
        };
        let at = format!("/layers/{i}");
        let Some(kind) = schema::kind(layer) else {
            ui.label(faint(self.t(("This editor does not know this kind of layer. You can still edit its text.", "Editör bu katman türünü tanımıyor. Yine de metnini düzenleyebilirsin."))));
            self.raw(ui, &at, layer, 16);
            return;
        };
        ui.label(RichText::new(self.t(kind.name)).font(bold(17.0)));
        if !self.t(kind.help).is_empty() {
            ui.label(faint(self.t(kind.help)));
        }
        if kind.id == "faceTexture" {
            self.brush_settings(ui);
        }
        self.fields(ui, layer, kind.fields, &at);
        if kind.id == "sprite" && layer["frames"].as_u64().unwrap_or(1) <= 1 {
            ui.add_space(6.0);
            ui.label(faint(self.t(("Tip: choose a GIF, or several pictures at once, to make an animation.", "İpucu: animasyon yapmak için bir GIF veya aynı anda birkaç resim seç."))));
        }
    }

    fn fields(&mut self, ui: &mut Ui, object: &mut Value, fields: &'static [Field], at: &str) {
        let mut previous = None;
        for field in fields.iter().filter(|f| !f.extra) {
            let section = match field.key {
                "texture" | "image" => ("Source", "Kaynak"),
                "at" | "offset" | "width" | "points" | "parts" | "erase" => ("Placement", "Yerleşim"),
                "sway" | "trigger" | "follow" => ("Motion", "Hareket"),
                _ => ("Appearance", "Görünüm"),
            };
            if at.matches('/').count() == 2 && previous != Some(section) {
                ui.add_space(7.0);
                ui.separator();
                ui.label(RichText::new(self.t(section)).font(bold(13.0)).color(ACCENT));
                previous = Some(section);
            }
            self.field(ui, object, field, at);
        }
        if fields.iter().any(|f| f.extra) {
            ui.add_space(4.0);
            let used = fields.iter().any(|f| f.extra && object.get(f.key).is_some());
            egui::CollapsingHeader::new(self.t(("More", "Daha fazla"))).id_salt((at, "more")).default_open(used).show(ui, |ui| {
                for field in fields.iter().filter(|f| f.extra) {
                    self.field(ui, object, field, at);
                }
            });
        }
        // Settings of a newer program version stay editable.
        let unknown: Vec<String> = object.as_object().map_or_else(Vec::new, |m| m.keys().filter(|k| *k != "type" && !k.starts_with('_') && !fields.iter().any(|f| f.key == *k)).cloned().collect());
        for key in unknown {
            title(ui, &key);
            self.raw(ui, &format!("{at}/{key}"), &mut object[&key], 2);
        }
    }

    fn field(&mut self, ui: &mut Ui, object: &mut Value, field: &'static Field, at: &str) {
        let now = object.get(field.key).cloned().unwrap_or_else(|| field.default_value());
        let mut new = None;
        ui.push_id((at, field.key), |ui| {
            if field.kind != Kind::Flag {
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    let r = ui.label(RichText::new(self.t(field.name)).size(13.5));
                    if !self.t(field.help).is_empty() {
                        r.on_hover_text(self.t(field.help));
                    }
                    let changed = !field.required() && object.get(field.key).is_some() && !matches!(field.kind, Kind::List(..));
                    if changed {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(Button::new(faint(self.t(("reset", "sıfırla")))).frame(false).min_size(Vec2::ZERO)).clicked() {
                                new = Some(field.default_value());
                            }
                        });
                    }
                });
            }
            match field.kind {
                Kind::Number(low, high) => {
                    let mut v = now.as_f64().unwrap_or(0.0);
                    ui.spacing_mut().slider_width = (ui.available_width() - 78.0).max(80.0);
                    // Wider than suggested when somebody typed or dragged beyond.
                    if ui.add(Slider::new(&mut v, low.min(now.as_f64().unwrap_or(low))..=high.max(now.as_f64().unwrap_or(high))).clamping(egui::SliderClamping::Never).max_decimals(3)).changed() {
                        new = Some(number(v));
                    }
                }
                Kind::Whole(low, high) => {
                    let mut v = now.as_u64().unwrap_or(0) as u32;
                    let empty = now.is_null();
                    let shown = DragValue::new(&mut v).range(if empty { 0 } else { low }..=high);
                    let shown = if empty { shown.custom_formatter(|n, _| if n == 0.0 { "–".into() } else { format!("{n:.0}") }) } else { shown };
                    if ui.add(shown).changed() && v >= low {
                        new = Some(json!(v));
                    }
                }
                Kind::Flag => {
                    let mut v = now.as_bool().unwrap_or(false);
                    ui.add_space(5.0);
                    let r = ui.checkbox(&mut v, self.t(field.name));
                    if r.changed() {
                        new = Some(json!(v));
                    }
                    if !self.t(field.help).is_empty() {
                        r.on_hover_text(self.t(field.help));
                    }
                }
                Kind::Color => {
                    let list = now.as_array();
                    let mut rgb: [u8; 3] = std::array::from_fn(|i| list.and_then(|l| l.get(i)).and_then(Value::as_f64).map_or(128, |v| (v * 255.0).round().clamp(0.0, 255.0) as u8));
                    let before = rgb;
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(&mut rgb);
                        if now.is_null() {
                            ui.label(faint(self.t(("not used", "kullanılmıyor"))));
                        }
                    });
                    if rgb != before {
                        new = Some(Value::Array(rgb.iter().map(|c| number(f64::from(*c) / 255.0)).collect()));
                    }
                }
                Kind::Image => new = self.picture_field(ui, &now, field, at).or(new.take()),
                Kind::Choice(list) => {
                    let name = |id: &str| list.iter().find(|c| c.0 == id).map_or_else(|| id.to_owned(), |c| self.t(c.1).to_owned());
                    ComboBox::from_id_salt("choice").width(ui.available_width() - 8.0).selected_text(name(now.as_str().unwrap_or_default())).show_ui(ui, |ui| {
                        for (id, text) in list {
                            if ui.selectable_label(now == **id, self.t(*text)).clicked() {
                                new = Some(json!(id));
                            }
                        }
                    });
                }
                Kind::Anchor => new = self.anchor_field(ui, &now, field, at).or(new.take()),
                Kind::Numbers(names, low, high) => {
                    let list = now.as_array();
                    let mut v: Vec<f64> = (0..names.len()).map(|i| list.and_then(|l| l.get(i)).and_then(Value::as_f64).unwrap_or(0.0)).collect();
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        for (v, name) in v.iter_mut().zip(names) {
                            changed |= ui.add(DragValue::new(v).speed((high - low) / 400.0).max_decimals(3).prefix(format!("{} ", self.side(*name)))).changed();
                        }
                    });
                    if changed {
                        new = Some(Value::Array(v.into_iter().map(number).collect()));
                    }
                }
                Kind::Optional(names, low, high, start) => {
                    let mut on = !now.is_null();
                    ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut on, self.t(("Use", "Kullan"))).changed() {
                            new = Some(if on { serde_json::from_str(start).expect("checked by a test") } else { Value::Null });
                        } else if on {
                            let mut v: Vec<f64> = (0..names.len()).map(|i| now[i].as_f64().unwrap_or(0.0)).collect();
                            let mut changed = false;
                            for (v, name) in v.iter_mut().zip(names) {
                                changed |= ui.add(DragValue::new(v).speed((high - low) / 400.0).max_decimals(3).prefix(format!("{} ", self.t(*name)))).changed();
                            }
                            if changed {
                                new = Some(Value::Array(v.into_iter().map(number).collect()));
                            }
                        }
                    });
                }
                Kind::Stretch => {
                    let mut on = !now.is_null();
                    ui.horizontal_wrapped(|ui| {
                        if ui.checkbox(&mut on, self.t(("Between points", "Şu noktalar arası"))).changed() {
                            new = Some(if on { json!([13, 14]) } else { Value::Null });
                        }
                        if on {
                            let mut v: [u32; 2] = std::array::from_fn(|i| now[i].as_u64().unwrap_or([13, 14][i]) as u32);
                            let mut changed = false;
                            for v in &mut v {
                                changed |= ui.add(DragValue::new(v).range(0..=477)).changed();
                            }
                            if changed {
                                new = Some(json!(v));
                            }
                        }
                    });
                }
                Kind::Trigger | Kind::Follow => new = self.expression_field(ui, &now, field.kind == Kind::Follow).or(new.take()),
                Kind::List(fields, name) => {
                    let mut list = now.as_array().cloned().unwrap_or_default();
                    let mut remove = None;
                    for (i, item) in list.iter_mut().enumerate() {
                        let place = item.get("at").map_or_else(String::new, |a| self.place(a));
                        let head = format!("{} {} · {place}", self.t(name), i + 1);
                        egui::CollapsingHeader::new(head).id_salt(i).default_open(i == 0).show(ui, |ui| {
                            self.fields(ui, item, fields, &format!("{at}/{}/{i}", field.key));
                            if ui.button(self.t(("Delete", "Sil"))).clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        list.remove(i);
                        self.tool = Tool::Move;
                    }
                    if ui.button(format!("+ {}", self.t(name))).clicked() {
                        list.push(schema::new_item(fields));
                    }
                    if Value::Array(list.clone()) != now {
                        new = Some(Value::Array(list));
                    }
                }
            }
        });
        if let Some(new) = new {
            put(object, field, new);
        }
    }

    fn thumb(&mut self, ui: &Ui, name: &str) -> Option<TextureHandle> {
        if !self.thumbs.contains_key(name) {
            let image = effect::open_image(&self.doc.as_ref()?.work.join(name)).ok()?;
            let small = image::imageops::thumbnail(&image, (image.width() * 96 / image.width().max(image.height())).max(1), (image.height() * 96 / image.width().max(image.height())).max(1));
            let size = [small.width() as usize, small.height() as usize];
            self.thumbs.insert(name.to_owned(), ui.ctx().load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, &small), egui::TextureOptions::LINEAR));
        }
        self.thumbs.get(name).cloned()
    }

    fn picture_field(&mut self, ui: &mut Ui, now: &Value, field: &Field, at: &str) -> Option<Value> {
        let name = now.as_str().unwrap_or_default().to_owned();
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
            ui.painter().rect_filled(rect, 8.0, CARD);
            if !name.is_empty() && let Some(t) = self.thumb(ui, &name) {
                let size = t.resolution_vec2() * (50.0 / t.resolution_vec2().max_elem());
                ui.painter().image(t.id(), Rect::from_center_size(rect.center(), size), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            ui.vertical(|ui| {
                if ui.button(self.t(("Choose a picture…", "Resim seç…"))).clicked() {
                    self.requests.push(Request::Files(Purpose::Picture { at: at.to_owned(), key: field.key.to_owned() }));
                }
                ui.add(egui::Label::new(faint(if name.is_empty() { self.t(("none yet; you can drop a file here", "henüz yok; dosya da bırakabilirsin")).to_owned() } else { name })).truncate());
            });
        });
        None
    }

    /// A place on the face in words.
    fn place(&self, value: &Value) -> String {
        let text = value.to_string();
        schema::PLACES.iter().find(|p| p.0 == text).map_or_else(|| if value.is_null() { "–".into() } else if text.len() > 16 { format!("{}…", text.chars().take(14).collect::<String>()) } else { text }, |p| self.side(p.1).to_owned())
    }

    /// Names left and right as they appear on screen, which a mirrored view swaps.
    fn side(&self, text: Text) -> &'static str {
        const SWAP: [(Text, Text); 6] = [
            (("Left eye", "Soldaki göz"), ("Right eye", "Sağdaki göz")),
            (("Left brow", "Soldaki kaş"), ("Right brow", "Sağdaki kaş")),
            (("Left cheek", "Soldaki yanak"), ("Right cheek", "Sağdaki yanak")),
            (("Left side of the face", "Yüzün solu"), ("Right side of the face", "Yüzün sağı")),
            (("right", "sağ"), ("left", "sol")),
            (("Head left/right", "Kafa sol/sağ"), ("Head right/left", "Kafa sağ/sol")),
        ];
        let other = SWAP.iter().find_map(|(a, b)| if *a == text { Some(*b) } else if *b == text { Some(*a) } else { None });
        self.t(if self.mirrored() { other.unwrap_or(text) } else { text })
    }

    fn anchor_field(&mut self, ui: &mut Ui, now: &Value, field: &Field, at: &str) -> Option<Value> {
        let mut new = None;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("place").width(ui.available_width() - 52.0).truncate().height(420.0).selected_text(self.place(now)).show_ui(ui, |ui| {
                for (id, name) in schema::PLACES {
                    let value: Value = serde_json::from_str(id).expect("checked by a test");
                    if ui.selectable_label(*now == value, self.side(*name)).clicked() {
                        new = Some(value);
                    }
                }
            });
            let mine = Tool::Pick { at: at.to_owned(), key: field.key.to_owned() };
            let on = self.tool == mine;
            if tool(ui, '\u{e707}', self.t(("Pick on the face", "Yüzde seç")), on).clicked() {
                self.tool = if on { Tool::Move } else { mine };
            }
        });
        new
    }

    fn expression_name(&self, id: &str) -> String {
        if id == schema::HEAD_YAW {
            return self.t(("Turn of the head", "Kafanın dönüşü")).into();
        }
        schema::EXPRESSIONS.iter().find(|e| e.0 == id).map_or_else(|| id.to_owned(), |e| self.t(e.1).to_owned())
    }

    fn expression_field(&mut self, ui: &mut Ui, now: &Value, follow: bool) -> Option<Value> {
        let mut new = None;
        let id = now["expression"].as_str().unwrap_or_default().to_owned();
        let none = if follow { ("Time", "Zaman") } else { ("Always shown", "Hep görünür") };
        let make = |id: &str| if !follow { json!({"expression": id, "above": 0.3}) } else if id == schema::HEAD_YAW { json!({"expression": id, "from": -45, "to": 45}) } else { json!({"expression": id, "from": 0.1, "to": 0.5}) };
        ComboBox::from_id_salt("expression").width(ui.available_width() - 8.0).height(420.0).selected_text(if id.is_empty() { self.t(none).to_owned() } else { self.expression_name(&id) }).show_ui(ui, |ui| {
            if ui.selectable_label(id.is_empty(), self.t(none)).clicked() {
                new = Some(Value::Null);
            }
            let known = schema::EXPRESSIONS.iter().map(|e| e.0);
            let rest = EXPRESSIONS.iter().copied().skip(1).filter(|e| !schema::EXPRESSIONS.iter().any(|k| k.0 == *e));
            for e in follow.then_some(schema::HEAD_YAW).into_iter().chain(known).chain(rest) {
                if ui.selectable_label(id == e, self.expression_name(e)).clicked() {
                    new = Some(make(e));
                }
            }
        });
        if !id.is_empty() && new.is_none() {
            let head = id == schema::HEAD_YAW;
            let range = if head { -90.0..=90.0 } else { 0.0..=1.0 };
            let parts: &[(&str, Text)] = if follow { &[("from", ("First frame at", "İlk kare")), ("to", ("Last frame at", "Son kare"))] } else { &[("above", ("Stronger than", "Bundan güçlüyse"))] };
            ui.horizontal(|ui| {
                for (key, name) in parts {
                    let mut v = now[*key].as_f64().unwrap_or(0.0);
                    if ui.add(DragValue::new(&mut v).speed(if head { 0.5 } else { 0.005 }).range(range.clone()).max_decimals(2).prefix(format!("{} ", self.t(*name)))).changed() {
                        let mut changed = now.clone();
                        changed[*key] = number(v);
                        new = Some(changed);
                    }
                }
            });
        }
        new
    }

    fn brush_settings(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        let on = self.tool == Tool::Brush;
        Frame::new().fill(CARD).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.visuals_mut().widgets.inactive.weak_bg_fill = RAISED;
            if ui.add(Button::new(RichText::new(self.t(("Paint on the face", "Yüzü boya"))).font(bold(14.0))).fill(if on { Color32::from_rgb(102, 80, 37) } else { RAISED }).min_size(vec2(ui.available_width(), 34.0))).clicked() {
                self.tool = if on { Tool::Move } else { Tool::Brush };
            }
            if !on {
                return;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let mut rgb = self.brush.color.map(|c| (c * 255.0).round() as u8);
                ui.color_edit_button_srgb(&mut rgb);
                self.brush.color = rgb.map(|c| f32::from(c) / 255.0);
                for color in [[230, 38, 51], [255, 150, 40], [255, 220, 60], [70, 190, 90], [60, 140, 255], [170, 90, 230], [255, 255, 255], [20, 20, 24]] {
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                    ui.painter().circle_filled(rect.center(), 9.0, Color32::from_rgb(color[0], color[1], color[2]));
                    if rgb == color {
                        ui.painter().circle_stroke(rect.center(), 10.5, Stroke::new(1.5, Color32::WHITE));
                    }
                    if r.clicked() {
                        self.brush.color = color.map(|c| f32::from(c) / 255.0);
                        self.brush.erase = false;
                    }
                }
            });
            ui.spacing_mut().slider_width = 104.0;
            let (size, sharp, strong) = (self.t(("Size", "Boyut")), self.t(("Sharpness", "Keskinlik")), self.t(("Strength", "Güç")));
            ui.add(Slider::new(&mut self.brush.size, 0.005..=0.4).logarithmic(true).max_decimals(3).text(size));
            ui.add(Slider::new(&mut self.brush.hard, 0.0..=1.0).max_decimals(2).text(sharp));
            ui.add(Slider::new(&mut self.brush.opacity, 0.02..=1.0).max_decimals(2).text(strong));
            ui.horizontal(|ui| {
                let (erase, both) = (self.t(("Eraser", "Silgi")), self.t(("Both halves", "İki yarı birden")));
                ui.checkbox(&mut self.brush.erase, erase);
                ui.checkbox(&mut self.brush.mirror, both);
            });
            ui.horizontal(|ui| {
                if ui.button(self.t(("Clear all", "Hepsini sil"))).clicked() {
                    // The layer is lent to the panel right now, so this waits until it is back.
                    self.texts.insert("wipe".into(), (String::new(), Value::Null));
                }
                if ui.button(self.t(("Save a template…", "Şablon kaydet…"))).on_hover_text(self.t(("The outline of the face as a picture, for drawing in another program", "Başka programda çizmek için yüzün çizgili resmi"))).clicked() {
                    self.requests.push(Request::Files(Purpose::Template("goofcam-face.png".into())));
                }
            });
        });
    }

    /// Text of one value. True once it was changed to something valid.
    fn raw(&mut self, ui: &mut Ui, id: &str, value: &mut Value, rows: usize) -> bool {
        let entry = self.texts.entry(id.to_owned()).or_insert_with(|| (String::new(), Value::Null));
        // Follows changes made elsewhere, but never while the text is half finished.
        if entry.0.is_empty() || (entry.1 != *value && serde_json::from_str::<Value>(&entry.0).is_ok_and(|v| v == entry.1)) {
            *entry = (serde_json::to_string_pretty(value).unwrap_or_default(), value.clone());
        }
        ui.add(TextEdit::multiline(&mut entry.0).code_editor().desired_rows(rows).desired_width(f32::INFINITY));
        match serde_json::from_str::<Value>(&entry.0) {
            Ok(new) if new != entry.1 => {
                entry.1 = new.clone();
                *value = new;
                true
            }
            Ok(_) => false,
            Err(e) => {
                ui.label(RichText::new(e.to_string()).size(12.5).color(BAD));
                false
            }
        }
    }

    fn about(&mut self, ui: &mut Ui, value: &mut Value) {
        for (key, name) in [("tr", ("Turkish name", "Türkçe ad")), ("en", ("English name", "İngilizce ad"))] {
            title(ui, self.t(name));
            let mut text = value["name"][key].as_str().unwrap_or_default().to_owned();
            if ui.add(TextEdit::singleline(&mut text).desired_width(f32::INFINITY).char_limit(40)).changed() {
                value["name"][key] = json!(text);
            }
        }
        ui.label(faint(self.t(("One is enough; the other is filled in.", "Biri yeterli, diğeri kendiliğinden dolar."))));
        title(ui, self.t(("Your name", "Adın")));
        let mut author = value["author"].as_str().unwrap_or_default().to_owned();
        if ui.add(TextEdit::singleline(&mut author).desired_width(f32::INFINITY).char_limit(40)).changed() {
            value["author"] = json!(author);
        }
        ui.label(faint(self.t(("Shown under the effect. Others see it too if you share the effect.", "Efektin altında yazar. Paylaşırsan başkaları da görür."))));
        title(ui, self.t(("Category", "Kategori")));
        let now = value["category"].as_str().unwrap_or_default().to_owned();
        let shown = schema::CATEGORIES.iter().find(|c| c.0 == now).map_or("–", |c| self.t(c.1));
        ComboBox::from_id_salt("category").width(ui.available_width() - 8.0).selected_text(shown).show_ui(ui, |ui| {
            for (id, name) in schema::CATEGORIES {
                if ui.selectable_label(now == *id, self.t(*name)).clicked() {
                    value["category"] = json!(id);
                }
            }
        });
        title(ui, self.t(("Picture in the list", "Listedeki resim")));
        let mut card = value["_card"].as_bool().unwrap_or(false);
        if ui.checkbox(&mut card, self.t(("Draw it anew on every save", "Her kaydedişte yeniden çiz"))).changed() {
            value["_card"] = json!(card);
        }
        ui.label(faint(self.t(("Shows the effect on a made-up person, never on you.", "Efekti uydurma bir kişide gösterir, asla senin yüzünde değil."))));
    }

    // ---- below the preview ----

    fn try_it(&mut self, ui: &mut Ui) {
        if self.texts.remove("wipe").is_some() {
            self.wipe();
        }
        let mut camera_link = None;
        let inset = ((ui.available_width() - 560.0) * 0.5).max(0.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(inset);
            let play = if self.playing { ("Freeze", "Dondur") } else { ("Go on", "Devam et") };
            if tool(ui, if self.playing { '\u{e769}' } else { '\u{e768}' }, &format!("{} · {}", self.t(play), self.t(("Space", "Boşluk"))), !self.playing).clicked() {
                self.playing = !self.playing;
            }
            if tool(ui, '\u{e72c}', self.t(("Restart", "Baştan")), false).clicked() {
                self.time = 0.0;
                self.renderer.studio_restart();
                self.stale = true;
            }
            let hint = self.t(("Hold to see the original", "Orijinali görmek için basılı tut"));
            let mut compare = tool(ui, '\u{e890}', hint, self.compare).is_pointer_button_down_on();
            if ui.available_width() >= 345.0 {
                compare |= ui.add(egui::Label::new(faint(self.t(("Compare", "Karşılaştır")))).sense(Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).is_pointer_button_down_on();
            }
            if compare != self.compare {
                (self.compare, self.stale) = (compare, true);
            }
            ui.separator();
            let now = match &self.source {
                Source::Person(..) | Source::Pair => self.t(("Sample photo", "Örnek fotoğraf")).into(),
                Source::Photo(p) => p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                Source::Camera => self.cameras.iter().find(|c| Some(&c.link) == self.camera.as_ref()).map_or_else(|| self.t(("No camera", "Kamera yok")).into(), |c| c.name.clone()),
            };
            let list = ComboBox::from_id_salt("source").width((ui.available_width() - 46.0).clamp(120.0, 240.0)).height(420.0).truncate().selected_text(now).show_ui(ui, |ui| {
                for camera in &self.cameras {
                    if ui.selectable_label(self.source == Source::Camera && self.camera.as_ref() == Some(&camera.link), &camera.name).clicked() {
                        camera_link = Some(camera.link.clone());
                    }
                }
                if ui.selectable_label(matches!(self.source, Source::Photo(_)), self.t(("Your photo…", "Kendi fotoğrafın…"))).clicked() {
                    self.requests.push(Request::Files(Purpose::Photo));
                }
            });
            if list.response.clicked() {
                self.cameras = crate::source::cameras();
            }
            if self.source == Source::Camera {
                let mirror = self.t(("Mirror", "Aynala"));
                if tool(ui, '\u{e89e}', mirror, self.mirror).clicked() {
                    self.mirror = !self.mirror;
                }
            }
        });
        if camera_link.is_some() {
            self.use_camera(camera_link);
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(inset);
            let before = self.pose.clone();
            ui.spacing_mut().slider_width = if ui.available_width() < 510.0 { 74.0 } else { 110.0 };
            let (side, up) = (self.side(("Head left/right", "Kafa sol/sağ")), self.t(("Up/down", "Yukarı/aşağı")));
            ui.add(Slider::new(&mut self.pose.yaw, -45.0..=45.0).max_decimals(0).suffix("°").text(side));
            ui.add(Slider::new(&mut self.pose.pitch, -25.0..=25.0).max_decimals(0).suffix("°").text(up));
            // One slider for each expression that this effect reacts to.
            let text = self.doc.as_ref().map_or_else(Vec::new, |d| d.layers().iter().flat_map(|l| ["trigger", "follow", "alternate"].map(|k| l[k]["expression"].as_str().map(str::to_owned))).flatten().collect());
            let mut used: Vec<usize> = text.iter().filter_map(|e: &String| expression_index(e)).collect();
            used.sort_unstable();
            used.dedup();
            self.pose.expressions.retain(|(i, _)| used.contains(i));
            for i in used.into_iter().take(3) {
                let real = self.tracked.first().map_or(0.0, |f| f.expressions[i]);
                let mut v = self.pose.expressions.iter().find(|e| e.0 == i).map_or(real, |e| e.1);
                if ui.add(Slider::new(&mut v, 0.0..=1.0).max_decimals(2).text(self.expression_name(EXPRESSIONS[i]))).changed() {
                    self.pose.expressions.retain(|e| e.0 != i);
                    self.pose.expressions.push((i, v));
                }
            }
            if self.pose != Default::default() && ui.button(self.t(("Reset", "Sıfırla"))).clicked() {
                self.pose = Default::default();
            }
            self.stale |= self.pose != before;
        });
    }

    // ---- over everything ----

    fn question(&mut self, ui: &mut Ui) {
        let Some(next) = self.asking.clone() else { return };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(self.t(("Save your changes?", "Değişiklikler kaydedilsin mi?"))).font(bold(18.0)));
            ui.label(self.t(("Without saving they are lost.", "Kaydetmezsen kaybolurlar.")));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(Button::new(RichText::new(self.t(("Save", "Kaydet"))).color(SHEET)).fill(ACCENT)).clicked() {
                    answer = Some(0);
                }
                if ui.button(self.t(("Do not save", "Kaydetme"))).clicked() {
                    answer = Some(1);
                }
                if ui.button(self.t(("Go back", "Vazgeç"))).clicked() {
                    answer = Some(2);
                }
            });
        });
        match answer {
            Some(0) => {
                self.asking = None;
                if self.save().is_some() {
                    self.go(next);
                }
            }
            Some(1) => self.go(next),
            Some(_) => self.asking = None,
            None if modal.should_close() => self.asking = None,
            None => {}
        }
    }

    fn toast(&mut self, ui: &mut Ui) {
        let Some(notice) = &self.notice else { return };
        let left = (if notice.bad { 9.0 } else { 4.0 }) - notice.since.elapsed().as_secs_f32();
        if left <= 0.0 {
            self.notice = None;
            return;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(left));
        let area = ui.ctx().content_rect();
        let paint = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("toast")));
        let galley = paint.layout(notice.text.clone(), FontId::proportional(14.5), Color32::WHITE, (area.width() - 120.0).min(760.0));
        let rect = Rect::from_center_size(pos2(area.center().x, area.min.y + 78.0 + galley.size().y / 2.0), galley.size() + vec2(48.0, 24.0));
        paint.rect_filled(rect, 14.0, Color32::from_rgba_unmultiplied(28, 30, 37, 245));
        paint.rect_stroke(rect, 14.0, Stroke::new(1.5, if notice.bad { BAD } else { GOOD }), egui::StrokeKind::Inside);
        paint.galley(rect.min + vec2(24.0, 12.0), galley, Color32::WHITE);
    }
}
