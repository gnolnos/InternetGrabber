// The main window: menus, toolbar, category tree, download list, status line.

use crate::app::{open_path, show_in_folder, t_queue, App, Filter};
use crate::dialogs::{self, Kind};
use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::model::*;
use crate::widgets::{apply_theme, line, pal};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Frame, Key, Margin, Modifiers, Panel, Rect, Sense, Stroke, Ui,
};
use std::collections::BTreeSet;

const ROW: f32 = 24.0;
const HEAD: f32 = 26.0;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        self.close();
    }
}

impl App {
    /// One drawing of the whole window.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.tick();
        self.picture(&ctx);
        self.keys(&ctx);
        let p = pal();

        Panel::top("menu")
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(6, 3)))
            .show_separator_line(false)
            .show(ui, |ui| self.menus(ui));
        Panel::top("tools")
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(6, 4)))
            .show(ui, |ui| self.toolbar(ui));
        Panel::bottom("status")
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(10, 0)))
            .show(ui, |ui| self.status(ui));
        if self.set.show_tree {
            Panel::left("tree")
                .resizable(true)
                .default_size(212.0)
                .min_size(140.0)
                .max_size(420.0)
                .frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(6, 6)))
                .show(ui, |ui| self.tree(ui));
        }
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.field))
            .show(ui, |ui| self.list(ui));

        dialogs::show(self, &ctx);
    }

    /// `--screenshot`: about 120 frames, then the picture, then the end.
    fn picture(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        ctx.request_repaint();
        if shot.frames >= 120 && !shot.asked {
            shot.asked = true;
            let (path, again) = (shot.path.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let [w, h] = [image.width(), image.height()];
                let saved = image::RgbaImage::from_raw(w as u32, h as u32, image.as_raw().to_vec())
                    .is_some_and(|i| i.save(&path).is_ok());
                if !saved {
                    eprintln!("the picture could not be saved");
                }
                again.send_viewport_cmd(egui::ViewportCommand::Close);
                again.request_repaint();
            });
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if !self.dialogs.is_empty() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(s) => Some(s.clone()),
                _ => None,
            })
        });
        if let Some(text) = pasted {
            self.paste(&text);
        }
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(Modifiers::COMMAND, Key::F) {
            self.open_find();
        }
        if hit(Modifiers::NONE, Key::F3) {
            self.find_next();
        }
        if hit(Modifiers::COMMAND, Key::N) {
            self.add_url();
        }
        if hit(Modifiers::COMMAND, Key::A) {
            self.selected = self.visible().iter().map(|&r| self.items[r].id).collect();
        }
        if hit(Modifiers::NONE, Key::Delete) {
            self.ask_remove();
        }
        if hit(Modifiers::NONE, Key::Enter) {
            if let Some(id) = self.first_selected() {
                self.open_item(id);
            }
        }
        for (key, step) in [(Key::ArrowDown, 1i64), (Key::ArrowUp, -1)] {
            if hit(Modifiers::NONE, key) {
                let rows = self.visible();
                if !rows.is_empty() {
                    let at = rows.iter().position(|&r| Some(self.items[r].id) == self.anchor);
                    let to = at.map_or(0, |a| (a as i64 + step).clamp(0, rows.len() as i64 - 1) as usize);
                    let id = self.items[rows[to]].id;
                    self.anchor = Some(id);
                    self.selected = BTreeSet::from([id]);
                }
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        let urls = find_urls(text);
        match urls.len() {
            0 => self.note = t("There is no web address in the clipboard").into(),
            1 => self.new_url(&urls[0], String::new(), String::new()),
            _ => self.open(Kind::Links { rows: urls.into_iter().map(|u| (true, u)).collect() }),
        }
    }

    // -- actions -----------------------------------------------------------

    pub fn first_selected(&self) -> Option<u64> {
        self.visible()
            .into_iter()
            .map(|r| self.items[r].id)
            .find(|id| self.selected.contains(id))
    }

    pub fn add_url(&mut self) {
        let clip = if self.preview { String::new() } else { self.clipboard_text() };
        let url = if is_url(&clip) { clip } else { String::new() };
        self.open(Kind::AddUrl { url, auth: false, login: String::new(), password: String::new() });
    }

    pub fn open_find(&mut self) {
        self.open(Kind::Find);
    }

    pub fn resume_selected(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().collect();
        if let [id] = ids[..] {
            self.start_and_show(id);
        } else {
            ids.into_iter().for_each(|id| self.start(id, false, false));
        }
    }

    pub fn stop_selected(&mut self) {
        self.selected.clone().into_iter().for_each(|id| self.stop(id));
    }

    pub fn ask_remove(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().collect();
        if ids.is_empty() {
            return;
        }
        if self.set.confirm_delete {
            self.open(Kind::Delete { ids, files: false, again: false });
        } else {
            self.remove(&ids, false);
        }
    }

    /// Double-click: the progress of an unfinished file, the facts of a finished one.
    pub fn open_item(&mut self, id: u64) {
        let Some(item) = self.item(id) else { return };
        if item.complete {
            let kind = dialogs::properties(item);
            self.open(kind);
        } else {
            let shown = self
                .dialogs
                .iter()
                .position(|d| matches!(&d.kind, Kind::Progress { item, .. } if *item == id));
            if shown.is_none() {
                self.open(Kind::Progress { item: id, tab: 0, details: true, exit: false, off: false });
            }
        }
    }

    pub fn open_scheduler(&mut self) {
        let queues = self.set.queues.clone();
        let current = match self.filter {
            Filter::Queue(q) => q,
            _ => MAIN_QUEUE,
        };
        self.open(Kind::Scheduler { queues, current, tab: 0, picked: None, new_name: None });
    }

    pub fn open_options(&mut self, tab: usize) {
        let set = Box::new(self.set.clone());
        self.open(Kind::Options { tab, set, category: 0, limit: None, edit_category: None, edit_limit: None });
    }

    fn export_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_file_name("downloads.txt").save_file() else { return };
        let picked = |i: &&Item| self.selected.is_empty() || self.selected.contains(&i.id);
        let text: String = self.items.iter().filter(picked).map(|i| format!("{}\n", i.url)).collect();
        match std::fs::write(&path, text) {
            Ok(()) => self.note = tf("The list was saved to {}", &[&path.display()]),
            Err(e) => self.message(t("Export"), e.to_string()),
        }
    }

    fn import_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Text", &["txt"]).pick_file() else { return };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let urls = find_urls(&String::from_utf8_lossy(&bytes));
                if urls.is_empty() {
                    self.message(t("Import"), t("No web addresses were found in this file"));
                } else {
                    self.open(Kind::Links { rows: urls.into_iter().map(|u| (true, u)).collect() });
                }
            }
            Err(e) => self.message(t("Import"), e.to_string()),
        }
    }

    // -- menus -------------------------------------------------------------

    fn menus(&mut self, ui: &mut Ui) {
        let some = !self.selected.is_empty();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t("Tasks"), |ui| {
                ui.set_min_width(220.0);
                if ui.button(t("Add new download")).clicked() {
                    self.add_url();
                }
                if ui.button(t("Add batch download")).clicked() {
                    self.open(dialogs::batch());
                }
                if ui.button(t("Add batch download from clipboard")).clicked() {
                    let text = self.clipboard_text();
                    self.paste(&text);
                }
                if ui.button(t("Catch video and FLV...")).clicked() {
                    self.open_video();
                }
                if ui.button(t("Grab a page...")).clicked() {
                    let clip = self.clipboard_text();
                    let page = if clip.trim().starts_with("http") { clip.trim().to_string() } else { String::new() };
                    self.open(Kind::Grabber(Box::new(dialogs::Grab::with_url(page))));
                }
                ui.separator();
                if ui.button(t("Export to text file")).clicked() {
                    self.export_list();
                }
                if ui.button(t("Import from text file")).clicked() {
                    self.import_list();
                }
                ui.separator();
                if ui.button(t("Exit")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(t("File"), |ui| {
                ui.set_min_width(180.0);
                self.file_menu(ui, some);
            });
            ui.menu_button(t("Downloads"), |ui| {
                ui.set_min_width(220.0);
                if ui.button(t("Stop All")).clicked() {
                    self.stop_all();
                }
                ui.separator();
                if ui.button(t("Delete all completed")).clicked() {
                    self.open(Kind::DeleteDone);
                }
                ui.separator();
                if ui.add(egui::Button::new(t("Find")).shortcut_text("Ctrl+F")).clicked() {
                    self.open_find();
                }
                if ui.add(egui::Button::new(t("Find next")).shortcut_text("F3")).clicked() {
                    self.find_next();
                }
                ui.separator();
                if ui.button(t("Scheduler")).clicked() {
                    self.open_scheduler();
                }
                let queues: Vec<(u32, String)> =
                    self.set.queues.iter().map(|q| (q.id, t_queue(&q.name))).collect();
                ui.menu_button(t("Start queue"), |ui| {
                    for (id, name) in &queues {
                        if ui.add_enabled(!self.running.contains(id), egui::Button::new(name)).clicked() {
                            self.start_queue(*id);
                        }
                    }
                });
                ui.menu_button(t("Stop queue"), |ui| {
                    for (id, name) in &queues {
                        if ui.add_enabled(self.running.contains(id), egui::Button::new(name)).clicked() {
                            self.stop_queue(*id);
                        }
                    }
                });
                ui.separator();
                ui.menu_button(t("Speed Limiter"), |ui| {
                    if ui.radio(self.set.limiter_on, t("Turn on")).clicked() {
                        self.switch_limiter(true);
                    }
                    if ui.radio(!self.set.limiter_on, t("Turn off")).clicked() {
                        self.switch_limiter(false);
                    }
                    ui.separator();
                    if ui.button(t("Settings...")).clicked() {
                        let s = &self.set;
                        self.open(Kind::Speed { kb: s.limiter_kb, at_startup: s.limiter_at_startup });
                    }
                });
                ui.separator();
                if ui.button(t("Browser integration")).clicked() {
                    self.open(Kind::Browsers);
                }
                if ui.button(t("Options")).clicked() {
                    self.open_options(0);
                }
            });
            ui.menu_button(t("View"), |ui| {
                ui.set_min_width(200.0);
                let mut save = ui.checkbox(&mut self.set.show_tree, t("Show categories")).changed();
                ui.menu_button(t("Arrange files"), |ui| {
                    if ui.radio(self.set.sort.is_none(), t("By order of addition")).clicked() {
                        self.set.sort = None;
                        save = true;
                    }
                    for c in default_columns() {
                        let on = self.set.sort.is_some_and(|s| s.0 == c.col);
                        if ui.radio(on, column_name(c.col)).clicked() {
                            self.set.sort = Some((c.col, false));
                            save = true;
                        }
                    }
                });
                ui.menu_button(t("Columns"), |ui| save |= self.column_menu(ui));
                ui.menu_button(t("Toolbar"), |ui| {
                    save |= ui.radio_value(&mut self.set.large_buttons, true, t("Large buttons")).changed();
                    save |= ui.radio_value(&mut self.set.large_buttons, false, t("Small buttons")).changed();
                });
                if ui.checkbox(&mut self.set.dark, t("Dark mode")).changed() {
                    apply_theme(ui.ctx(), self.set.dark);
                    save = true;
                }
                ui.separator();
                ui.menu_button(t("Language"), |ui| {
                    for (code, name) in crate::lang::LANGUAGES {
                        if ui.radio(self.set.language == code, name).clicked() {
                            self.set.language = code.into();
                            crate::lang::set(code);
                            save = true;
                        }
                    }
                });
                if save {
                    self.save_settings();
                }
            });
            ui.menu_button(t("Help"), |ui| {
                if ui.button(t("Scheduler and queues")).clicked() {
                    self.message(t("Scheduler and queues"), t("HELP_QUEUES"));
                }
                if ui.button(t("Keyboard and mouse")).clicked() {
                    self.message(t("Keyboard and mouse"), t("HELP_KEYS"));
                }
                ui.separator();
                if ui.button(t("About")).clicked() {
                    self.open(Kind::About);
                }
            });
        });
    }

    pub fn switch_limiter(&mut self, on: bool) {
        self.set.limiter_on = on;
        self.update_limits();
        self.save_settings();
    }

    fn column_menu(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        for c in &mut self.set.columns {
            let fixed = c.col == Col::Name;
            changed |= ui
                .add_enabled(!fixed, egui::Checkbox::new(&mut c.visible, column_name(c.col)))
                .changed();
        }
        ui.separator();
        if ui.button(t("Reset")).clicked() {
            self.set.columns = default_columns();
            changed = true;
        }
        changed
    }

    /// The File menu, and the menu of a right click on the list.
    fn file_menu(&mut self, ui: &mut Ui, some: bool) {
        let first = self.first_selected();
        let (complete, active, path) = first
            .and_then(|id| self.item(id))
            .map_or((false, false, None), |i| (i.complete, i.active(), Some(i.path())));
        if let (Some(path), true) = (&path, complete) {
            if ui.button(t("Open")).clicked() {
                open_path(path);
            }
        }
        if ui.add_enabled(some, egui::Button::new(t("Open folder"))).clicked() {
            if let Some(path) = &path {
                show_in_folder(path);
            }
        }
        ui.separator();
        if ui.add_enabled(some && !complete && !active, egui::Button::new(t("Resume download"))).clicked() {
            self.resume_selected();
        }
        if ui.add_enabled(active, egui::Button::new(t("Stop download"))).clicked() {
            self.stop_selected();
        }
        if ui.add_enabled(some, egui::Button::new(t("Redownload"))).clicked() {
            if let Some(id) = first {
                self.redownload(id);
            }
        }
        ui.separator();
        let queues: Vec<(u32, String)> = self.set.queues.iter().map(|q| (q.id, t_queue(&q.name))).collect();
        ui.add_enabled_ui(some, |ui| {
            ui.menu_button(t("Add to queue"), |ui| {
                for (id, name) in &queues {
                    if ui.button(name).clicked() {
                        self.set_queue(Some(*id));
                    }
                }
            });
        });
        let queued = first.and_then(|id| self.item(id)).is_some_and(|i| i.queue.is_some());
        if ui.add_enabled(queued, egui::Button::new(t("Delete from queue"))).clicked() {
            self.set_queue(None);
        }
        ui.separator();
        if ui.add_enabled(some, egui::Button::new(t("Copy address"))).clicked() {
            let urls: Vec<&str> = self
                .items
                .iter()
                .filter(|i| self.selected.contains(&i.id))
                .map(|i| i.url.as_str())
                .collect();
            ui.ctx().copy_text(urls.join("\n"));
        }
        if ui.add_enabled(some, egui::Button::new(t("Remove"))).clicked() {
            self.ask_remove();
        }
        ui.separator();
        if ui.add_enabled(some, egui::Button::new(t("Properties"))).clicked() {
            if let Some(kind) = first.and_then(|id| self.item(id)).map(dialogs::properties) {
                self.open(kind);
            }
        }
    }

    fn set_queue(&mut self, queue: Option<u32>) {
        for i in self.items.iter_mut().filter(|i| self.selected.contains(&i.id)) {
            i.queue = queue;
        }
        self.dirty = true;
    }

    // -- toolbar -----------------------------------------------------------

    fn toolbar(&mut self, ui: &mut Ui) {
        let picked: Vec<&Item> = self.items.iter().filter(|i| self.selected.contains(&i.id)).collect();
        let can_resume = picked.iter().any(|i| !i.complete && !i.active());
        let can_stop = picked.iter().any(|i| i.active());
        let any_active = self.items.iter().any(|i| i.active()) || !self.running.is_empty();
        let any_done = self.items.iter().any(|i| i.complete);
        let q = match self.filter {
            Filter::Queue(q) => q,
            _ => MAIN_QUEUE,
        };
        let some = !picked.is_empty();
        let running = self.running.contains(&q);
        let buttons = [
            (Icon::Add, "Add URL", true),
            (Icon::Resume, "Resume", can_resume),
            (Icon::Stop, "Stop", can_stop),
            (Icon::StopAll, "Stop All", any_active),
            (Icon::Delete, "Delete", some),
            (Icon::DeleteDone, "Delete completed", any_done),
            (Icon::Options, "Options", true),
            (Icon::Scheduler, "Scheduler", true),
            (Icon::StartQueue, "Start queue", !running),
            (Icon::StopQueue, "Stop queue", running),
        ];
        let mut pressed = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
            for (icon, name, on) in buttons {
                if tool(ui, icon, t(name), on, self.set.large_buttons) {
                    pressed = Some(icon);
                }
            }
        });
        match pressed {
            Some(Icon::Add) => self.add_url(),
            Some(Icon::Resume) => self.resume_selected(),
            Some(Icon::Stop) => self.stop_selected(),
            Some(Icon::StopAll) => self.stop_all(),
            Some(Icon::Delete) => self.ask_remove(),
            Some(Icon::DeleteDone) => self.open(Kind::DeleteDone),
            Some(Icon::Options) => self.open_options(0),
            Some(Icon::Scheduler) => self.open_scheduler(),
            Some(Icon::StartQueue) => self.start_queue(q),
            Some(Icon::StopQueue) => self.stop_queue(q),
            _ => {}
        }
    }

    // -- category tree -----------------------------------------------------

    fn tree(&mut self, ui: &mut Ui) {
        let p = pal();
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        line(ui.painter(), head.shrink2(vec2(6.0, 0.0)), t("Categories"), 12.5, p.weak, Align::Min);
        let x = Rect::from_center_size(pos2(head.right() - 12.0, head.center().y), vec2(20.0, 20.0));
        let close = ui
            .interact(x, ui.scope_id().with("close"), Sense::click())
            .on_hover_text(t("Hide categories"));
        if close.hovered() {
            ui.painter().rect_filled(x, 4.0, p.hover);
        }
        let c = x.center();
        for d in [vec2(3.5, 3.5), vec2(3.5, -3.5)] {
            ui.painter().line_segment([c - d, c + d], Stroke::new(1.2, p.weak));
        }
        if close.clicked() {
            self.set.show_tree = false;
            self.save_settings();
        }

        let cats: Vec<String> = self
            .set
            .categories
            .iter()
            .map(|c| c.name.clone())
            .filter(|c| c != GENERAL)
            .collect();
        let queues: Vec<(u32, String)> = self.set.queues.iter().map(|q| (q.id, t_queue(&q.name))).collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            type Make = fn(Option<String>) -> Filter;
            let groups: [(u8, Icon, &'static str, Make); 3] = [
                (0, Icon::All, "All Downloads", Filter::All),
                (1, Icon::Unfinished, "Unfinished", Filter::Unfinished),
                (2, Icon::Finished, "Finished", Filter::Finished),
            ];
            for (n, icon, name, make) in groups {
                if self.branch(ui, 0, Some(n), Mark::Icon(icon), t(name), Some(make(None))) {
                    for c in &cats {
                        self.branch(ui, 1, None, Mark::File(c), &t_category(c), Some(make(Some(c.clone()))));
                    }
                }
            }
            if self.branch(ui, 0, Some(3), Mark::Icon(Icon::Queue), t("Queues"), None) {
                for (id, name) in &queues {
                    let icon = if self.running.contains(id) { Icon::StartQueue } else { Icon::Folder };
                    self.branch(ui, 1, None, Mark::Icon(icon), name, Some(Filter::Queue(*id)));
                }
            }
        });
    }

    /// One line of the tree. True while its branch is open.
    fn branch(&mut self, ui: &mut Ui, depth: u8, node: Option<u8>, mark: Mark, name: &str, filter: Option<Filter>) -> bool {
        let p = pal();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
        let here = filter.as_ref() == Some(&self.filter);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, here, name));
        let painter = ui.painter();
        if here {
            painter.rect_filled(r, 5.0, p.select);
        } else if resp.hovered() {
            painter.rect_filled(r, 5.0, p.hover);
        }
        let mut x = r.left() + 6.0 + depth as f32 * 18.0;
        let mut open = node.is_some_and(|n| !self.closed.contains(&n));
        let arrow = Rect::from_min_size(pos2(x - 4.0, r.top()), vec2(18.0, r.height()));
        if node.is_some() {
            icons::triangle(painter, pos2(x + 4.0, r.center().y), if open { 0.25 } else { 0.0 }, 4.0, p.weak);
        }
        x += 14.0;
        let at = Rect::from_center_size(pos2(x + 8.0, r.center().y), vec2(16.0, 16.0));
        match mark {
            Mark::Icon(i) => icons::draw(painter, at, i, true),
            Mark::File(c) => icons::file(painter, at, c),
        }
        let text = Rect::from_min_max(pos2(x + 23.0, r.top()), pos2(r.right() - 4.0, r.bottom()));
        line(painter, text, name, 13.0, p.text, Align::Min);
        if resp.clicked() {
            let on_arrow = resp.interact_pointer_pos().is_some_and(|at| arrow.contains(at));
            match (node, filter) {
                (Some(n), f) if on_arrow || f.is_none() => {
                    if !self.closed.remove(&n) {
                        self.closed.insert(n);
                    }
                    open = !open;
                }
                (_, Some(f)) => {
                    self.filter = f;
                    self.selected.clear();
                }
                _ => {}
            }
        }
        open
    }

    // -- the list ----------------------------------------------------------

    fn list(&mut self, ui: &mut Ui) {
        let p = pal();
        let full = ui.max_rect();
        let rows = self.visible();
        let cols: Vec<(Col, f32)> = self
            .set
            .columns
            .iter()
            .filter(|c| c.visible)
            .map(|c| (c.col, c.width))
            .collect();
        // A small window shows the columns that matter and leaves the rest
        // out, so no cell is cut in half.
        // Room for the sideways scrollbar's own bar, so the last column is
        // never hiding under it.
        let cols = fit_columns_with_status(
            cols,
            (full.width() - 14.0).max(120.0),
            status_floor(ui),
        );
        let width: f32 = cols.iter().map(|c| c.1).sum::<f32>() + 8.0;
        let head = Rect::from_min_size(full.min, vec2(full.width(), HEAD));
        let body = Rect::from_min_max(pos2(full.left(), head.bottom()), full.max);

        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let out = egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show_viewport(&mut inner, |ui, view| {
                let height = rows.len() as f32 * ROW;
                let area = vec2(width.max(view.width()), height.max(view.height()));
                let (rect, back) = ui.allocate_exact_size(area, Sense::click());
                if back.clicked() {
                    self.selected.clear();
                }
                let from = (view.top() / ROW).floor().max(0.0) as usize;
                let to = ((view.bottom() / ROW).ceil() as usize).min(rows.len());
                for (n, &row) in rows.iter().enumerate().take(to).skip(from) {
                    let r = Rect::from_min_size(
                        pos2(rect.left(), rect.top() + n as f32 * ROW),
                        vec2(rect.width(), ROW),
                    );
                    self.row(ui, r, row, &cols, &rows);
                }
            });
        if rows.is_empty() {
            let mut middle = ui.new_child(egui::UiBuilder::new().max_rect(body));
            let text = if self.items.is_empty() {
                t("Press \"Add URL\" or paste a link here to start a download")
            } else {
                t("There are no downloads here")
            };
            crate::widgets::centered(&mut middle, text);
        }

        // The header moves sideways with the list.
        let painter = ui.painter().with_clip_rect(head);
        painter.rect_filled(head, 0.0, p.bg);
        painter.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.line));
        let mut x = head.left() - out.state.clamped_offset().x + 4.0;
        for (col, w) in cols {
            let cell = Rect::from_min_size(pos2(x, head.top()), vec2(w, HEAD));
            x += w;
            let shown = cell.intersect(head);
            if shown.width() <= 0.0 {
                continue;
            }
            let id = ui.scope_id().with(("head", col.title()));
            let resp = ui.interact(shown, id, Sense::click());
            if resp.hovered() {
                painter.rect_filled(cell.shrink2(vec2(1.0, 3.0)), 3.0, p.hover);
            }
            let sorted = self.set.sort.filter(|s| s.0 == col);
            let text = cell.shrink2(vec2(6.0, 0.0));
            let text = if sorted.is_some() { text.with_max_x(text.right() - 10.0) } else { text };
            line(&painter, text, column_title(col), 12.5, p.weak, side(col));
            if let Some((_, down)) = sorted {
                let turn = if down { 0.25 } else { 0.75 };
                icons::triangle(&painter, pos2(cell.right() - 8.0, cell.center().y), turn, 3.5, p.accent);
            }
            if resp.clicked() {
                self.set.sort = match sorted {
                    None => Some((col, false)),
                    Some((_, false)) => Some((col, true)),
                    Some(_) => None,
                };
                self.save_settings();
            }
            resp.context_menu(|ui| {
                if self.column_menu(ui) {
                    self.save_settings();
                }
            });
            let edge = Rect::from_center_size(cell.right_center(), vec2(8.0, HEAD));
            painter.vline(cell.right() - 0.5, cell.shrink2(vec2(0.0, 6.0)).y_range(), Stroke::new(1.0, p.line));
            let drag = ui
                .interact(edge.intersect(head), id.with("edge"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeColumn);
            if drag.dragged() {
                if let Some(c) = self.set.columns.iter_mut().find(|c| c.col == col) {
                    c.width = (c.width + drag.drag_delta().x).clamp(20.0, 900.0);
                }
            }
            if drag.drag_stopped() {
                self.save_settings();
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, r: Rect, row: usize, cols: &[(Col, f32)], rows: &[usize]) {
        let p = pal();
        let id = self.items[row].id;
        let resp = ui.interact(r, ui.scope_id().with(("row", id)), Sense::click());
        let picked = self.selected.contains(&id);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Row, true, picked, &self.items[row].file_name)
        });
        if resp.clicked() || (resp.secondary_clicked() && !picked) {
            let m = ui.input(|i| i.modifiers);
            if m.shift {
                let pos = |x: Option<u64>| rows.iter().position(|&n| Some(self.items[n].id) == x);
                let (a, b) = (pos(self.anchor).unwrap_or(0), pos(Some(id)).unwrap_or(0));
                self.selected = rows[a.min(b)..=a.max(b)].iter().map(|&n| self.items[n].id).collect();
            } else {
                if m.command {
                    if !self.selected.remove(&id) {
                        self.selected.insert(id);
                    }
                } else {
                    self.selected = BTreeSet::from([id]);
                }
                self.anchor = Some(id);
            }
        }
        if resp.double_clicked() {
            self.open_item(id);
        }

        let picked = self.selected.contains(&id);
        let painter = ui.painter();
        if picked {
            painter.rect_filled(r, 0.0, p.select);
        } else if resp.hovered() {
            painter.rect_filled(r, 0.0, p.select_soft);
        }
        let item = &self.items[row];
        let mut x = r.left() + 4.0;
        for &(col, w) in cols {
            let cell = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
            x += w;
            let mut inner = cell.shrink2(vec2(6.0, 0.0));
            let text = |rect: Rect, s: &str, c: Color32| line(painter, rect, s, 12.5, c, side(col));
            match col {
                Col::Name => {
                    let at = Rect::from_center_size(pos2(inner.left() + 8.0, r.center().y), vec2(16.0, 16.0));
                    icons::file(painter, at, &item.category);
                    inner.min.x += 23.0;
                    text(inner, &item.file_name, p.text);
                }
                Col::Queue => {
                    if let Some(q) = item.queue {
                        let icon = if self.running.contains(&q) { Icon::StartQueue } else { Icon::Queue };
                        icons::draw(painter, Rect::from_center_size(cell.center(), vec2(14.0, 14.0)), icon, true);
                    }
                }
                Col::Status => self.status_cell(ui, item, cell),
                Col::Size if item.total > 0 => text(inner, &size_text(item.total), p.text),
                Col::Rate => text(inner, &rate_text(item.rate), p.text),
                Col::TimeLeft => {
                    let left = item.seconds_left().map(time_text).unwrap_or_default();
                    text(inner, &left, p.text);
                }
                Col::LastTry => text(inner, &date_text(item.last_try), p.weak),
                Col::Added => text(inner, &date_text(item.added), p.weak),
                Col::Description => text(inner, &item.description, p.weak),
                Col::SaveTo => text(inner, &item.folder.to_string_lossy(), p.weak),
                Col::Referer => text(inner, &item.referer, p.weak),
                _ => {}
            }
        }
        if !item.error.is_empty() && !item.active() {
            let tip = crate::lang::error(&item.error);
            resp.clone().on_hover_text(tip);
        }
        resp.context_menu(|ui| {
            ui.set_min_width(190.0);
            self.file_menu(ui, true);
        });
    }

    /// "Complete", an error, or the percentage over a quiet bar.
    fn status_cell(&self, ui: &Ui, item: &Item, cell: Rect) {
        let p = pal();
        let painter = ui.painter();
        let inner = cell.shrink2(vec2(6.0, 0.0));
        if item.complete {
            return line(painter, inner, t("Complete"), 12.5, p.good, Align::Min);
        }
        if !item.error.is_empty() && !item.active() {
            return line(painter, inner, t("Error"), 12.5, p.bad, Align::Min);
        }
        let part = item.progress();
        if item.active() || part > 0.0 {
            let track = Rect::from_min_max(
                pos2(inner.left(), cell.bottom() - 5.0),
                pos2(inner.right(), cell.bottom() - 3.0),
            );
            let radius = CornerRadius::same(1);
            painter.rect_filled(track, radius, p.line);
            let full = track.with_max_x(track.left() + track.width() * part);
            painter.rect_filled(full, radius, if item.active() { p.accent } else { p.weak });
        }
        let up = inner.translate(vec2(0.0, -1.5));
        if item.active() && item.total == 0 {
            line(painter, up, &size_text(item.done()), 12.5, p.text, Align::Min);
        } else if item.active() {
            line(painter, up, &format!("{:.2}%", part * 100.0), 12.5, p.text, Align::Min);
        } else if part > 0.0 {
            // A file with part of its data and nothing running is paused, not
            // in progress: the original says so in the same column.
            line(painter, up, t("Paused"), 12.5, p.weak, Align::Min);
        }
    }

    fn status(&mut self, ui: &mut Ui) {
        let p = pal();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let active = self.items.iter().filter(|i| i.active()).count();
        let total: f64 = self.items.iter().map(|i| i.rate).sum();
        let left = if self.note.is_empty() {
            tf("{} downloads, {} in progress", &[&self.items.len(), &active])
        } else {
            self.note.clone()
        };
        line(ui.painter(), r.with_max_x(r.center().x + 80.0), &left, 12.5, p.weak, Align::Min);
        let speed = if total >= 1.0 { rate_text(total) } else { tf("{} KB/sec", &[&0]) };
        let mut right = tf("Total speed: {}", &[&speed]);
        if self.set.limiter_on {
            right = format!("{}   ·   {right}", tf("Limit per file: {} KB/sec", &[&self.set.limiter_kb]));
        }
        line(ui.painter(), r.with_min_x(r.center().x), &right, 12.5, p.weak, Align::Max);
    }
}

