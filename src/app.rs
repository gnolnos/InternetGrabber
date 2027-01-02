// What the program does between the window and the engine: the list, the
// queues, the scheduler, the clipboard, and saving.

use crate::dialogs::{Dialog, Info, Kind};
use crate::engine::{self, Job, Net, Outcome, Run};
use crate::lang::{t, tf};
use crate::model::*;
use chrono::{Datelike, NaiveDateTime, Timelike};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Debug)]
pub enum Filter {
    All(Option<String>),
    Unfinished(Option<String>),
    Finished(Option<String>),
    Queue(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Due {
    Start,
    Stop,
}

/// What a queue's schedule asks for in this minute.
pub fn due(q: &Queue, now: NaiveDateTime) -> Option<Due> {
    let minute = (now.hour(), now.minute());
    let day = now.weekday().num_days_from_sunday() as usize;
    if q.stop_on && q.stop == minute {
        return Some(Due::Stop);
    }
    let today = if q.once && !q.periodic {
        q.once_date == now.format("%Y-%m-%d").to_string()
    } else {
        q.days[day]
    };
    (q.start_on && today && q.start == minute).then_some(Due::Start)
}

pub struct Shot {
    pub path: PathBuf,
    pub frames: u32,
    pub asked: bool,
}

pub struct App {
    pub ctx: egui::Context,
    pub set: Settings,
    pub items: Vec<Item>,
    next_id: u64,
    pub selected: BTreeSet<u64>,
    pub anchor: Option<u64>,
    pub filter: Filter,
    pub closed: BTreeSet<u8>,
    pub running: BTreeSet<u32>,
    /// Files of a synchronization queue still to be compared in this round.
    to_check: BTreeSet<u64>,
    /// Files the person stopped while their queue goes on.
    held: BTreeSet<u64>,
    queue_started: HashMap<u32, Instant>,
    fired: HashMap<u32, String>,
    pub dialogs: Vec<Dialog>,
    next_dialog: u64,
    pub find: (String, String, bool, bool),
    pub note: String,
    /// Sample rows for a picture: nothing is loaded, saved or downloaded.
    pub preview: bool,
    pub shot: Option<Shot>,
    pub dirty: bool,
    last_tick: Instant,
    last_save: Instant,
    clipboard: Option<arboard::Clipboard>,
    clip_seen: String,
    pub shut_down_after_exit: bool,
    /// The small proxy that keeps video a browser plays, while it runs.
    pub catch: Option<crate::capture::Sniffer>,
}

impl App {
    pub fn new(ctx: egui::Context, set: Settings, items: Vec<Item>, preview: bool, shot: Option<PathBuf>) -> Self {
        let mut app = Self {
            ctx,
            next_id: items.iter().map(|i| i.id).max().unwrap_or(0) + 1,
            items,
            set,
            selected: BTreeSet::new(),
            anchor: None,
            filter: Filter::All(None),
            closed: BTreeSet::from([1, 2]),
            running: BTreeSet::new(),
            to_check: BTreeSet::new(),
            held: BTreeSet::new(),
            queue_started: HashMap::new(),
            fired: HashMap::new(),
            dialogs: Vec::new(),
            next_dialog: 1,
            find: Default::default(),
            note: String::new(),
            preview,
            shot: shot.map(|path| Shot { path, frames: 0, asked: false }),
            dirty: false,
            last_tick: Instant::now(),
            last_save: Instant::now(),
            clipboard: None,
            clip_seen: String::new(),
            shut_down_after_exit: false,
            catch: None,
        };
        if !preview {
            app.clip_seen = app.clipboard_text();
            let ids: Vec<u32> = app.set.queues.iter().filter(|q| q.start_on_launch).map(|q| q.id).collect();
            ids.into_iter().for_each(|q| app.start_queue(q));
        }
        app
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
    pub fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn open(&mut self, kind: Kind) {
        let id = self.next_dialog;
        self.next_dialog += 1;
        self.dialogs.push(Dialog { id, kind });
    }
    /// Starts the little proxy that keeps the video a browser plays.
    /// The port the original's list of catches keeps coming back on is ours
    /// to choose; 8090 unless it is taken, then any free one.
    pub fn catch_start(&mut self) -> Result<u16, String> {
        if let Some(s) = &self.catch {
            if s.running() {
                return Ok(s.port);
            }
        }
        let folder = self.set.download_dir.join("FLV");
        let started = crate::capture::Sniffer::start(crate::capture::PORT, folder.clone())
            .or_else(|_| crate::capture::Sniffer::start(0, folder));
        match started {
            Ok(s) => {
                let port = s.port;
                self.catch = Some(s);
                Ok(port)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn catch_stop(&mut self) {
        if let Some(s) = &self.catch {
            s.halt();
        }
        self.catch = None;
    }

    /// Puts text on the clipboard, for the proxy address.
    pub fn copy_text(&mut self, text: &str) {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        if let Some(c) = self.clipboard.as_mut() {
            let _ = c.set_text(text.to_string());
        }
    }

    /// Opens the window that catches video.
    pub fn open_video(&mut self) {
        self.open(Kind::Video(Box::new(crate::dialogs::Video::default())));
    }

    pub fn message(&mut self, title: &str, text: impl Into<String>) {
        self.open(Kind::Message { title: title.into(), text: text.into() });
    }

    pub fn clipboard_text(&mut self) -> String {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard
            .as_mut()
            .and_then(|c| c.get_text().ok())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    // -- adding ------------------------------------------------------------

    fn net(&self) -> Net {
        let proxy = self.set.proxy.trim();
        Net {
            user_agent: self.set.user_agent.clone(),
            proxy: (self.set.proxy_on && !proxy.is_empty()).then(|| proxy.to_string()),
            connect_timeout: self.set.connect_timeout_s,
            idle_timeout: self.set.idle_timeout_s,
            retries: self.set.max_retries,
        }
    }

    pub fn job(&self, item: &Item) -> Job {
        Job {
            url: item.url.clone(),
            folder: item.folder.clone(),
            file_name: item.file_name.clone(),
            login: item.login.clone(),
            password: item.password.clone(),
            referer: item.referer.clone(),
            cookie: item.cookie.clone(),
            net: Net {
                user_agent: if item.user_agent.is_empty() { self.set.user_agent.clone() } else { item.user_agent.clone() },
                ..self.net()
            },
            connections: self.set.connections_for(&item.url),
            segments: item.segments.clone(),
            total: item.total,
            etag: item.etag.clone(),
            last_modified: item.last_modified.clone(),
            overwrite: item.overwrite,
            server_date: self.set.server_date,
            only_if_changed: false,
        }
    }

    /// An address the person gave: ask about it, or take it straight away.
    pub fn new_url(&mut self, url: &str, login: String, password: String) {
        let url = url.trim().to_string();
        if !is_url(&url) {
            self.message(t("Add URL"), t("Type an address that starts with http:// or https://"));
            return;
        }
        let info = Info::new(self, url, login, password);
        self.offer(info);
    }

    /// Links from a browser or from a second start of the program.
    fn take_in(&mut self, mut what: Incoming) {
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        what.links.retain(|l| is_url(&l.url));
        if what.links.len() > 1 {
            self.open(Kind::Links { rows: what.links.into_iter().map(|l| (true, l.url)).collect() });
        } else if let Some(link) = what.links.pop() {
            let info = Info::from_link(self, link, what.user_agent);
            self.offer(info);
        }
    }

    fn offer(&mut self, info: Info) {
        if let Some(old) = self.items.iter().find(|i| i.url == info.url).map(|i| i.id) {
            if self.set.duplicate == Duplicate::Ask {
                self.open(Kind::Duplicate { old, info: Box::new(info), choice: Duplicate::Number, keep: false });
            } else {
                self.add_duplicate(old, info, self.set.duplicate);
            }
            return;
        }
        self.new_info(info);
    }

    pub fn new_info(&mut self, info: Info) {
        if self.set.show_file_info {
            self.open(Kind::Info(Box::new(info)));
        } else {
            self.accept(info, true);
        }
    }

    pub fn add_duplicate(&mut self, old: u64, mut info: Info, choice: Duplicate) {
        match choice {
            Duplicate::Resume => {
                if self.item(old).is_some_and(|i| i.complete) {
                    self.open(Kind::Complete { item: old });
                } else {
                    self.start_and_show(old);
                }
            }
            Duplicate::Overwrite => {
                info.overwrite = true;
                self.new_info(info);
            }
            _ => self.new_info(info),
        }
    }

    /// Whether a name in a folder is used by a file or by another download.
    pub fn taken(&self, folder: &Path, name: &str, overwrite: bool) -> bool {
        let same = |i: &Item| i.folder == folder && i.file_name.eq_ignore_ascii_case(name);
        if overwrite {
            self.items.iter().any(|i| same(i) && !i.complete)
        } else {
            folder.join(name).exists() || part_path(folder, name).exists() || self.items.iter().any(same)
        }
    }

    /// Puts a download in the list; starts it or leaves it for a queue.
    pub fn accept(&mut self, info: Info, start: bool) -> u64 {
        let path = PathBuf::from(info.path.trim());
        let name = clean_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf);
        let folder = folder.unwrap_or_else(|| self.set.folder_for(&info.category));
        if info.remember {
            if let Some(c) = self.set.categories.iter_mut().find(|c| c.name == info.category) {
                c.folder = folder.clone();
            }
            self.save_settings();
        }
        let id = self.next_id;
        self.next_id += 1;
        let file_name = numbered_name(&name, |n| self.taken(&folder, n, info.overwrite));
        self.items.push(Item {
            id,
            url: info.url,
            file_name,
            folder,
            category: info.category,
            description: info.description,
            login: info.login,
            password: info.password,
            referer: info.referer,
            cookie: info.cookie,
            user_agent: info.user_agent,
            overwrite: info.overwrite,
            total: info.total,
            queue: if start { None } else { Some(MAIN_QUEUE) },
            added: now(),
            ..Default::default()
        });
        self.dirty = true;
        self.selected = BTreeSet::from([id]);
        if start {
            self.start_and_show(id);
        }
        id
    }

    pub fn add_many(&mut self, urls: Vec<String>) {
        let count = urls.len();
        for url in urls {
            let info = Info::new(self, url, String::new(), String::new());
            self.accept(info, false);
        }
        self.note = tf("{} files were added to the queue", &[&count]);
    }

    // -- starting and stopping ---------------------------------------------

    pub fn start(&mut self, id: u64, by_queue: bool, check_only: bool) {
        if self.preview {
            return;
        }
        let Some(item) = self.item(id) else { return };
        if item.active() || (item.complete && !check_only) {
            return;
        }
        let mut job = self.job(item);
        job.only_if_changed = check_only;
        let limit = self.limit_of(item);
        let ctx = self.ctx.clone();
        let run = engine::start(job, limit, move || ctx.request_repaint());
        self.held.remove(&id);
        let item = self.item_mut(id).unwrap();
        item.run = Some(run);
        item.last_done = if check_only { 0 } else { item.segments.iter().map(|s| s.done).sum() };
        item.rate = 0.0;
        item.error.clear();
        item.last_try = now();
        item.started_by_queue = by_queue;
        self.dirty = true;
    }

    pub fn start_and_show(&mut self, id: u64) {
        self.start(id, false, false);
        let shown = |d: &Dialog| matches!(&d.kind, Kind::Progress { item, .. } if *item == id);
        if !self.dialogs.iter().any(shown) {
            self.open(Kind::Progress { item: id, tab: 0, details: true, exit: false, off: false });
        }
    }

    pub fn limit_of(&self, item: &Item) -> u64 {
        let kb = if item.limit_on {
            item.limit_kb
        } else if self.set.limiter_on {
            self.set.limiter_kb
        } else {
            0
        };
        kb as u64 * 1024
    }

    pub fn update_limits(&self) {
        for i in &self.items {
            if let Some(run) = &i.run {
                run.limit.store(self.limit_of(i), std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    pub fn stop(&mut self, id: u64) {
        let Some(item) = self.item_mut(id) else { return };
        if let Some(run) = item.run.take() {
            run.stop();
            if matches!(run.outcome(), Some(Outcome::Complete { .. } | Outcome::Unchanged)) {
                // It ended just now; `collect_finished` takes it from here.
                item.run = Some(run);
                return;
            }
            if !item.complete {
                run.copy_into(item);
            }
            item.rate = 0.0;
            if !item.limit_keep {
                item.limit_on = false;
            }
        }
        self.held.insert(id);
        self.dirty = true;
    }

    pub fn stop_all(&mut self) {
        self.running.clear();
        let ids: Vec<u64> = self.items.iter().filter(|i| i.active()).map(|i| i.id).collect();
        ids.into_iter().for_each(|id| self.stop(id));
    }

    pub fn remove(&mut self, ids: &[u64], files: bool) {
        for &id in ids {
            self.stop(id);
            let Some(item) = self.item(id) else { continue };
            if !item.complete {
                // Only ever this program's own unfinished file.
                let _ = std::fs::remove_file(item.part_path());
            } else if files {
                let _ = std::fs::remove_file(item.path());
            }
            self.items.retain(|i| i.id != id);
            self.selected.remove(&id);
            self.held.remove(&id);
        }
        self.dialogs.retain(|d| d.kind.item().is_none_or(|i| !ids.contains(&i)));
        self.dirty = true;
    }

    pub fn redownload(&mut self, id: u64) {
        self.stop(id);
        if let Some(i) = self.item_mut(id) {
            i.complete = false;
            i.overwrite = true;
            i.total = 0;
            i.segments.clear();
            i.error.clear();
        }
        self.start_and_show(id);
    }

    // -- queues ------------------------------------------------------------

    pub fn start_queue(&mut self, q: u32) {
        let Some(queue) = self.set.queue(q) else { return };
        let (periodic, name) = (queue.periodic, queue.name.clone());
        let mut any = false;
        for i in self.items.iter_mut().filter(|i| i.queue == Some(q)) {
            i.fails = 0;
            self.held.remove(&i.id);
            if i.complete && periodic {
                self.to_check.insert(i.id);
            }
            any |= !i.complete || periodic;
        }
        self.queue_started.insert(q, Instant::now());
        if any {
            self.running.insert(q);
            self.note = tf("Queue started: {}", &[&t_queue(&name)]);
        } else {
            self.note = tf("No files are waiting in this queue: {}", &[&t_queue(&name)]);
        }
    }

    pub fn stop_queue(&mut self, q: u32) {
        self.running.remove(&q);
        let ids: Vec<u64> = self
            .items
            .iter()
            .filter(|i| i.queue == Some(q) && i.active() && i.started_by_queue)
            .map(|i| i.id)
            .collect();
        ids.into_iter().for_each(|id| self.stop(id));
    }

    fn pump_queues(&mut self) {
        for q in self.running.clone() {
            let Some(queue) = self.set.queue(q).cloned() else {
                self.running.remove(&q);
                continue;
            };
            let mut active = self.items.iter().filter(|i| i.queue == Some(q) && i.active()).count() as u32;
            let mut waiting = false;
            let mut begin = Vec::new();
            for i in self.items.iter().filter(|i| i.queue == Some(q) && !i.active()) {
                if self.held.contains(&i.id) {
                    continue;
                }
                let check = i.complete;
                let gave_up = i.fails > if queue.retries_on { queue.retries } else { 0 };
                if (check && !self.to_check.contains(&i.id)) || gave_up {
                    continue;
                }
                waiting = true;
                // A file that failed waits a little before its next try.
                let ready = i.fails == 0 || now() - i.last_try >= 5;
                if ready && active < queue.files_at_once.max(1) {
                    begin.push((i.id, check));
                    active += 1;
                }
            }
            for (id, check) in begin {
                self.to_check.remove(&id);
                self.start(id, true, check);
            }
            if active == 0 && !waiting {
                self.running.remove(&q);
                self.note = tf("Queue finished: {}", &[&t_queue(&queue.name)]);
                if queue.open_on && !queue.open_file.trim().is_empty() {
                    open_path(Path::new(queue.open_file.trim()));
                }
                self.when_done(queue.exit_when_done, queue.turn_off);
            }
        }
    }

    pub fn when_done(&mut self, exit: bool, off: bool) {
        if exit || off {
            self.open(Kind::Countdown { off, until: Instant::now() + Duration::from_secs(30) });
        }
    }

    fn check_schedule(&mut self) {
        let now = chrono::Local::now().naive_local();
        let stamp = now.format("%Y-%m-%d %H:%M").to_string();
        for q in self.set.queues.clone() {
            if self.fired.get(&q.id) != Some(&stamp) {
                if let Some(what) = due(&q, now) {
                    self.fired.insert(q.id, stamp.clone());
                    match what {
                        Due::Start => self.start_queue(q.id),
                        Due::Stop => self.stop_queue(q.id),
                    }
                }
            }
            if q.periodic && q.every_on && !self.running.contains(&q.id) {
                let every = Duration::from_secs((q.every.0 as u64 * 60 + q.every.1 as u64).max(1) * 60);
                let last = *self.queue_started.entry(q.id).or_insert_with(Instant::now);
                if last.elapsed() >= every {
                    self.start_queue(q.id);
                }
            }
        }
    }

    // -- every frame -------------------------------------------------------

    pub fn tick(&mut self) {
        self.collect_finished();
        if self.preview {
            return;
        }
        let dt = self.last_tick.elapsed().as_secs_f64();
        if dt >= 0.5 {
            self.last_tick = Instant::now();
            for i in &mut self.items {
                if let Some(run) = &i.run {
                    let done = run.done();
                    let speed = done.saturating_sub(i.last_done) as f64 / dt;
                    i.rate = if i.rate == 0.0 { speed } else { i.rate * 0.7 + speed * 0.3 };
                    i.last_done = done;
                    if run.resumable().is_some() {
                        i.total = run.total();
                        i.resumable = run.resumable();
                    }
                }
            }
            self.pump_queues();
            self.check_schedule();
            self.watch_clipboard();
            for what in incoming() {
                self.take_in(what);
            }
        }
        let active = self.items.iter().any(|i| i.active());
        if (self.dirty || active) && self.last_save.elapsed() > Duration::from_secs(2) {
            self.last_save = Instant::now();
            self.dirty = false;
            save_items(&self.items);
        }
        self.ctx.request_repaint_after(Duration::from_millis(if active { 100 } else { 500 }));
    }

    fn collect_finished(&mut self) {
        let ended: Vec<(u64, Arc<Run>, Outcome)> = self
            .items
            .iter()
            .filter_map(|i| i.run.as_ref().and_then(|r| Some((i.id, r.clone(), r.outcome()?))))
            .collect();
        for (id, run, outcome) in ended {
            self.dirty = true;
            let periodic = self
                .item(id)
                .and_then(|i| i.queue)
                .and_then(|q| self.set.queue(q))
                .is_some_and(|q| q.periodic);
            let item = self.item_mut(id).unwrap();
            item.run = None;
            item.rate = 0.0;
            match outcome {
                Outcome::Complete { file_name } => {
                    run.copy_into(item);
                    item.total = run.total();
                    item.segments.clear();
                    item.file_name = file_name;
                    item.complete = true;
                    item.fails = 0;
                    if !periodic {
                        item.queue = None;
                    }
                    let by_queue = item.started_by_queue;
                    let mut after = (false, false);
                    self.dialogs.retain(|d| match &d.kind {
                        Kind::Progress { item, exit, off, .. } if *item == id => {
                            after = (*exit, *off);
                            false
                        }
                        _ => true,
                    });
                    if after.0 || after.1 {
                        self.when_done(after.0, after.1);
                    } else if self.set.show_complete && !by_queue {
                        self.open(Kind::Complete { item: id });
                    }
                }
                Outcome::Unchanged => item.fails = 0,
                Outcome::Failed(text) => {
                    if !item.complete {
                        run.copy_into(item);
                    }
                    item.error = text;
                    item.fails += 1;
                }
            }
        }
    }

    fn watch_clipboard(&mut self) {
        if !self.set.monitor_clipboard {
            return;
        }
        let text = self.clipboard_text();
        if text != self.clip_seen {
            self.clip_seen = text.clone();
            if is_url(&text) && self.set.is_auto_type(&name_from_url(&text)) {
                self.new_url(&text, String::new(), String::new());
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    pub fn save_settings(&self) {
        if !self.preview {
            self.set.save();
        }
    }

    pub fn close(&mut self) {
        if self.preview {
            return;
        }
        self.stop_all();
        save_items(&self.items);
        self.set.save();
        if self.shut_down_after_exit {
            shut_down();
        }
    }

    // -- the list as shown -------------------------------------------------

    pub fn visible(&self) -> Vec<usize> {
        let in_cat = |i: &Item, c: &Option<String>| c.as_ref().is_none_or(|c| i.category == *c);
        let mut rows: Vec<usize> = (0..self.items.len())
            .filter(|&n| {
                let i = &self.items[n];
                match &self.filter {
                    Filter::All(c) => in_cat(i, c),
                    Filter::Unfinished(c) => !i.complete && in_cat(i, c),
                    Filter::Finished(c) => i.complete && in_cat(i, c),
                    Filter::Queue(q) => i.queue == Some(*q),
                }
            })
            .collect();
        if let Some((col, down)) = self.set.sort {
            let key = |i: &Item| match col {
                Col::Name => (0.0, i.file_name.to_lowercase()),
                Col::Added => (i.added as f64, String::new()),
                Col::Queue => (i.queue.map_or(f64::MAX, |q| q as f64), String::new()),
                Col::Size => (i.total as f64, String::new()),
                Col::Status => (i.progress() as f64, i.error.clone()),
                Col::TimeLeft => (i.seconds_left().map_or(f64::MAX, |s| s as f64), String::new()),
                Col::Rate => (i.rate, String::new()),
                Col::LastTry => (i.last_try as f64, String::new()),
                Col::Description => (0.0, i.description.to_lowercase()),
                Col::SaveTo => (0.0, i.folder.to_string_lossy().to_lowercase()),
                Col::Referer => (0.0, i.referer.to_lowercase()),
            };
            rows.sort_by(|a, b| {
                let (x, y) = (key(&self.items[*a]), key(&self.items[*b]));
                let order = x.0.total_cmp(&y.0).then_with(|| x.1.cmp(&y.1));
                if down { order.reverse() } else { order }
            });
        }
        rows
    }

    pub fn find_next(&mut self) {
        let (name, desc, case, whole) = self.find.clone();
        if name.is_empty() && desc.is_empty() {
            return;
        }
        let hit = |text: &str, want: &str| {
            let (text, want) = if case {
                (text.to_string(), want.to_string())
            } else {
                (text.to_lowercase(), want.to_lowercase())
            };
            want.is_empty() || if whole { text == want } else { text.contains(&want) }
        };
        let rows = self.visible();
        let after = rows
            .iter()
            .position(|&r| self.selected.contains(&self.items[r].id))
            .map_or(0, |p| p + 1);
        let found = (0..rows.len())
            .map(|k| rows[(after + k) % rows.len()])
            .find(|&r| hit(&self.items[r].file_name, &name) && hit(&self.items[r].description, &desc));
        match found {
            Some(r) => {
                self.selected = BTreeSet::from([self.items[r].id]);
                self.anchor = Some(self.items[r].id);
                self.note.clear();
            }
            None => self.note = t("Nothing was found").into(),
        }
    }
}

/// Built-in queue names are translated, the person's own are not.
pub fn t_queue(name: &str) -> String {
    match name {
        "Main download queue" => t("Main download queue").into(),
        "Synchronization queue" => t("Synchronization queue").into(),
        _ => name.into(),
    }
}

// ---------------------------------------------------------------------------
// The computer
// ---------------------------------------------------------------------------

pub fn open_path(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Opens the folder with the file selected, where the system can do that.
pub fn show_in_folder(path: &Path) {
    #[cfg(windows)]
    if path.exists() {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
        return;
    }
    #[cfg(target_os = "macos")]
    if path.exists() {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        return;
    }
    if let Some(dir) = path.parent() {
        open_path(dir);
    }
}

fn shut_down() {
    #[cfg(windows)]
    let _ = std::process::Command::new("shutdown").args(["/s", "/t", "0"]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("osascript")
        .args(["-e", "tell application \"System Events\" to shut down"])
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("systemctl").arg("poweroff").spawn();
}

// ---------------------------------------------------------------------------
// Sample rows for pictures
// ---------------------------------------------------------------------------

pub fn sample_items() -> Vec<Item> {
    const MB: u64 = 1024 * 1024;
    let base = 1_798_000_000;
    let rows: [(&str, &str, u64, f32, f64, Option<u32>); 9] = [
        ("mountain-film-1080p.mkv", "Video", 1430 * MB, 0.62, 11_800_000.0, None),
        ("desktop-linux-26.04-amd64.iso", "General", 5890 * MB, 0.27, 8_450_000.0, Some(1)),
        ("photo-archive-2026.zip", "Compressed", 842 * MB, 0.48, 0.0, Some(1)),
        ("annual-report.pdf", "Documents", 18 * MB + 400_000, 1.0, 0.0, None),
        ("evening-jazz-session.mp3", "Music", 96 * MB, 1.0, 0.0, None),
        ("drawing-tools-setup.exe", "Programs", 214 * MB, 1.0, 0.0, None),
        ("cooking-lesson-07.mp4", "Video", 655 * MB, 0.0, 0.0, Some(1)),
        ("city-maps.7z", "Compressed", 377 * MB, 0.0, 0.0, Some(1)),
        ("lecture-notes.docx", "Documents", 2 * MB + 90_000, 1.0, 0.0, Some(2)),
    ];
    rows.iter()
        .enumerate()
        .map(|(n, &(name, category, total, part, rate, queue))| {
            let mut i = Item {
                id: n as u64 + 1,
                url: format!("https://files.example.org/{name}"),
                file_name: name.into(),
                folder: PathBuf::from("Downloads").join(if category == GENERAL { "" } else { category }),
                category: category.into(),
                description: t("Sample entry").into(),
                queue,
                complete: part >= 1.0,
                total,
                resumable: Some(true),
                added: base - n as i64 * 5400,
                last_try: if part > 0.0 { base - n as i64 * 4300 } else { 0 },
                rate,
                ..Default::default()
            };
            if part > 0.0 && part < 1.0 {
                i.segments = sample_segments(total, part);
                if rate > 0.0 {
                    i.run = Some(Run::sample(total, i.segments.clone()));
                }
            }
            i
        })
        .collect()
}

fn sample_segments(total: u64, part: f32) -> Vec<Segment> {
    let size = total / 8;
    let mut segs: Vec<Segment> = (0..8u64)
        .map(|k| {
            let end = if k == 7 { total - 1 } else { (k + 1) * size - 1 };
            let lean = 1.0 + 0.45 * ((k as f32 * 2.3).sin());
            Segment {
                start: k * size,
                end,
                done: (size as f32 * (part * lean).min(0.97)) as u64,
                owner: Some(k as usize),
            }
        })
        .collect();
    let off = (total as f64 * part as f64) as i64 - segs.iter().map(|s| s.done as i64).sum::<i64>();
    let at = if off > 0 { 5 } else { 1 };
    segs[at].done = (segs[at].done as i64 + off).clamp(0, size as i64) as u64;
    segs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: &str, time: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn a_schedule_starts_and_stops_on_its_minute() {
        let mut q = default_queues().remove(0);
        // 2026-12-27 is a Sunday.
        assert_eq!(due(&q, at("2026-12-27", "23:00")), None);
        q.start_on = true;
        q.stop_on = true;
        assert_eq!(due(&q, at("2026-12-27", "23:00")), Some(Due::Start));
        assert_eq!(due(&q, at("2026-12-28", "07:30")), Some(Due::Stop));
        assert_eq!(due(&q, at("2026-12-28", "07:31")), None);
        q.days[0] = false;
        assert_eq!(due(&q, at("2026-12-27", "23:00")), None);
        assert_eq!(due(&q, at("2026-12-28", "23:00")), Some(Due::Start));
        q.once = true;
        q.once_date = "2026-12-29".into();
        assert_eq!(due(&q, at("2026-12-28", "23:00")), None);
        assert_eq!(due(&q, at("2026-12-29", "23:00")), Some(Due::Start));
    }

    #[test]
    fn filters_and_sorting_pick_the_right_rows() {
        let mut app = App::new(egui::Context::default(), Settings::default(), sample_items(), true, None);
        assert_eq!(app.visible().len(), 9);
        app.filter = Filter::Finished(None);
        assert_eq!(app.visible().len(), 4);
        app.filter = Filter::Unfinished(Some("Video".into()));
        assert_eq!(app.visible().len(), 2);
        app.filter = Filter::Queue(MAIN_QUEUE);
        assert_eq!(app.visible().len(), 4);
        app.filter = Filter::All(None);
        app.set.sort = Some((Col::Size, true));
        assert_eq!(app.items[app.visible()[0]].file_name, "desktop-linux-26.04-amd64.iso");
        app.find = ("JAZZ".into(), String::new(), false, false);
        app.find_next();
        assert_eq!(app.selected, BTreeSet::from([5]));
    }
}
