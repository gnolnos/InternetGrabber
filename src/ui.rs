// The window: menu bar, toolbar, categories tree, download list, status bar,
// and the dialogs for adding a download, options and the scheduler.

use crate::engine::{self, SpeedLimiter};
use crate::model::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct ShotState {
    pub path: PathBuf,
    pub frames: u32,
    pub requested: bool,
}

pub struct App {
    pub cfg: Config,
    pub items: Vec<Arc<Item>>,
    next_id: u64,
    limiter: Arc<SpeedLimiter>,
    selected: Option<u64>,
    filter: Option<Filter>,
    show_add: bool,
    add_url: String,
    add_desc: String,
    add_category: String,
    add_folder: String,
    add_start_later: bool,
    show_options: bool,
    opt_tab: usize,
    show_scheduler: bool,
    queue_running: bool,
    last_tick: Instant,
    last_save: Instant,
    rates: HashMap<u64, (u64, Instant)>,
    pub shot: Option<ShotState>,
    message: Option<(String, Instant)>,
    total_speed: u64,
    schedule_fired_date: String,
}

#[derive(Clone, PartialEq)]
pub enum Filter {
    All,
    Category(String),
    Queue(String),
}

impl App {
    pub fn new(cfg: Config, screenshot: Option<PathBuf>, dialog: Option<String>) -> Self {
        let limiter = Arc::new(SpeedLimiter::new());
        limiter.set_limit(cfg.effective_speed_limit());
        // The queue schedule file wins over the saved settings when it exists,
        // the way the original reads `Scheduler\q_<n>.dt` on start.
        let mut cfg = cfg;
        if let Some(numbers) = cfg.read_queue_schedule(1) {
            cfg.scheduler.set_day_numbers(&numbers);
        }

        let mut app = Self {
            items: Vec::new(),
            next_id: 1,
            limiter,
            selected: None,
            filter: Some(Filter::All),
            show_add: false,
            add_url: String::new(),
            add_desc: String::new(),
            add_category: "General".into(),
            add_folder: cfg.download_dir.clone(),
            add_start_later: false,
            show_options: false,
            opt_tab: 0,
            show_scheduler: false,
            queue_running: true,
            last_tick: Instant::now(),
            last_save: Instant::now(),
            rates: HashMap::new(),
            shot: screenshot.map(|path| ShotState {
                path,
                frames: 0,
                requested: false,
            }),
            message: None,
            total_speed: 0,
            schedule_fired_date: String::new(),
            cfg,
        };

        if let Some(name) = dialog {
            // A capture flag: open one dialog straight away so a check can
            // photograph it.
            app.start_dialog(&name);
        }

        if app.shot.is_some() {
            app.seed_preview();
        } else {
            app.restore_list();
        }
        app
    }

    /// Opens one of the dialogs by name (used by `--dialog`).
    pub fn start_dialog(&mut self, name: &str) {
        match name {
            "add" => {
                self.open_add();
                self.add_url = "https://downloads.example.org/media/studio-session-2026.mkv".into();
                self.add_desc = "Studio session recording".into();
            }
            "options" => self.show_options = true,
            "scheduler" => self.show_scheduler = true,
            _ => {}
        }
    }

    /// Sample rows so the preview picture shows the list in use.
    fn seed_preview(&mut self) {
        let rows = [
            (
                "https://downloads.example.org/media/studio-session-2026.mkv",
                "Video",
                Status::Downloading,
                68,
                "Audio-webinar-2026_Master.mkv",
                734_003_200u64,
            ),
            (
                "https://mirror.example.net/tools/grabber-setup.zip",
                "Compressed",
                Status::Queued,
                0,
                "grabber-setup-1.4.zip",
                88_342_528,
            ),
            (
                "https://files.example.com/music/long-presets.rar",
                "Music",
                Status::Complete,
                100,
                "long-presets.rar",
                1_204_224,
            ),
            (
                "https://cdn.example.com/docs/contract-draft.docx",
                "Documents",
                Status::Downloading,
                23,
                "contract-draft.docx",
                2_418_688,
            ),
        ];
        for (url, cat, status, pct, name, total) in rows {
            let mut item = Item::new(
                self.next_id,
                url,
                cat,
                self.cfg.category_folder(cat),
                "Main download queue",
            );
            self.next_id += 1;
            item.file_name = name.to_string();
            item.description = format!("Sample {} download", cat.to_lowercase());
            item.shared.total.store(total, Ordering::Relaxed);
            item.shared
                .done
                .store(total * pct as u64 / 100, Ordering::Relaxed);
            item.shared.connections.store(
                if status == Status::Downloading { 8 } else { 0 },
                Ordering::Relaxed,
            );
            item.shared
                .rate_bps
                .store(if status == Status::Downloading { 1_450_000 } else { 0 }, Ordering::Relaxed);
            item.set_status(status);
            if status == Status::Downloading {
                self.rates.insert(item.id, (item.done(), Instant::now()));
            }
            self.items.push(Arc::new(item));
        }
        self.selected = self.items.first().map(|i| i.id);
        self.message = Some(("2 transfers running, 1 file waiting in the queue".into(), Instant::now()));
    }