enum Mark<'a> {
    Icon(Icon),
    File(&'a str),
}

fn side(col: Col) -> Align {
    match col {
        Col::Size | Col::Rate | Col::TimeLeft => Align::Max,
        Col::Queue => Align::Center,
        _ => Align::Min,
    }
}

pub fn column_title(col: Col) -> &'static str {
    t(col.title())
}

/// The title written out, for menus.
fn column_name(col: Col) -> &'static str {
    if col == Col::Queue { t("Queues") } else { column_title(col) }
}

pub fn t_category(name: &str) -> String {
    match name {
        "General" => t("General").into(),
        "Compressed" => t("Compressed").into(),
        "Documents" => t("Documents").into(),
        "Music" => t("Music").into(),
        "Programs" => t("Programs").into(),
        "Video" => t("Video").into(),
        _ => name.into(),
    }
}

fn tool(ui: &mut Ui, icon: Icon, name: &str, on: bool, large: bool) -> bool {
    let p = pal();
    let size = if large {
        let font = egui::FontId::proportional(12.0);
        let galley = ui.painter().layout_no_wrap(name.to_string(), font, p.text);
        vec2((galley.size().x + 16.0).max(76.0), 62.0)
    } else {
        vec2(34.0, 32.0)
    };
    let (r, resp) = ui.allocate_exact_size(size, if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name));
    let painter = ui.painter();
    if on && resp.is_pointer_button_down_on() {
        painter.rect_filled(r, 6.0, p.select);
    } else if on && resp.hovered() {
        painter.rect_filled(r, 6.0, p.hover);
    }
    let px = if large { 30.0 } else { 20.0 };
    let center = if large { pos2(r.center().x, r.top() + 22.0) } else { r.center() };
    icons::draw(painter, Rect::from_center_size(center, vec2(px, px)), icon, on);
    if large {
        let text = Rect::from_min_max(pos2(r.left() + 2.0, r.bottom() - 21.0), r.max - vec2(2.0, 3.0));
        let color = if on { p.text } else { p.weak.gamma_multiply(0.7) };
        line(painter, text, name, 12.0, color, Align::Center);
    } else {
        return resp.on_hover_text(name).clicked();
    }
    resp.clicked()
}

// -- columns in a small window ------------------------------------------------

/// The columns this rebuild shows when the list is narrower than the ones the
/// person switched on: the extras go away first, then the widths come down to
/// a floor. The original only scrolls sideways; this keeps the important cells
/// readable on a small screen. Nothing is saved, so a wider window shows them
/// all again.
pub fn fit_columns(cols: Vec<(Col, f32)>, avail: f32) -> Vec<(Col, f32)> {
    fit_columns_with_status(cols, avail, 74.0)
}

/// The narrowest the status column may get: wide enough for the longest word
/// this program writes there in the current language, measured with the same
/// font the cells use. "Complete" fits in 74 points, "Đang tạm dừng" does not,
/// and a cut-off status reads as a bug.
pub fn status_floor(ui: &Ui) -> f32 {
    let mut widest = 0.0_f32;
    for word in [
        t("Complete").to_string(),
        t("Error").to_string(),
        t("Paused").to_string(),
        "100.00%".to_string(),
    ] {
        let w = ui
            .painter()
            .layout_no_wrap(word, egui::FontId::proportional(12.5), pal().text)
            .size()
            .x;
        widest = widest.max(w);
    }
    (widest + 14.0).max(74.0)
}

pub fn fit_columns_with_status(cols: Vec<(Col, f32)>, avail: f32, status: f32) -> Vec<(Col, f32)> {
    let mut cols = cols;
    // The status column may need more room than its saved width: grow it first,
    // otherwise the word that says whether a file is paused is cut short.
    if let Some(s) = cols.iter_mut().find(|c| c.0 == Col::Status) {
        if s.1 < status {
            s.1 = status;
        }
    }
    let total = |c: &[(Col, f32)]| c.iter().map(|p| p.1).sum::<f32>() + 10.0;
    // Dropped in this order; the name, size, status and rate always stay.
    const EXTRA: [Col; 7] = [
        Col::Referer,
        Col::SaveTo,
        Col::Description,
        Col::LastTry,
        Col::Added,
        Col::TimeLeft,
        Col::Queue,
    ];
    for col in EXTRA {
        if total(&cols) <= avail {
            break;
        }
        if cols.iter().any(|c| c.0 == col) {
            cols.retain(|c| c.0 != col);
        }
    }
    // Narrow enough for "842.00 MB", the longest status and "11.25 MB/sec" to
    // stay whole.
    let floor = |col: Col| match col {
        Col::Name => 92.0,
        Col::Size => 78.0,
        Col::Status => status,
        Col::Rate => 100.0,
        _ => 52.0,
    };
    // Take the extra width off the other columns first, so the file names keep
    // as much room as possible.
    let mut excess = total(&cols) - avail;
    for c in cols.iter_mut().filter(|c| c.0 != Col::Name) {
        if excess <= 0.0 {
            break;
        }
        let take = (c.1 - floor(c.0)).max(0.0).min(excess);
        c.1 -= take;
        excess -= take;
    }
    if excess > 0.0 {
        if let Some(n) = cols.iter_mut().find(|c| c.0 == Col::Name) {
            n.1 -= (n.1 - floor(Col::Name)).max(0.0).min(excess);
        }
    }
    cols
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> Vec<(Col, f32)> {
        vec![
            (Col::Name, 262.0),
            (Col::Queue, 24.0),
            (Col::Size, 82.0),
            (Col::Status, 96.0),
            (Col::TimeLeft, 114.0),
            (Col::Rate, 104.0),
            (Col::LastTry, 138.0),
            (Col::Description, 170.0),
        ]
    }

    #[test]
    fn a_wide_window_keeps_every_column_at_its_width() {
        let got = fit_columns(set(), 1200.0);
        assert_eq!(got.len(), 8);
        assert_eq!(got[0].1, 262.0);
    }

    #[test]
    fn a_small_window_drops_the_extras_and_keeps_the_essentials() {
        let got = fit_columns(set(), 420.0);
        let names: Vec<Col> = got.iter().map(|c| c.0).collect();
        assert_eq!(names, vec![Col::Name, Col::Size, Col::Status, Col::Rate]);
        assert!(got.iter().map(|c| c.1).sum::<f32>() <= 420.0, "{got:?}");
    }

    #[test]
    fn a_very_small_window_shrinks_down_to_the_floor() {
        let got = fit_columns(set(), 300.0);
        let name = got.iter().find(|c| c.0 == Col::Name).unwrap().1;
        let status = got.iter().find(|c| c.0 == Col::Status).unwrap().1;
        assert!(name >= 92.0 && status >= 74.0);
        // The floors together are wider than 300, so a window that small keeps
        // its four columns at the floor and lets the last one overflow.
        let sum: f32 = got.iter().map(|c| c.1).sum();
        assert!((340.0..=350.0).contains(&sum), "{sum}");
    }

    #[test]
    fn a_long_status_word_keeps_its_whole_column() {
        // "Đang tạm dừng" measures wider than the English "Paused", so the
        // caller passes its own floor; a narrow window may not take it back
        // under that number.
        let got = fit_columns_with_status(set(), 420.0, 96.0);
        let status = got.iter().find(|c| c.0 == Col::Status).unwrap().1;
        assert_eq!(status, 96.0, "{got:?}");
        let tight = fit_columns_with_status(set(), 300.0, 96.0);
        let status = tight.iter().find(|c| c.0 == Col::Status).unwrap().1;
        assert!(status >= 96.0, "{tight:?}");
    }
}