    fn restore_list(&mut self) {
        for saved in load_list() {
            let mut item = Item::new(
                self.next_id,
                &saved.url,
                &saved.category,
                PathBuf::from(&saved.folder),
                &saved.queue,
            );
            self.next_id += 1;
            item.file_name = saved.file_name;
            item.description = saved.description;
            item.added = saved.added;
            // Unfinished downloads come back stopped, ready to resume.
            if saved.status == "Complete" {
                item.set_status(Status::Complete);
                if let Ok(meta) = std::fs::metadata(item.final_path()) {
                    item.shared.total.store(meta.len(), Ordering::Relaxed);
                    item.shared.done.store(meta.len(), Ordering::Relaxed);
                }
            } else {
                item.set_status(Status::Stopped);
                if let Ok(text) = std::fs::read_to_string(item.meta_path()) {
                    if let Ok(meta) = serde_json::from_str::<PartMeta>(&text) {
                        item.shared.total.store(meta.total, Ordering::Relaxed);
                        let done: u64 = meta.segments.iter().map(|s| s.done).sum();
                        item.shared.done.store(done, Ordering::Relaxed);
                        *item.shared.segments.lock().unwrap() = meta.segments;
                    }
                }
            }
            self.items.push(Arc::new(item));
        }
    }

    fn note(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    pub fn add_download(&mut self, url: String) {
        let url = url.trim().to_string();
        if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
            self.note("Type a link that starts with http:// or https://");
            return;
        }
        let category = if self.add_category.is_empty() {
            category_for(&self.cfg.categories, &url)
        } else {
            self.add_category.clone()
        };
        let folder = if self.add_folder.trim().is_empty() {
            self.cfg.category_folder(&category)
        } else {
            PathBuf::from(&self.add_folder)
        };
        let mut item = Item::new(
            self.next_id,
            &url,
            &category,
            folder,
            "Main download queue",
        );
        self.next_id += 1;
        item.description = self.add_desc.clone();
        let start_now = !self.add_start_later;
        item.set_status(Status::Queued);
        let id = item.id;
        self.items.push(Arc::new(item));
        self.selected = Some(id);
        self.note(format!("{} added to the list", file_name_from_url(&url)));
        if start_now {
            self.start_item(id);
        }
    }

    pub fn start_item(&mut self, id: u64) {
        if let Some(item) = self.items.iter().find(|i| i.id == id) {
            let st = item.status();
            if st.is_active() || st == Status::Complete {
                return;
            }
            engine::start(item.clone(), self.cfg.clone(), self.limiter.clone());
        }
    }

    pub fn stop_item(&mut self, id: u64) {
        if let Some(item) = self.items.iter().find(|i| i.id == id) {
            engine::stop(item);
        }
    }

    fn delete_item(&mut self, id: u64) {
        if let Some(item) = self.items.iter().find(|i| i.id == id) {
            engine::stop(item);
        }
        self.items.retain(|i| i.id != id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.note("Removed from the list (the file on disk is kept)");
    }

    fn selected_id(&self) -> Option<u64> {
        self.selected.filter(|id| self.items.iter().any(|i| i.id == *id))
    }

    fn start_queue(&mut self) {
        self.queue_running = true;
        self.pump_queue();
        self.note("Queue processing started");
    }

    fn stop_queue(&mut self) {
        self.queue_running = false;
        self.note("Queue processing stopped");
    }

    fn pump_queue(&mut self) {
        if !self.queue_running {
            return;
        }
        let mut active = self
            .items
            .iter()
            .filter(|i| i.status().is_active() && i.queue == "Main download queue")
            .count() as u32;
        let max = self.cfg.max_simultaneous.max(1);
        for item in self.items.clone() {
            if active >= max {
                break;
            }
            if item.queue == "Main download queue" && item.status() == Status::Queued {
                engine::start(item.clone(), self.cfg.clone(), self.limiter.clone());
                active += 1;
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if self.last_tick.elapsed() < Duration::from_millis(250) {
            return;
        }
        let dt = self.last_tick.elapsed().as_secs_f64().max(0.001);
        self.last_tick = Instant::now();
        let mut total = 0u64;
        for item in &self.items {
            let done = item.done();
            let entry = self.rates.entry(item.id).or_insert((done, Instant::now()));
            let delta = done.saturating_sub(entry.0) as f64;
            entry.0 = done;
            entry.1 = Instant::now();
            let rate = (delta / dt) as u64;
            if item.status().is_active() {
                let smoothed = (item.rate() as f64 * 0.6 + rate as f64 * 0.4) as u64;
                item.shared.rate_bps.store(smoothed, Ordering::Relaxed);
                total += smoothed;
            } else if item.status() == Status::Complete {
                item.shared.rate_bps.store(0, Ordering::Relaxed);
            }
        }
        self.total_speed = total;
        self.pump_queue();
        self.check_scheduler();

        if self.last_save.elapsed() > Duration::from_secs(3) {
            self.last_save = Instant::now();
            save_list(&self.items);
            self.cfg.save();
        }
        if self.items.iter().any(|i| i.status().is_active()) {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    fn check_scheduler(&mut self) {
        let sched = self.cfg.scheduler.clone();
        if !sched.enabled {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let days = secs / 86400;
        let rem = secs % 86400;
        let hour = rem / 3600;
        let minute = (rem % 3600) / 60;
        // 1970-01-01 was a Thursday.
        let weekday = ((days + 4) % 7) as usize;
        let stamp = format!("{}-{}", days, hour);
        if hour as u32 == sched.hour
            && minute as u32 == sched.minute
            && sched.days[weekday]
            && self.schedule_fired_date != stamp
        {
            self.schedule_fired_date = stamp;
            if sched.start_queue {
                self.start_queue();
            }
        }
    }

    fn visible(&self) -> Vec<Arc<Item>> {
        self.items
            .iter()
            .filter(|i| match &self.filter {
                None | Some(Filter::All) => true,
                Some(Filter::Category(c)) => &i.category == c,
                Some(Filter::Queue(q)) => &i.queue == q,
            })
            .cloned()
            .collect()
    }

    fn category_counts(&self, name: &str) -> usize {
        self.items.iter().filter(|i| i.category == name).count()
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

const COL_SIZE: f32 = 92.0;
const COL_STATUS: f32 = 160.0;
const COL_RATE: f32 = 100.0;
const COL_ETA: f32 = 86.0;
const COL_DESC: f32 = 192.0;
const COL_Q: f32 = 30.0;
/// Space kept free on the right of every row for the scrollbar and margins.
const ROW_SLACK: f32 = 20.0;
const ROW_H: f32 = 21.0;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        self.apply_style(&ctx);

        // In picture mode the window must keep drawing while it is not
        // focused, take about 120 frames, then hand the pixels to the caller.
        if let Some(shot) = &mut self.shot {
            shot.frames += 1;
            ctx.request_repaint();
            if shot.frames >= 120 && !shot.requested {
                shot.requested = true;
                let path = shot.path.clone();
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |image| {
                    save_png(&path, &image);
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx2.request_repaint();
                });
            }
        }

        egui::Panel::top("menubar")
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(240, 240, 240)))
            .show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(236, 236, 236))
                    .inner_margin(egui::Margin::symmetric(4, 3)),
            )
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(240, 240, 240))
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("tree")
            .resizable(true)
            .default_size(198.0)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(250, 250, 250))
                    .inner_margin(egui::Margin::symmetric(6, 4)),
            )
            .show(ui, |ui| self.side_tree(ui));
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(egui::Color32::WHITE))
            .show(ui, |ui| self.list(ui));

        if self.show_add {
            self.add_dialog(&ctx);
        }
        if self.show_options {
            self.options_dialog(&ctx);
        }
        if self.show_scheduler {
            self.scheduler_dialog(&ctx);
        }
    }
}

fn save_png(path: &PathBuf, image: &egui::ColorImage) {
    let size = image.resolution();
    let (w, h) = (size[0], size[1]);
    let raw = image.as_raw().to_vec();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match image::RgbaImage::from_raw(w as u32, h as u32, raw) {
        Some(rgba) => match rgba.save(path) {
            Ok(()) => println!("screenshot saved to {}", path.display()),
            Err(e) => eprintln!("screenshot failed: {e}"),
        },
        None => eprintln!("screenshot failed: bad image buffer"),
    }
}

impl App {
    fn apply_style(&self, ctx: &egui::Context) {
        ctx.set_theme(egui::ThemePreference::Light);
        ctx.all_styles_mut(|style| {
            style.visuals.panel_fill = egui::Color32::from_rgb(240, 240, 240);
            style.visuals.window_fill = egui::Color32::from_rgb(240, 240, 240);
            style.visuals.extreme_bg_color = egui::Color32::WHITE;
            style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(214, 226, 245);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(51, 94, 168);
            style.visuals.selection.stroke.color = egui::Color32::WHITE;
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
            style.spacing.button_padding = egui::vec2(7.0, 3.0);
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.menu_button("Tasks", |ui| {
                if ui.button("Add URL...").clicked() {
                    self.open_add();
                    ui.close();
                }
                if ui.button("Resume").clicked() {
                    if let Some(id) = self.selected_id() {
                        self.start_item(id);
                    }
                    ui.close();
                }
                if ui.button("Stop").clicked() {
                    if let Some(id) = self.selected_id() {
                        self.stop_item(id);
                    }
                    ui.close();
                }
                if ui.button("Stop All").clicked() {
                    for item in self.items.clone() {
                        engine::stop(&item);
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Start Queue").clicked() {
                    self.start_queue();
                    ui.close();
                }
                if ui.button("Stop Queue").clicked() {
                    self.stop_queue();
                    ui.close();
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Downloads", |ui| {
                if ui.button("Start").clicked() {
                    if let Some(id) = self.selected_id() {
                        self.start_item(id);
                    }
                    ui.close();
                }
                if ui.button("Stop").clicked() {
                    if let Some(id) = self.selected_id() {
                        self.stop_item(id);
                    }
                    ui.close();
                }
                if ui.button("Delete from list").clicked() {
                    if let Some(id) = self.selected_id() {
                        self.delete_item(id);
                    }
                    ui.close();
                }
                if ui.button("Open folder").clicked() {
                    if let Some(item) = self.selected_item() {
                        open_path(&item.folder);
                    }
                    ui.close();
                }
            });
            ui.menu_button("Options", |ui| {
                if ui.button("Options...").clicked() {
                    self.show_options = true;
                    ui.close();
                }
                if ui.button("Scheduler...").clicked() {
                    self.show_scheduler = true;
                    ui.close();
                }
            });
            ui.menu_button("Help", |ui| {
                ui.label("Same core features as the original download manager.");
                ui.label("Multi-connection download, resume, queues, scheduler.");
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if tool_button(ui, "Add URL").clicked() {
                self.open_add();
            }
            ui.separator();
            if tool_button(ui, "Resume").clicked() {
                if let Some(id) = self.selected_id() {
                    self.start_item(id);
                }
            }
            if tool_button(ui, "Stop").clicked() {
                if let Some(id) = self.selected_id() {
                    self.stop_item(id);
                }
            }
            if tool_button(ui, "Stop All").clicked() {
                for item in self.items.clone() {
                    engine::stop(&item);
                }
                self.note("All transfers stopped");
            }
            if tool_button(ui, "Delete").clicked() {
                if let Some(id) = self.selected_id() {
                    self.delete_item(id);
                }
            }
            ui.separator();
            if tool_button(ui, "Options...").clicked() {
                self.show_options = true;
            }
            if tool_button(ui, "Scheduler...").clicked() {
                self.show_scheduler = true;
            }
            ui.separator();
            if self.queue_running {
                if tool_button(ui, "Stop Queue").clicked() {
                    self.stop_queue();
                }
            } else if tool_button(ui, "Start Queue").clicked() {
                self.start_queue();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let limit = self.cfg.effective_speed_limit();
                let text = if limit == 0 {
                    "Speed limit: off".to_string()
                } else {
                    format!("Speed limit: {}/sec", format_size(limit))
                };
                ui.label(egui::RichText::new(text).size(12.0).weak());
            });
        });
    }

    fn side_tree(&mut self, ui: &mut egui::Ui) {
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("CATEGORIES")
                .size(11.0)
                .strong()
                .color(egui::Color32::from_rgb(90, 90, 90)),
        );
        ui.add_space(2.0);
        let cats: Vec<String> = self.cfg.categories.iter().map(|c| c.name.clone()).collect();
        if ui
            .selectable_label(*self.filter.as_ref().unwrap_or(&Filter::All) == Filter::All, "  All downloads")
            .clicked()
        {
            self.filter = Some(Filter::All);
        }
        for name in cats {
            let count = self.category_counts(&name);
            let label = if count > 0 {
                format!("  {}  ({})", name, count)
            } else {
                format!("  {}", name)
            };
            let sel = *self.filter.as_ref().unwrap_or(&Filter::All) == Filter::Category(name.clone());
            if ui.selectable_label(sel, label).clicked() {
                self.filter = Some(Filter::Category(name));
            }
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("QUEUES")
                .size(11.0)
                .strong()
                .color(egui::Color32::from_rgb(90, 90, 90)),
        );
        ui.add_space(2.0);
        for q in ["Main download queue", "Synchronization queue"] {
            let n = self.items.iter().filter(|i| i.queue == q).count();
            let label = format!("  {}  ({})", q, n);
            let sel = *self.filter.as_ref().unwrap_or(&Filter::All) == Filter::Queue(q.to_string());
            if ui.selectable_label(sel, label).clicked() {
                self.filter = Some(Filter::Queue(q.to_string()));
            }
        }
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!("Files at a time: {}", self.cfg.max_simultaneous))
                .size(11.5)
                .weak(),
        );
        ui.label(
            egui::RichText::new(format!("Connections: {}", self.cfg.connections()))
                .size(11.5)
                .weak(),
        );
        ui.label(
            egui::RichText::new(format!("Save to: {}", shorten(&self.cfg.download_dir, 24)))
                .size(11.5)
                .weak(),
        );
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        self.header_row(ui);
        ui.separator();
        let rows = self.visible();
        let mut clicked: Option<u64> = None;
        let mut dbl: Option<u64> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("No downloads in this folder yet")
                                .size(13.0)
                                .weak(),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Press \"Add URL\" to start a download.")
                                .size(12.0)
                                .weak(),
                        );
                    });
                    return;
                }
                for (idx, item) in rows.iter().enumerate() {
                    let sel = self.selected == Some(item.id);
                    let resp = self.row(ui, item, sel, idx % 2 == 1);
                    if resp.clicked() {
                        clicked = Some(item.id);
                    }
                    if resp.double_clicked() {
                        dbl = Some(item.id);
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Resume").clicked() {
                            self.start_item(item.id);
                            ui.close();
                        }
                        if ui.button("Stop").clicked() {
                            self.stop_item(item.id);
                            ui.close();
                        }
                        if ui.button("Open folder").clicked() {
                            open_path(&item.folder);
                            ui.close();
                        }
                        if ui.button("Delete from list").clicked() {
                            self.delete_item(item.id);
                            ui.close();
                        }
                    });
                }
            });
        if let Some(id) = clicked {
            self.selected = Some(id);
        }
        if let Some(id) = dbl {
            self.start_item(id);
        }
    }

    fn header_row(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_width();
        let name_w = (full - COL_SIZE - COL_STATUS - COL_RATE - COL_ETA - COL_DESC - COL_Q
            - ROW_SLACK)
            .max(200.0);
        ui.horizontal(|ui| {
            ui.set_height(20.0);
            let font = egui::FontId::proportional(12.0);
            let color = egui::Color32::from_rgb(60, 60, 60);
            let h = |ui: &mut egui::Ui, w: f32, text: &str, right: bool| {
                let layout = if right {
                    egui::Layout::right_to_left(egui::Align::Center)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.allocate_ui_with_layout(egui::vec2(w, 20.0), layout, |ui| {
                    ui.label(egui::RichText::new(text).font(font.clone()).color(color));
                });
            };
            h(ui, name_w, "File Name", false);
            h(ui, COL_SIZE, "Size", true);
            h(ui, COL_STATUS, "Status", false);
            h(ui, COL_RATE, "Transfer rate", true);
            h(ui, COL_ETA, "Time left", true);
            h(ui, COL_DESC, "Description", false);
            h(ui, COL_Q, "Q", false);
        });
    }

    fn row(
        &self,
        ui: &mut egui::Ui,
        item: &Arc<Item>,
        selected: bool,
        alt: bool,
    ) -> egui::Response {
        let full = ui.available_width();
        let name_w = (full - COL_SIZE - COL_STATUS - COL_RATE - COL_ETA - COL_DESC - COL_Q
            - ROW_SLACK)
            .max(200.0);
        let fill = if selected {
            egui::Color32::from_rgb(51, 94, 168)
        } else if alt {
            egui::Color32::from_rgb(247, 249, 252)
        } else {
            egui::Color32::WHITE
        };
        let text_color = if selected {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(30, 30, 30)
        };
        let frame = egui::Frame::new()
            .fill(fill)
            .inner_margin(egui::Margin::symmetric(3, 1));
        let inner = frame.show(ui, |ui| {
            ui.set_height(ROW_H);
            ui.horizontal(|ui| {
                let font = egui::FontId::proportional(12.5);
                let cell = |ui: &mut egui::Ui,
                            w: f32,
                            text: String,
                            color: egui::Color32,
                            right: bool| {
                    let layout = if right {
                        egui::Layout::right_to_left(egui::Align::Center)
                    } else {
                        egui::Layout::left_to_right(egui::Align::Center)
                    };
                    ui.allocate_ui_with_layout(egui::vec2(w, ROW_H), layout, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).font(font.clone()).color(color))
                                .truncate(),
                        );
                    });
                };
                let status = item.status();
                let status_text = match status {
                    Status::Downloading => format!(
                        "Downloading {:.0}% ({})",
                        item.progress() * 100.0,
                        item.connections().max(1)
                    ),
                    Status::Connecting => "Connecting...".to_string(),
                    Status::Queued => "Queued".to_string(),
                    Status::Stopped => "Stopped".to_string(),
                    Status::Complete => "Complete".to_string(),
                    Status::Failed => {
                        let err = item.shared.error.lock().unwrap().clone().unwrap_or_default();
                        format!("Error: {}", shorten(&err, 24))
                    }
                };
                cell(ui, name_w, item.file_name.clone(), text_color, false);
                cell(ui, COL_SIZE, format_size(item.total()), text_color, true);
                let status_color = match status {
                    Status::Failed => egui::Color32::from_rgb(170, 40, 30),
                    Status::Complete => egui::Color32::from_rgb(20, 110, 40),
                    _ if selected => text_color,
                    _ => egui::Color32::from_rgb(20, 60, 120),
                };
                cell(ui, COL_STATUS, status_text, status_color, false);
                cell(ui, COL_RATE, format_rate(item.rate()), text_color, true);
                let eta = if item.rate() > 0 && status.is_active() {
                    let remaining = item.total().saturating_sub(item.done()) as f64;
                    format_eta(remaining / item.rate() as f64)
                } else {
                    String::new()
                };
                cell(ui, COL_ETA, eta, text_color, true);
                cell(ui, COL_DESC, item.description.clone(), text_color, false);
                let q = if item.queue == "Main download queue" { "Q" } else { "S" };
                cell(ui, COL_Q, q.to_string(), text_color, false);
            });
        });
        let rect = inner.response.rect;
        let resp = ui.interact(
            rect,
            ui.make_persistent_id(("row", item.id)),
            egui::Sense::click(),
        );
        if status_active_progress(item) {
            // A thin progress line under the row, like a transfer bar.
            let p = item.progress();
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left(), rect.bottom() - 2.0),
                egui::vec2(rect.width() * p, 2.0),
            );
            ui.painter()
                .rect_filled(bar, 0.0, egui::Color32::from_rgb(90, 150, 230));
        }
        resp
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let active = self.items.iter().filter(|i| i.status().is_active()).count();
            let queued = self.items.iter().filter(|i| i.status() == Status::Queued).count();
            ui.label(
                egui::RichText::new(format!(
                    "{} downloads - {} active, {} queued",
                    self.items.len(),
                    active,
                    queued
                ))
                .size(12.0),
            );
            ui.separator();
            if let Some((msg, when)) = &self.message {
                if when.elapsed() < Duration::from_secs(8) {
                    ui.label(egui::RichText::new(msg).size(12.0).weak());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let live: u64 = self
                    .items
                    .iter()
                    .filter(|i| i.status().is_active())
                    .map(|i| i.rate())
                    .sum();
                let speed = live.max(self.total_speed);
                ui.label(
                    egui::RichText::new(format!(
                        "Total speed: {}",
                        if speed == 0 {
                            "0 KB/sec".to_string()
                        } else {
                            format_rate(speed)
                        }
                    ))
                    .size(12.0),
                );
                ui.separator();
                let q = if self.queue_running { "Queue running" } else { "Queue stopped" };
                ui.label(egui::RichText::new(q).size(12.0).weak());
            });
        });
    }

    // -- dialogs ------------------------------------------------------------

    fn open_add(&mut self) {
        self.show_add = true;
        self.add_url.clear();
        self.add_desc.clear();
        self.add_category = "General".into();
        self.add_folder = self.cfg.download_dir.clone();
        self.add_start_later = false;
    }

    fn add_dialog(&mut self, ctx: &egui::Context) {
        let mut open = self.show_add;
        let mut submit = false;
        egui::Window::new("Add URL")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                egui::Grid::new("add_grid")
                    .num_columns(2)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("URL:");
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.add_url)
                                .hint_text("https://example.com/file.zip")
                                .desired_width(330.0),
                        );
                        if self.add_url.chars().count() > 5 {
                            let guess = category_for(&self.cfg.categories, &self.add_url);
                            if self.add_category == "General" && guess != "General" {
                                self.add_category = guess;
                                self.add_folder = self
                                    .cfg
                                    .category_folder(&self.add_category)
                                    .display()
                                    .to_string();
                            }
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submit = true;
                        }
                        ui.end_row();

                        ui.label("Save to:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.add_folder).desired_width(330.0),
                        );
                        ui.end_row();

                        ui.label("Category:");
                        let cats: Vec<String> =
                            self.cfg.categories.iter().map(|c| c.name.clone()).collect();
                        egui::ComboBox::from_id_salt("cat_pick")
                            .selected_text(self.add_category.clone())
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for c in cats {
                                    if ui
                                        .selectable_value(
                                            &mut self.add_category,
                                            c.clone(),
                                            c.clone(),
                                        )
                                        .clicked()
                                    {
                                        self.add_folder =
                                            self.cfg.category_folder(&c).display().to_string();
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label("Description:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.add_desc)
                                .desired_width(330.0),
                        );
                        ui.end_row();

                        ui.label("");
                        ui.checkbox(&mut self.add_start_later, "Start download later (add to queue)");
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("OK").clicked() {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_add = false;
                        }
                    });
                });
            });
        if submit {
            let url = self.add_url.clone();
            self.show_add = false;
            self.add_download(url);
        } else if !open {
            self.show_add = false;
        }
    }

    fn options_dialog(&mut self, ctx: &egui::Context) {
        let mut open = self.show_options;
        egui::Window::new("Options")
            .open(&mut open)
            .collapsible(false)
            .default_width(540.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (i, name) in ["Connections and Limits", "File Types", "Save To"].iter().enumerate() {
                        if ui.selectable_label(self.opt_tab == i, *name).clicked() {
                            self.opt_tab = i;
                        }
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(460.0)
                    .show(ui, |ui| {
                match self.opt_tab {
                    0 => {
                        egui::Grid::new("conn_grid")
                            .num_columns(2)
                            .spacing([12.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Default max. conn. number:");
                                ui.add(
                                    egui::DragValue::new(&mut self.cfg.max_connections).range(1..=32),
                                );
                                ui.end_row();
                                ui.label("Max. connections number for a server:");
                                ui.add(
                                    egui::DragValue::new(&mut self.cfg.max_connections_per_server)
                                        .range(1..=32),
                                );
                                ui.end_row();
                                ui.label("Limits learned for servers:");
                                ui.horizontal(|ui| {
                                    let known = self.cfg.server_connection_caps.len();
                                    ui.label(
                                        egui::RichText::new(format!("{} remembered", known))
                                            .weak(),
                                    );
                                    if ui
                                        .add_enabled(known > 0, egui::Button::new("Forget"))
                                        .clicked()
                                    {
                                        self.cfg.forget_all_server_caps();
                                    }
                                });
                                ui.end_row();
                                ui.label("Connect timeout (seconds):");
                                ui.add(
                                    egui::DragValue::new(&mut self.cfg.connect_timeout_s)
                                        .range(30..=600),
                                );
                                ui.end_row();
                                ui.label("Inactivity timeout (seconds):");
                                ui.add(
                                    egui::DragValue::new(&mut self.cfg.idle_timeout_s)
                                        .range(5..=120),
                                );
                                ui.end_row();
                                ui.label("Connection restarts on timeout:");
                                ui.add(egui::DragValue::new(&mut self.cfg.max_retries).range(0..=10));
                                ui.end_row();
                                ui.label("Files downloaded at the same time:");
                                ui.add(
                                    egui::DragValue::new(&mut self.cfg.max_simultaneous).range(1..=16),
                                );
                                ui.end_row();
                                ui.label("Use the speed limiter:");
                                if ui
                                    .checkbox(&mut self.cfg.speed_limiter_on, "")
                                    .changed()
                                {
                                    self.limiter.set_limit(self.cfg.effective_speed_limit());
                                }
                                ui.end_row();
                                ui.label("Speed limit (KB/sec, 0 = no limit):");
                                let mut kbps = self.cfg.speed_limit_bps / 1024;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut kbps)
                                            .range(0..=1_000_000)
                                            .speed(1.0),
                                    )
                                    .changed()
                                {
                                    self.cfg.speed_limit_bps = kbps * 1024;
                                    self.limiter.set_limit(self.cfg.effective_speed_limit());
                                }
                                ui.end_row();
                            });
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(
                                "Please use a high number of connections with caution. Some servers may have specific limitations for a number of connections from one client.",
                            )
                            .size(11.0)
                            .weak(),
                        );
                    }
                    1 => {
                        ui.label("Automatically start downloading the following extensions:");
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut self.cfg.auto_start_types)
                                .desired_width(f32::INFINITY)
                                .desired_rows(8),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Type file extensions separated by space.").size(11.0).weak(),
                        );
                    }
                    _ => {
                        ui.label("Default download directory:");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.cfg.download_dir)
                                    .desired_width(340.0),
                            );
                            if ui.button("Use").clicked() {
                                let base = self.cfg.download_dir.clone();
                                for c in &mut self.cfg.categories {
                                    c.folder = format!("{}/{}", base.trim_end_matches(['/', '\\']), c.name);
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label("Automatically put in this category the following file types:");
                        ui.add_space(4.0);
                        egui::Grid::new("cat_grid")
                            .num_columns(3)
                            .striped(true)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                ui.strong("Category");
                                ui.strong("Folder");
                                ui.strong("File types");
                                ui.end_row();
                                for c in &mut self.cfg.categories {
                                    ui.label(&c.name);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut c.folder).desired_width(150.0),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut c.mask).desired_width(220.0),
                                    );
                                    ui.end_row();
                                }
                            });
                    }
                }
                    });
            });
        if !open {
            self.show_options = false;
            self.cfg.save();
            self.limiter.set_limit(self.cfg.effective_speed_limit());
        }
    }

    fn scheduler_dialog(&mut self, ctx: &egui::Context) {
        let mut open = self.show_scheduler;
        egui::Window::new("Scheduler")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.checkbox(&mut self.cfg.scheduler.enabled, "Schedule the queue");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Start at:");
                    ui.add(egui::DragValue::new(&mut self.cfg.scheduler.hour).range(0..=23));
                    ui.label(":");
                    ui.add(egui::DragValue::new(&mut self.cfg.scheduler.minute).range(0..=59));
                });
                ui.add_space(4.0);
                ui.label("Days of week:");
                ui.horizontal_wrapped(|ui| {
                    let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                    for (i, name) in names.iter().enumerate() {
                        ui.checkbox(&mut self.cfg.scheduler.days[i], *name);
                    }
                });
                ui.add_space(6.0);
                ui.checkbox(&mut self.cfg.scheduler.start_queue, "Start the queue at this time");
                ui.checkbox(
                    &mut self.cfg.scheduler.exit_when_done,
                    "Exit when the queue is finished",
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("The program has to be running at the chosen time.")
                        .size(11.0)
                        .weak(),
                );
            });
        if !open {
            self.show_scheduler = false;
            self.cfg.save();
            // A queue's schedule also lands in `Scheduler\q_<n>.dt` as a space
            // separated list of numbers, the file the original reads back.
            self.cfg.write_queue_schedules();
        }
    }

    fn selected_item(&self) -> Option<Arc<Item>> {
        let id = self.selected_id()?;
        self.items.iter().find(|i| i.id == id).cloned()
    }
}

fn status_active_progress(item: &Item) -> bool {
    item.status().is_active() && item.total() > 0
}

fn tool_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let b = ui.add(
        egui::Button::new(egui::RichText::new(text).size(12.5))
            .min_size(egui::vec2(0.0, 24.0))
            .fill(egui::Color32::from_rgb(246, 246, 246)),
    );
    b
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}...", head.trim_end())
}

pub fn open_path(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}
