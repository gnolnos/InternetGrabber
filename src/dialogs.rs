// Every dialog. Controls sit where the original's dialog resources put them;
// each function names the resource it follows (see MECHANICS.md, section 9).

use crate::app::{open_path, show_in_folder, t_queue, App};
use crate::engine::{self, Found, Job};
use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::model::*;
use crate::view::t_category;
use crate::widgets::{centered, dialog, line, pal, Form};
use egui::{pos2, vec2, Align, Color32, Rect, Sense, Stroke, Ui};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct Dialog {
    pub id: u64,
    pub kind: Kind,
}

pub enum Kind {
    AddUrl { url: String, auth: bool, login: String, password: String },
    Info(Box<Info>),
    Progress { item: u64, tab: usize, details: bool, exit: bool, off: bool },
    Complete { item: u64 },
    Properties(Box<Props>),
    Options {
        tab: usize,
        set: Box<Settings>,
        category: usize,
        limit: Option<usize>,
        edit_category: Option<(Option<usize>, Category)>,
        edit_limit: Option<(Option<usize>, ServerLimit)>,
    },
    Scheduler { queues: Vec<Queue>, current: u32, tab: usize, picked: Option<u64>, new_name: Option<String> },
    Batch { url: String, letters: bool, from: String, to: String, size: u32 },
    Links { rows: Vec<(bool, String)> },
    Grabber(Box<Grab>),
    Video(Box<Video>),
    Speed { kb: u32, at_startup: bool },
    Delete { ids: Vec<u64>, files: bool, again: bool },
    DeleteDone,
    Duplicate { old: u64, info: Box<Info>, choice: Duplicate, keep: bool },
    Find,
    Message { title: String, text: String },
    Countdown { off: bool, until: Instant },
    Browsers,
    About,
}

impl Kind {
    pub fn item(&self) -> Option<u64> {
        match self {
            Kind::Progress { item, .. } | Kind::Complete { item } => Some(*item),
            Kind::Properties(p) => Some(p.item),
            _ => None,
        }
    }
}

type Answer = Arc<Mutex<Option<Result<Found, String>>>>;

/// A download that isn't in the list yet.
#[derive(Clone)]
pub struct Info {
    pub url: String,
    pub category: String,
    pub path: String,
    pub description: String,
    pub login: String,
    pub password: String,
    pub referer: String,
    pub cookie: String,
    pub user_agent: String,
    pub remember: bool,
    pub overwrite: bool,
    pub total: u64,
    pub resumable: Option<bool>,
    error: String,
    touched: bool,
    answer: Option<Answer>,
}

impl Info {
    pub fn new(app: &App, url: String, login: String, password: String) -> Self {
        let name = name_from_url(&url);
        let category = app.set.category_for(&url, &name);
        let path = app.set.folder_for(&category).join(name);
        Info {
            url,
            category,
            path: path.to_string_lossy().into_owned(),
            description: String::new(),
            login,
            password,
            referer: String::new(),
            cookie: String::new(),
            user_agent: String::new(),
            remember: false,
            overwrite: false,
            total: 0,
            resumable: None,
            error: String::new(),
            touched: false,
            answer: None,
        }
    }

    /// A link with what the browser knows about it.
    pub fn from_link(app: &App, link: Link, user_agent: String) -> Self {
        // These become parts of a request, where a line break would end them.
        let clean = |s: String| s.chars().filter(|c| !c.is_control()).collect::<String>();
        let mut info = Info::new(app, link.url, String::new(), String::new());
        if !link.name.is_empty() {
            let name = clean_name(&link.name);
            info.category = app.set.category_for(&info.url, &name);
            info.path = app.set.folder_for(&info.category).join(name).to_string_lossy().into_owned();
        }
        info.referer = clean(link.referer);
        info.cookie = clean(link.cookie);
        info.user_agent = clean(user_agent);
        info
    }

    fn name(&self) -> String {
        let name = Path::new(self.path.trim()).file_name();
        name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn move_to(&mut self, folder: PathBuf) {
        self.path = folder.join(self.name()).to_string_lossy().into_owned();
    }

    /// Asks the server for the real name and size while the dialog is open.
    fn look_up(&mut self, app: &App) {
        let item = Item {
            url: self.url.clone(),
            login: self.login.clone(),
            password: self.password.clone(),
            referer: self.referer.clone(),
            cookie: self.cookie.clone(),
            user_agent: self.user_agent.clone(),
            ..Default::default()
        };
        let job: Job = app.job(&item);
        let answer: Answer = Arc::default();
        self.answer = Some(answer.clone());
        let ctx = app.ctx.clone();
        std::thread::spawn(move || {
            let found = engine::look_up(&job);
            *answer.lock().unwrap() = Some(found);
            ctx.request_repaint();
        });
    }

    fn take_answer(&mut self, app: &App) {
        let Some(found) = self.answer.as_ref().and_then(|a| a.lock().unwrap().take()) else { return };
        match found {
            Ok(f) => {
                self.total = f.total;
                self.resumable = Some(f.resumable);
                if !self.touched && f.name != self.name() && f.name != "download" {
                    self.category = app.set.category_for(&self.url, &f.name);
                    let folder = app.set.folder_for(&self.category);
                    self.path = folder.join(f.name).to_string_lossy().into_owned();
                }
            }
            Err(e) => self.error = e,
        }
    }
}

pub struct Props {
    item: u64,
    url: String,
    folder: String,
    description: String,
    referer: String,
    login: String,
    password: String,
}

pub fn properties(i: &Item) -> Kind {
    Kind::Properties(Box::new(Props {
        item: i.id,
        url: i.url.clone(),
        folder: i.path().to_string_lossy().into_owned(),
        description: i.description.clone(),
        referer: i.referer.clone(),
        login: i.login.clone(),
        password: i.password.clone(),
    }))
}

pub fn batch() -> Kind {
    Kind::Batch { url: String::new(), letters: false, from: "0".into(), to: "100".into(), size: 3 }
}

/// The window that reads a web page and lists the files it offers.
pub struct Grab {
    pub url: String,
    pub rows: Vec<(bool, String)>,
    /// The page's own title, once it has been read.
    pub page: String,
    pub status: String,
    pub loading: bool,
    pub only_files: bool,
    answer: crate::grab::Answer,
}

impl Default for Grab {
    fn default() -> Self {
        Self {
            url: String::new(),
            rows: Vec::new(),
            page: String::new(),
            status: String::new(),
            loading: false,
            only_files: true,
            answer: Arc::default(),
        }
    }
}

impl Grab {
    pub fn with_url(url: String) -> Self {
        Self { url, ..Default::default() }
    }

    fn start(&mut self, app: &App) {
        let typed = self.url.trim().to_string();
        let url = if typed.contains("://") { typed } else { format!("https://{typed}") };
        self.url = url.clone();
        self.loading = true;
        self.status = t("Reading the page...").to_string();
        self.page.clear();
        self.rows.clear();
        let answer: crate::grab::Answer = Arc::default();
        self.answer = answer.clone();
        let user_agent = app.set.user_agent.clone();
        let ctx = app.ctx.clone();
        std::thread::spawn(move || {
            let read = crate::grab::fetch(&url, &user_agent);
            *answer.lock().unwrap() = Some(read);
            ctx.request_repaint();
        });
    }

    /// Takes the page once the background read is done.
    fn take(&mut self) {
        let Some(read) = self.answer.lock().unwrap().take() else { return };
        self.loading = false;
        match read {
            Ok(page) => {
                self.page = page.title;
                self.rows = page
                    .links
                    .iter()
                    .map(|l| {
                        let name = crate::grab::name_of(&l.url);
                        let file = !extension(&name).is_empty();
                        (file, l.url.clone())
                    })
                    .collect();
                let n = self.rows.iter().filter(|r| r.0).count();
                self.status = if self.rows.is_empty() {
                    t("No files were found on this page").to_string()
                } else {
                    tf("{} files found on the page", &[&n])
                };
            }
            Err(e) => self.status = crate::lang::error(&e),
        }
    }
}

/// The grabber with a page already filled in, for pictures.
pub fn grabber_sample() -> Kind {
    let rows = [
        ("https://files.example.org/films/trailer-1080p.mp4", true),
        ("https://files.example.org/films/trailer-720p.webm", true),
        ("https://files.example.org/films/poster.jpg", true),
        ("https://files.example.org/music/theme.mp3", true),
        ("https://files.example.org/docs/programme.pdf", true),
        ("https://example.org/about", false),
    ];
    let mut grab = Grab {
        url: "https://example.org/film-festival".into(),
        page: "Film festival 2026 - programme and trailers".into(),
        rows: rows.iter().map(|(u, on)| (*on, u.to_string())).collect(),
        status: String::new(),
        loading: false,
        only_files: true,
        answer: Arc::default(),
    };
    let files = grab
        .rows
        .iter()
        .filter(|r| !extension(&crate::grab::name_of(&r.1)).is_empty())
        .count();
    grab.status = tf("{} files found on the page", &[&files]);
    Kind::Grabber(Box::new(grab))
}

/// The window that catches video as a browser plays it.
pub struct Video {
    pub note: String,
    pub picked: Option<usize>,
    /// Rows drawn instead of the live list, for pictures of the window.
    pub sample: Option<Vec<crate::capture::Entry>>,
}

impl Default for Video {
    fn default() -> Self {
        Self { note: String::new(), picked: None, sample: None }
    }
}

/// Three catches already in the list, for pictures.
pub fn video_sample() -> Kind {
    use crate::capture::{Entry, State};
    let whole = crate::flv::Report {
        version: 1,
        bytes: 14_268_416,
        file: 14_268_416,
        tags: 5_212,
        audio_tags: 2_604,
        video_tags: 2_604,
        script_tags: 1,
        keyframes: 88,
        last_ms: 151_000,
        duration_ms: Some(151_000),
        width: 640,
        height: 360,
        framerate: 25.0,
        video_codec: "H.264".into(),
        audio_codec: "AAC".into(),
        complete: true,
        ..Default::default()
    };
    let mut short = whole.clone();
    short.duration_ms = Some(47_200);
    short.last_ms = 34_800;
    short.bytes = 6_402_048;
    short.file = 6_402_048;
    short.complete = false;
    short.why = "12.4 s of it are missing".into();
    let mut rising = whole.clone();
    rising.duration_ms = None;
    rising.complete = false;
    let rows = vec![
        Entry {
            url: "http://media.example.org/clips/holiday-clip.flv".into(),
            name: "holiday-clip.flv".into(),
            path: PathBuf::from("Downloads").join("FLV").join("holiday-clip.flv"),
            bytes: 14_268_416,
            at: "20:14:02".into(),
            report: Some(whole),
            state: State::Saved,
            note: String::new(),
        },
        Entry {
            url: "http://media.example.org/live/concert.flv".into(),
            name: "concert.flv".into(),
            path: PathBuf::from("Downloads").join("FLV").join("concert.flv"),
            bytes: 6_402_048,
            at: "20:12:47".into(),
            report: Some(short),
            state: State::Broken,
            note: String::new(),
        },
        Entry {
            url: "http://media.example.org/news/interview.flv".into(),
            name: "interview.flv".into(),
            path: PathBuf::from("Downloads").join("FLV").join("interview.flv"),
            bytes: 1_048_576,
            at: "20:16:31".into(),
            report: Some(rising),
            state: State::Catching,
            note: String::new(),
        },
    ];
    let mut video = Video::default();
    video.picked = Some(0);
    video.sample = Some(rows);
    video.note = tf("{} videos caught, {} https pages passed through", &[&3, &1]);
    Kind::Video(Box::new(video))
}

/// Draws all open dialogs; each returns whether it stays open.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let mut dialogs = std::mem::take(&mut app.dialogs);
    let last = dialogs.len().saturating_sub(1);
    let mut at = 0;
    dialogs.retain_mut(|d| {
        let top = at == last;
        at += 1;
        one(app, ctx, d, top)
    });
    // Dialogs opened meanwhile come on top.
    dialogs.append(&mut app.dialogs);
    app.dialogs = dialogs;
}

fn one(app: &mut App, ctx: &egui::Context, d: &mut Dialog, top: bool) -> bool {
    let id = d.id;
    let enter = top && ctx.input(|i| i.key_pressed(egui::Key::Enter));
    match &mut d.kind {
        Kind::AddUrl { url, auth, login, password } => {
            // Dialog 144.
            let title = t("Enter new address to download");
            let (open, done) = dialog(ctx, id, top, title, 373.0, 57.0, |f| {
                f.text(8.0, 7.0, 36.0, 14.0, t("Address"));
                let e = f.edit_with(45.0, 7.0, 264.0, 14.0, url, |e| e.hint_text("https://"));
                focus_once(f.ui, id, &e);
                f.group(7.0, 24.0, 302.0, 29.0, "");
                f.ui.painter().rect_filled(f.rect(11.0, 24.0, 92.0, 8.0), 0.0, pal().bg);
                f.check(13.0, 23.0, 100.0, 10.0, auth, t("Use authorization"));
                f.text(13.0, 35.0, 60.0, 14.0, t("Login"));
                f.edit_with(77.0, 35.0, 78.0, 14.0, login, |e| e.interactive(*auth));
                f.text(162.0, 35.0, 62.0, 14.0, t("Password"));
                f.edit_with(228.0, 35.0, 75.0, 14.0, password, |e| e.interactive(*auth).password(true));
                if f.main_button(!url.trim().is_empty(), 316.0, 7.0, 50.0, 14.0, t("OK")) || enter {
                    return Some(true);
                }
                f.button(316.0, 24.0, 50.0, 14.0, t("Cancel")).then_some(false)
            });
            match done.flatten() {
                Some(true) => {
                    let (l, p) = if *auth { (login.clone(), password.clone()) } else { Default::default() };
                    let url = url.trim().to_string();
                    // "example.org/file.zip" is meant as a web address.
                    let url = if url.contains("://") || url.is_empty() { url } else { format!("https://{url}") };
                    app.new_url(&url, l, p);
                    false
                }
                Some(false) => false,
                None => open,
            }
        }
        Kind::Info(info) => file_info(app, ctx, id, top, enter, info),
        Kind::Progress { item, tab, details, exit, off } => {
            progress(app, ctx, id, top, *item, tab, details, exit, off)
        }
        Kind::Complete { item } => complete(app, ctx, id, top, *item),
        Kind::Properties(p) => props(app, ctx, id, top, p),
        Kind::Options { tab, set, category, limit, edit_category, edit_limit } => {
            options(app, ctx, id, top, tab, set, category, limit, edit_category, edit_limit)
        }
        Kind::Scheduler { queues, current, tab, picked, new_name } => {
            scheduler(app, ctx, id, top, queues, current, tab, picked, new_name)
        }
        Kind::Batch { url, letters, from, to, size } => batch_dialog(app, ctx, id, top, url, letters, from, to, size),
        Kind::Links { rows } => links(app, ctx, id, top, rows),
        Kind::Grabber(g) => grabber(app, ctx, id, top, g),
        Kind::Video(v) => video(app, ctx, id, top, v),
        Kind::Speed { kb, at_startup } => {
            // Dialog 332.
            let (open, done) = dialog(ctx, id, top, t("Speed Limiter settings"), 302.0, 89.0, |f| {
                f.text(7.0, 4.0, 172.0, 14.0, t("Maximum download speed for one file"));
                f.number(183.0, 4.0, 38.0, 14.0, kb, 1..=10_000_000);
                f.text(226.0, 4.0, 65.0, 14.0, t("KBytes/sec"));
                f.para(7.0, 23.0, 288.0, 26.0, t("SPEED_NOTE"));
                f.check(7.0, 51.0, 288.0, 12.0, at_startup, t("Always turn on Speed Limiter on startup"));
                if f.main_button(true, 189.0, 70.0, 50.0, 14.0, t("OK")) || enter {
                    return Some(true);
                }
                f.button(245.0, 70.0, 50.0, 14.0, t("Cancel")).then_some(false)
            });
            if done.flatten() == Some(true) {
                app.set.limiter_kb = *kb;
                app.set.limiter_at_startup = *at_startup;
                app.update_limits();
                app.save_settings();
            }
            open && done.flatten().is_none()
        }
        Kind::Delete { ids, files, again } => {
            // Dialog 338 (339 when nothing in the choice is finished).
            let done_too = ids.iter().filter_map(|i| app.item(*i)).any(|i| i.complete);
            let (open, answer) = dialog(ctx, id, top, t("Confirm deletion of downloads"), 278.0, 86.0, |f| {
                f.icon(9.0, 7.0, 26.0, Icon::Warning);
                f.ask(30.0, 6.0, 240.0, 20.0, t("Are you sure you want to delete the selected downloads from the list?"));
                if done_too {
                    f.check(30.0, 28.0, 240.0, 12.0, files, t("Also delete finished files from the disk"));
                } else {
                    f.para(30.0, 28.0, 240.0, 14.0, t("The unfinished parts will be deleted from the disk."));
                }
                f.check(30.0, 45.0, 240.0, 12.0, again, t("Don't show this dialog again"));
                if f.main_button(true, 76.0, 66.0, 56.0, 14.0, t("Yes")) || enter {
                    return Some(true);
                }
                f.button(142.0, 66.0, 56.0, 14.0, t("No")).then_some(false)
            });
            if answer.flatten() == Some(true) {
                app.remove(ids, *files);
                if *again {
                    app.set.confirm_delete = false;
                    app.save_settings();
                }
            }
            open && answer.flatten().is_none()
        }
        Kind::DeleteDone => {
            let ids: Vec<u64> = app.items.iter().filter(|i| i.complete).map(|i| i.id).collect();
            let (open, answer) = dialog(ctx, id, top, t("Delete all completed"), 249.0, 66.0, |f| {
                f.icon(9.0, 7.0, 26.0, Icon::Warning);
                f.ask(30.0, 8.0, 212.0, 26.0, t("Remove all completed downloads from the list? The files stay on the disk."));
                if f.main_button(!ids.is_empty(), 62.0, 45.0, 56.0, 14.0, t("Yes")) {
                    return Some(true);
                }
                f.button(128.0, 45.0, 56.0, 14.0, t("No")).then_some(false)
            });
            if answer.flatten() == Some(true) {
                app.remove(&ids, false);
            }
            open && answer.flatten().is_none()
        }
        Kind::Duplicate { old, info, choice, keep } => {
            // Dialog 294.
            let (open, answer) = dialog(ctx, id, top, t("Duplicate download link"), 286.0, 148.0, |f| {
                f.shown(5.0, 6.0, 274.0, 14.0, &info.url);
                f.ask(7.0, 25.0, 272.0, 20.0, t("This address is already in your download list. What would you like to do?"));
                for (y, what, text) in [
                    (50.0, Duplicate::Number, "Add it again with a numbered file name"),
                    (66.0, Duplicate::Overwrite, "Add it again and overwrite the existing file"),
                    (82.0, Duplicate::Resume, "Show it if it is complete, otherwise resume it"),
                ] {
                    if f.radio(7.0, y, 272.0, 12.0, *choice == what, t(text)) {
                        *choice = what;
                    }
                }
                f.check(7.0, 105.0, 272.0, 12.0, keep, t("Remember my choice and don't ask again"));
                if f.main_button(true, 84.0, 126.0, 54.0, 14.0, t("OK")) || enter {
                    return Some(true);
                }
                f.button(148.0, 126.0, 54.0, 14.0, t("Cancel")).then_some(false)
            });
            if answer.flatten() == Some(true) {
                if *keep {
                    app.set.duplicate = *choice;
                    app.save_settings();
                }
                app.add_duplicate(*old, (**info).clone(), *choice);
            }
            open && answer.flatten().is_none()
        }
        Kind::Find => {
            // Dialog 369.
            let (open, done) = dialog(ctx, id, top, t("Find file"), 230.0, 144.0, |f| {
                f.text(7.0, 6.0, 216.0, 11.0, t("File name or part of the name:"));
                let e = f.edit(7.0, 19.0, 216.0, 14.0, &mut app.find.0);
                focus_once(f.ui, id, &e);
                f.text(7.0, 42.0, 216.0, 11.0, t("Description or part of the description:"));
                f.edit(7.0, 55.0, 216.0, 14.0, &mut app.find.1);
                f.rule(7.0, 79.0, 216.0);
                f.check(7.0, 86.0, 208.0, 12.0, &mut app.find.2, t("Match case"));
                f.check(7.0, 100.0, 208.0, 12.0, &mut app.find.3, t("Match whole string only"));
                if f.main_button(true, 52.0, 123.0, 56.0, 14.0, t("Find")) || enter {
                    app.find_next();
                }
                f.button(120.0, 123.0, 56.0, 14.0, t("Close"))
            });
            open && done != Some(true)
        }
        Kind::Message { title, text } => {
            let lines = text.lines().map(|l| 1 + l.chars().count() / 62).sum::<usize>().max(1);
            let h = lines as f32 * 9.0;
            let (open, done) = dialog(ctx, id, top, title, 230.0, h + 44.0, |f| {
                f.ask(12.0, 10.0, 206.0, h + 6.0, text);
                f.main_button(true, 87.0, h + 23.0, 56.0, 14.0, t("OK")) || enter
            });
            open && done != Some(true)
        }
        Kind::Countdown { off, until } => {
            let left = until.saturating_duration_since(Instant::now()).as_secs();
            let title = if *off { t("Turn off computer") } else { t("Exit") };
            let (open, done) = dialog(ctx, id, top, title, 230.0, 60.0, |f| {
                let text = if *off { "The computer turns off in {} seconds" } else { "The program closes in {} seconds" };
                f.text(12.0, 8.0, 206.0, 12.0, &tf(text, &[&left]));
                let bar = f.rect(12.0, 24.0, 206.0, 5.0);
                bar_fill(f.ui, bar, left as f32 / 30.0);
                if f.button(38.0, 39.0, 70.0, 14.0, t("Now")) {
                    return Some(true);
                }
                f.main_button(true, 122.0, 39.0, 70.0, 14.0, t("Cancel")).then_some(false)
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            if done.flatten() == Some(true) || (left == 0 && done.flatten().is_none() && open) {
                app.shut_down_after_exit = *off;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return false;
            }
            open && done.flatten().is_none()
        }
        Kind::Browsers => {
            let (open, done) = dialog(ctx, id, top, t("Browser integration"), 372.0, 232.0, |f| browsers(f, app));
            open && done != Some(true)
        }
        Kind::About => {
            let (open, done) = dialog(ctx, id, top, t("About"), 210.0, 92.0, |f| {
                f.icon(14.0, 12.0, 40.0, Icon::All);
                f.title(46.0, 9.0, 160.0, 14.0, "InternetGrabber");
                f.text(46.0, 24.0, 160.0, 11.0, &tf("Version {}", &[&env!("CARGO_PKG_VERSION")]));
                f.para(14.0, 42.0, 184.0, 24.0, t("A download manager for Windows, macOS and Linux."));
                f.main_button(true, 77.0, 71.0, 56.0, 14.0, t("OK")) || enter
            });
            open && done != Some(true)
        }
    }
}

/// How to add the extension, and whether a browser has spoken to it yet.
fn browsers(f: &mut Form, app: &mut App) -> bool {
    use crate::bridge::{extension_dir, Browser};
    let folder = extension_dir();
    f.para(9.0, 3.0, 354.0, 26.0, t("BROWSER_NOTE"));
    f.text(9.0, 33.0, 60.0, 14.0, t("Folder"));
    f.shown(58.0, 33.0, 199.0, 14.0, &if app.preview { "InternetGrabber/extension".into() } else { folder.to_string_lossy() });
    if f.button(261.0, 33.0, 48.0, 14.0, t("Copy")) {
        f.ui.ctx().copy_text(folder.to_string_lossy().into_owned());
        app.note = t("The folder's address was copied").into();
    }
    if f.button(313.0, 33.0, 50.0, 14.0, t("Open")) {
        open_path(&folder);
    }
    for (y, title, steps, browser, page) in [
        (54.0, "Chrome, Edge, Brave", "CHROMIUM_STEPS", Browser::Chromium, "chrome://extensions"),
        (132.0, "Firefox", "FIREFOX_STEPS", Browser::Firefox, "about:debugging#/runtime/this-firefox"),
    ] {
        f.group(7.0, y, 358.0, 72.0, title);
        f.ask(15.0, y + 11.0, 342.0, 42.0, t(steps));
        let seen = if app.preview { None } else { browser.last_seen() };
        let (text, color) = match seen {
            Some(at) => (tf("Connected, last used {}", &[&date_text(at)]), pal().good),
            None => (t("Not connected yet").to_string(), pal().weak),
        };
        f.colored(15.0, y + 55.0, 200.0, 13.0, &text, color);
        if f.button(249.0, y + 54.0, 108.0, 14.0, t("Copy the page address")) {
            f.ui.ctx().copy_text(page.into());
            app.note = t("The page address was copied").into();
        }
    }
    f.main_button(true, 311.0, 211.0, 54.0, 15.0, t("Close"))
}

fn focus_once(ui: &Ui, id: u64, field: &egui::Response) {
    let key = egui::Id::unique(("focused", id));
    if ui.data(|d| d.get_temp::<bool>(key)).is_none() {
        ui.data_mut(|d| d.insert_temp(key, true));
        field.request_focus();
    }
}

fn bar_fill(ui: &Ui, r: Rect, part: f32) {
    let p = pal();
    let painter = ui.painter();
    painter.rect(r, 3.0, p.field, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    if part > 0.0 {
        let inner = r.shrink(1.5);
        painter.rect_filled(inner.with_max_x(inner.left() + inner.width() * part.min(1.0)), 2.0, p.accent);
    }
}

fn categories(set: &Settings) -> Vec<(String, String)> {
    set.categories.iter().map(|c| (c.name.clone(), t_category(&c.name))).collect()
}

// ---------------------------------------------------------------------------
// Download File Info (dialog 130)
// ---------------------------------------------------------------------------

fn file_info(app: &mut App, ctx: &egui::Context, id: u64, top: bool, enter: bool, info: &mut Info) -> bool {
    if info.answer.is_none() && !app.preview {
        info.look_up(app);
    }
    info.take_answer(app);
    enum Do {
        Start,
        Later,
        Cancel,
    }
    let (open, done) = dialog(ctx, id, top, t("Download File Info"), 380.0, 129.0, |f| {
        f.text(5.0, 3.0, 57.0, 14.0, t("Address"));
        f.shown(64.0, 3.0, 244.0, 14.0, &info.url);
        f.text(5.0, 22.0, 57.0, 14.0, t("Category"));
        if f.combo(("cat", id), 64.0, 22.0, 116.0, &mut info.category, &categories(&app.set)) {
            info.touched = true;
            info.move_to(app.set.folder_for(&info.category));
        }
        f.text(5.0, 40.0, 57.0, 14.0, t("Save As"));
        if f.edit(64.0, 40.0, 224.0, 14.0, &mut info.path).changed() {
            info.touched = true;
        }
        if f.button(292.0, 40.0, 16.0, 14.0, "…") {
            let mut ask = rfd::FileDialog::new().set_file_name(info.name());
            if let Some(dir) = Path::new(&info.path).ancestors().skip(1).find(|d| d.is_dir()) {
                ask = ask.set_directory(dir);
            }
            if let Some(path) = ask.save_file() {
                info.path = path.to_string_lossy().into_owned();
                info.touched = true;
            }
        }
        let text = tf("Remember this path for \"{}\" category", &[&t_category(&info.category)]);
        f.check(64.0, 57.0, 244.0, 12.0, &mut info.remember, &text);
        f.text(5.0, 73.0, 57.0, 14.0, t("Description"));
        f.edit(64.0, 73.0, 244.0, 14.0, &mut info.description);

        // The file itself, on the right.
        let at = f.rect(333.0, 12.0, 0.0, 0.0).min;
        icons::file(f.ui.painter(), Rect::from_min_size(at - vec2(4.0, 0.0), vec2(40.0, 40.0)), &info.category);
        let middle = |f: &mut Form, y: f32, text: &str, color: Color32| {
            line(f.ui.painter(), f.rect(311.0, y, 66.0, 11.0), text, 12.5, color, Align::Center)
        };
        let (size, note) = match (info.total, info.resumable) {
            (0, None) if info.error.is_empty() => (t("Asking...").to_string(), ""),
            (0, None) => (String::new(), ""),
            (0, Some(_)) => (t("Unknown size").into(), ""),
            (n, r) => (size_text(n), r.map_or("", |yes| if yes { t("Can resume") } else { t("Can't resume") })),
        };
        middle(f, 37.0, &size, pal().text);
        middle(f, 48.0, note, if info.resumable == Some(true) { pal().good } else { pal().weak });
        if !info.error.is_empty() {
            f.colored(64.0, 90.0, 306.0, 12.0, &crate::lang::error(&info.error), pal().bad);
        }
        if f.button(64.0, 108.0, 76.0, 15.0, t("Download Later")) {
            return Some(Do::Later);
        }
        if f.main_button(!info.name().is_empty(), 148.0, 108.0, 76.0, 15.0, t("Start Download")) || enter {
            return Some(Do::Start);
        }
        f.button(232.0, 108.0, 76.0, 15.0, t("Cancel")).then_some(Do::Cancel)
    });
    match done.flatten() {
        Some(Do::Start) => {
            app.accept(info.clone(), true);
            false
        }
        Some(Do::Later) => {
            app.accept(info.clone(), false);
            app.note = tf("{} files were added to the queue", &[&1]);
            false
        }
        Some(Do::Cancel) => false,
        None => open,
    }
}

// ---------------------------------------------------------------------------
// Download progress (dialogs 103, 341, 364, 365)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn progress(
    app: &mut App,
    ctx: &egui::Context,
    id: u64,
    top: bool,
    item_id: u64,
    tab: &mut usize,
    details: &mut bool,
    exit: &mut bool,
    off: &mut bool,
) -> bool {
    let Some(item) = app.item(item_id).cloned() else { return false };
    let part = item.progress();
    let active = item.active();
    let title = if item.total > 0 {
        format!("{}% {}", (part * 100.0) as u32, item.file_name)
    } else {
        item.file_name.clone()
    };
    let height = if *details { 254.0 } else { 146.0 };
    let mut limiter = (item.limit_on, item.limit_kb.max(1), item.limit_keep);
    if !item.limit_on && item.limit_kb == 0 {
        limiter.1 = app.set.limiter_kb;
    }
    let before = limiter;
    let mut show_complete = app.set.show_complete;
    let (open, done) = dialog(ctx, id, top, &title, 353.0, height, |f| {
        let names = [t("Download status"), t("Speed Limiter"), t("Options on completion")];
        f.tabs(4.0, 0.0, &names, tab);
        let y = 17.0;
        match *tab {
            0 => {
                let p = pal();
                f.colored(7.0, y + 3.0, 338.0, 10.0, &item.url, p.weak);
                let (status, color) = if active {
                    let info = item.run.as_ref().and_then(|r| {
                        let conns = r.conns.lock().unwrap();
                        let busy = conns.iter().any(|c| c.info == "Receiving data...");
                        if busy { Some("Receiving data...") } else { conns.first().map(|c| c.info) }
                    });
                    (t(info.unwrap_or("Connecting...")).to_string(), p.accent)
                } else if !item.error.is_empty() {
                    (crate::lang::error(&item.error), p.bad)
                } else {
                    (t("Paused").to_string(), p.weak)
                };
                let resume = match item.resumable {
                    Some(true) => (t("Yes"), p.good),
                    Some(false) => (t("No"), p.bad),
                    None => (t("(unknown)"), p.weak),
                };
                let size = if item.total > 0 { size_text(item.total) } else { t("(unknown)").into() };
                let got = if item.total > 0 {
                    format!("{}  ({:.2} %)", size_text(item.done()), part * 100.0)
                } else {
                    size_text(item.done())
                };
                let left = item.seconds_left().map_or(String::new(), time_text);
                let rows = [
                    ("Status", status, color),
                    ("File size", size, p.text),
                    ("Downloaded", got, p.text),
                    ("Transfer rate", rate_text(item.rate), p.text),
                    ("Time left", left, p.text),
                    ("Resume capability", resume.0.to_string(), resume.1),
                ];
                for (n, (name, value, color)) in rows.iter().enumerate() {
                    let y = y + 16.0 + n as f32 * 11.5;
                    f.colored(7.0, y, 78.0, 11.0, t(name), p.weak);
                    f.colored(92.0, y, 250.0, 11.0, value, *color);
                }
            }
            1 => {
                f.text(7.0, y + 6.0, 78.0, 11.0, t("Transfer rate"));
                f.text(92.0, y + 6.0, 200.0, 11.0, &rate_text(item.rate));
                f.check(7.0, y + 21.0, 330.0, 12.0, &mut limiter.0, t("Use Speed Limiter"));
                f.text(7.0, y + 37.0, 118.0, 14.0, t("Maximum download speed:"));
                f.number(128.0, y + 37.0, 51.0, 14.0, &mut limiter.1, 1..=10_000_000);
                f.text(184.0, y + 37.0, 65.0, 14.0, t("KBytes/sec"));
                f.check(7.0, y + 57.0, 330.0, 12.0, &mut limiter.2, t("Remember these settings for this file after a stop"));
            }
            _ => {
                f.colored(7.0, y + 4.0, 338.0, 11.0, &tf("Save to: {}", &[&item.path().display()]), pal().weak);
                f.check(7.0, y + 18.0, 330.0, 12.0, &mut show_complete, t("Show download complete dialog"));
                f.rule(7.0, y + 34.0, 338.0);
                f.check(7.0, y + 38.0, 330.0, 12.0, exit, t("Exit the program when done"));
                f.check(7.0, y + 52.0, 330.0, 12.0, off, t("Turn off computer when done"));
            }
        }
        let bar = f.rect(7.0, 106.0, 338.0, 9.0);
        bar_fill(f.ui, bar, part);
        let more = if *details { t("<< Hide details") } else { t("Show details >>") };
        if f.button(7.0, 123.0, 93.0, 15.0, more) {
            *details = !*details;
        }
        let mut act = None;
        let label = if active { t("Pause") } else { t("Resume") };
        if f.main_button(!item.complete, 208.0, 123.0, 64.0, 15.0, label) {
            act = Some(true);
        }
        if f.button(281.0, 123.0, 64.0, 15.0, if active { t("Cancel") } else { t("Close") }) {
            act = Some(false);
        }
        if *details && height > 200.0 {
            connections(f, &item);
        }
        act
    });
    if limiter != before {
        if let Some(i) = app.item_mut(item_id) {
            (i.limit_on, i.limit_kb, i.limit_keep) = limiter;
        }
        app.dirty = true;
        app.update_limits();
    }
    if show_complete != app.set.show_complete {
        app.set.show_complete = show_complete;
        app.save_settings();
    }
    match done.flatten() {
        Some(true) if active => app.stop(item_id),
        Some(true) => app.start(item_id, false, false),
        Some(false) => {
            app.stop(item_id);
            return false;
        }
        None => {}
    }
    // The window's own X only hides it; the download goes on.
    open
}

/// The strip of parts and the table of connections under "details".
fn connections(f: &mut Form, item: &Item) {
    let p = pal();
    let segments = match &item.run {
        Some(run) => run.segments.lock().unwrap().clone(),
        None => item.segments.clone(),
    };
    let caption = t("Start positions and download progress by connections");
    line(f.ui.painter(), f.rect(7.0, 142.0, 338.0, 10.0), caption, 12.0, p.weak, Align::Center);
    let strip = f.rect(7.0, 153.0, 338.0, 10.0);
    let painter = f.ui.painter();
    painter.rect(strip, 3.0, p.field, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    if item.total > 0 {
        let inner = strip.shrink(1.5);
        let x = |b: u64| inner.left() + inner.width() * (b as f64 / item.total as f64).min(1.0) as f32;
        for s in &segments {
            let r = Rect::from_min_max(pos2(x(s.start), inner.top()), pos2(x(s.pos()), inner.bottom()));
            painter.rect_filled(r, 0.0, p.accent);
        }
        for s in segments.iter().filter(|s| s.start > 0) {
            let at = pos2(x(s.start).round(), inner.top());
            painter.rect_filled(Rect::from_min_size(at, vec2(2.0, inner.height())), 0.0, p.bad);
        }
    }
    let conns = item.run.as_ref().map(|r| r.conns.lock().unwrap().clone()).unwrap_or_default();
    f.boxed(7.0, 168.0, 338.0, 80.0, |ui| {
        let w = ui.available_width();
        let row = |ui: &mut Ui, cells: [&str; 3], color: Color32| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            let at = |from: f32, to: f32| Rect::from_min_max(pos2(r.left() + from, r.top()), pos2(r.left() + to, r.bottom()));
            let painter = ui.painter();
            line(painter, at(6.0, 40.0), cells[0], 12.0, color, Align::Min);
            line(painter, at(46.0, 180.0), cells[1], 12.0, color, Align::Min);
            line(painter, at(188.0, w - 4.0), cells[2], 12.0, color, Align::Min);
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        row(ui, [t("N."), t("Downloaded"), t("Info")], p.weak);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (n, c) in conns.iter().enumerate() {
                row(ui, [&(n + 1).to_string(), &size_text(c.downloaded), t(c.info)], p.text);
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Download complete (dialog 281) and File Properties (dialog 135)
// ---------------------------------------------------------------------------

fn complete(app: &mut App, ctx: &egui::Context, id: u64, top: bool, item: u64) -> bool {
    let Some(item) = app.item(item).cloned() else { return false };
    let path = item.path();
    let mut never = !app.set.show_complete;
    let (open, done) = dialog(ctx, id, top, t("Download complete"), 303.0, 130.0, |f| {
        f.icon(7.0, 6.0, 34.0, Icon::Done);
        f.title(34.0, 5.0, 262.0, 13.0, t("Download complete"));
        let size = tf("Downloaded {} ({} Bytes)", &[&size_text(item.total), &bytes_text(item.total)]);
        f.colored(34.0, 19.0, 262.0, 11.0, &size, pal().weak);
        f.text(7.0, 34.0, 289.0, 11.0, t("Address"));
        f.shown(7.0, 46.0, 289.0, 14.0, &item.url);
        f.text(7.0, 64.0, 289.0, 11.0, t("The file is saved as"));
        f.shown(7.0, 76.0, 289.0, 14.0, &path.to_string_lossy());
        let there = path.exists();
        let mut shut = false;
        if f.main_button(there, 7.0, 97.0, 66.0, 15.0, t("Open")) {
            open_path(&path);
            shut = true;
        }
        if f.button(79.0, 97.0, 76.0, 15.0, t("Open folder")) {
            show_in_folder(&path);
            shut = true;
        }
        shut |= f.button(230.0, 97.0, 66.0, 15.0, t("Close"));
        f.check(7.0, 116.0, 289.0, 12.0, &mut never, t("Don't show this dialog again"));
        shut
    });
    if never == app.set.show_complete {
        app.set.show_complete = !never;
        app.save_settings();
    }
    open && done != Some(true)
}

fn props(app: &mut App, ctx: &egui::Context, id: u64, top: bool, d: &mut Props) -> bool {
    let Some(item) = app.item(d.item).cloned() else { return false };
    let locked = item.active();
    let (open, done) = dialog(ctx, id, top, t("File Properties"), 318.0, 238.0, |f| {
        let p = pal();
        let at = f.rect(9.0, 5.0, 0.0, 0.0).min;
        icons::file(f.ui.painter(), Rect::from_min_size(at, vec2(32.0, 32.0)), &item.category);
        f.title(58.0, 8.0, 253.0, 13.0, &item.file_name);
        f.rule(7.0, 29.0, 304.0);
        let status = if item.complete {
            (t("Complete").to_string(), p.good)
        } else if item.active() {
            (t("Receiving data...").to_string(), p.accent)
        } else if item.error.is_empty() {
            (tf("Unfinished, {}%", &[&format!("{:.2}", item.progress() * 100.0)]), p.text)
        } else {
            (crate::lang::error(&item.error), p.bad)
        };
        let size = if item.total > 0 {
            tf("{} ({} Bytes)", &[&size_text(item.total), &bytes_text(item.total)])
        } else {
            t("(unknown)").into()
        };
        for (y, name, value, color) in [
            (33.0, "Category", t_category(&item.category), p.text),
            (45.0, "Status", status.0, status.1),
            (57.0, "Size", size, p.text),
        ] {
            f.colored(7.0, y, 49.0, 11.0, t(name), p.weak);
            f.colored(58.0, y, 253.0, 11.0, &value, color);
        }
        // Moving a file that is being written, or is finished, isn't offered.
        let movable = !item.complete && !locked && item.segments.is_empty();
        for (y, name, value, w, on) in [
            (74.0, "Save To", &mut d.folder, if movable { 197.0 } else { 253.0 }, movable),
            (93.0, "Address", &mut d.url, 253.0, !locked),
            (112.0, "Description", &mut d.description, 253.0, true),
            (150.0, "Referer", &mut d.referer, 253.0, !locked),
        ] {
            f.text(7.0, y, 50.0, 14.0, t(name));
            if on {
                f.edit(58.0, y, w, 14.0, value);
            } else {
                f.shown(58.0, y, w, 14.0, value);
            }
        }
        if movable && f.button(261.0, 74.0, 50.0, 14.0, t("Browse...")) {
            if let Some(path) = rfd::FileDialog::new().set_file_name(&item.file_name).save_file() {
                d.folder = path.to_string_lossy().into_owned();
            }
        }
        f.rule(7.0, 132.0, 304.0);
        f.colored(7.0, 136.0, 304.0, 11.0, t("For sites that ask where a link came from, or for a login:"), p.weak);
        f.text(7.0, 169.0, 50.0, 14.0, t("Login"));
        f.edit(58.0, 169.0, 98.0, 14.0, &mut d.login);
        f.text(163.0, 169.0, 48.0, 14.0, t("Password"));
        f.edit_with(213.0, 169.0, 98.0, 14.0, &mut d.password, |e| e.password(true));
        f.colored(58.0, 185.0, 253.0, 10.0, t("The password is kept only until the program closes."), p.weak);
        f.rule(7.0, 201.0, 304.0);
        let last = if item.last_try > 0 { date_text(item.last_try) } else { "—".into() };
        f.colored(7.0, 205.0, 304.0, 11.0, &tf("Last try: {}", &[&last]), p.weak);
        if item.complete && f.button(140.0, 218.0, 54.0, 15.0, t("Open")) {
            open_path(&item.path());
        }
        if f.main_button(true, 200.0, 218.0, 54.0, 15.0, t("OK")) {
            return Some(true);
        }
        f.button(259.0, 218.0, 52.0, 15.0, t("Cancel")).then_some(false)
    });
    if done.flatten() == Some(true) {
        let overwrite = item.overwrite;
        let path = PathBuf::from(d.folder.trim());
        let moved = path != item.path();
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = clean_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let name = numbered_name(&name, |n| moved && app.taken(&folder, n, overwrite));
        if let Some(i) = app.item_mut(d.item) {
            i.description = d.description.clone();
            i.login = d.login.clone();
            i.password = d.password.clone();
            if !locked {
                if is_url(&d.url) {
                    i.url = d.url.trim().into();
                }
                i.referer = d.referer.trim().into();
            }
            if moved && !i.active() && !i.complete && i.segments.is_empty() {
                (i.folder, i.file_name) = (folder, name);
            }
        }
        app.dirty = true;
    }
    open && done.flatten().is_none()
}

// ---------------------------------------------------------------------------
// Options (dialogs 138, 143, 140, 290, 295, 139)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn options(
    app: &mut App,
    ctx: &egui::Context,
    id: u64,
    top: bool,
    tab: &mut usize,
    s: &mut Settings,
    category: &mut usize,
    limit: &mut Option<usize>,
    edit_category: &mut Option<(Option<usize>, Category)>,
    edit_limit: &mut Option<(Option<usize>, ServerLimit)>,
) -> bool {
    let nested = edit_category.is_some() || edit_limit.is_some();
    let (open, done) = dialog(ctx, id, top && !nested, t("Options"), 330.0, 272.0, |f| {
        let names = [t("General"), t("File types"), t("Save to"), t("Downloads"), t("Connection"), t("Proxy")];
        f.tabs(3.0, 0.0, &names, tab);
        let y = 21.0;
        match *tab {
            0 => options_general(f, s, y),
            1 => {
                f.text(9.0, y, 312.0, 12.0, t("Automatically start downloading the following file types:"));
                types_box(f, 9.0, y + 14.0, 312.0, 90.0, &mut s.auto_types);
                f.para(9.0, y + 109.0, 312.0, 24.0, t("Used for links found in the clipboard. Separate the types by spaces; an asterisk stands for any characters."));
                if f.button(9.0, y + 132.0, 70.0, 14.0, t("Default")) {
                    s.auto_types = AUTO_TYPES.into();
                }
            }
            2 => options_save_to(f, id, s, y, category, edit_category),
            3 => options_downloads(f, id, s, y),
            4 => options_connection(f, s, y, limit, edit_limit),
            _ => {
                f.check(9.0, y, 312.0, 12.0, &mut s.proxy_on, t("Use a proxy server"));
                f.text(9.0, y + 18.0, 60.0, 14.0, t("Address"));
                f.edit_with(72.0, y + 18.0, 249.0, 14.0, &mut s.proxy, |e| {
                    e.interactive(s.proxy_on).hint_text("http://user:password@host:port")
                });
                f.para(72.0, y + 36.0, 249.0, 24.0, t("Start the address with http://, socks4:// or socks5://."));
            }
        }
        if f.main_button(true, 212.0, 252.0, 54.0, 15.0, t("OK")) {
            return Some(true);
        }
        f.button(271.0, 252.0, 52.0, 15.0, t("Cancel")).then_some(false)
    });

    let mut close = false;
    if let Some((index, c)) = edit_category {
        close = category_editor(ctx, id, s, *index, c, category);
    }
    if close {
        *edit_category = None;
        close = false;
    }
    if let Some((index, l)) = edit_limit {
        close = limit_editor(ctx, id, s, *index, l);
    }
    if close {
        *edit_limit = None;
    }

    if done.flatten() == Some(true) {
        // What the dialog doesn't show may have changed while it was open.
        let old = &app.set;
        s.columns = old.columns.clone();
        s.queues = old.queues.clone();
        s.sort = old.sort;
        s.show_tree = old.show_tree;
        s.limiter_on = old.limiter_on;
        s.limiter_kb = old.limiter_kb;
        s.limiter_at_startup = old.limiter_at_startup;
        s.repair();
        app.set = s.clone();
        crate::lang::set(&app.set.language);
        crate::widgets::apply_theme(ctx, app.set.dark);
        app.save_settings();
    }
    open && done.flatten().is_none()
}

fn types_box(f: &mut Form, x: f32, y: f32, w: f32, h: f32, text: &mut String) {
    f.boxed(x, y, w, h, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(text)
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .desired_rows(6),
            );
        });
    });
}

fn options_general(f: &mut Form, s: &mut Settings, y: f32) {
    f.group(7.0, y, 316.0, 46.0, t("Links"));
    f.check(15.0, y + 13.0, 300.0, 12.0, &mut s.monitor_clipboard, t("Automatically start downloading of URLs placed to clipboard"));
    f.para(25.0, y + 27.0, 290.0, 14.0, t("Only for the file types on the next tab."));
    f.group(7.0, y + 54.0, 316.0, 74.0, t("Appearance"));
    f.text(15.0, y + 67.0, 80.0, 14.0, t("Language"));
    let languages: Vec<(String, String)> =
        crate::lang::LANGUAGES.iter().map(|l| (l.0.to_string(), l.1.to_string())).collect();
    f.combo("language", 100.0, y + 67.0, 110.0, &mut s.language, &languages);
    f.check(15.0, y + 87.0, 300.0, 12.0, &mut s.dark, t("Dark mode"));
    f.check(15.0, y + 103.0, 300.0, 12.0, &mut s.large_buttons, t("Large toolbar buttons"));
    f.group(7.0, y + 136.0, 316.0, 34.0, t("Questions"));
    f.check(15.0, y + 149.0, 300.0, 12.0, &mut s.confirm_delete, t("Ask before deleting downloads from the list"));
}

fn options_save_to(
    f: &mut Form,
    id: u64,
    s: &mut Settings,
    y: f32,
    category: &mut usize,
    edit: &mut Option<(Option<usize>, Category)>,
) {
    *category = (*category).min(s.categories.len() - 1);
    f.group(7.0, y, 316.0, 116.0, t("Categories, file types, folders"));
    f.text(15.0, y + 12.0, 60.0, 14.0, t("Category"));
    let names: Vec<(usize, String)> =
        s.categories.iter().enumerate().map(|(n, c)| (n, t_category(&c.name))).collect();
    f.combo(("save", id), 78.0, y + 12.0, 116.0, category, &names);
    if f.button(202.0, y + 12.0, 54.0, 14.0, t("New")) {
        let folder = s.download_dir.clone();
        *edit = Some((None, Category { folder, ..Default::default() }));
    }
    if f.button(261.0, y + 12.0, 54.0, 14.0, t("Edit...")) {
        *edit = Some((Some(*category), s.categories[*category].clone()));
    }
    let c = &mut s.categories[*category];
    let name = t_category(&c.name);
    let general = c.name == GENERAL;
    f.text(15.0, y + 32.0, 300.0, 11.0, &tf("Automatically put in \"{}\" category the following file types:", &[&name]));
    if general {
        f.shown(15.0, y + 45.0, 300.0, 14.0, t("Everything that fits no other category"));
    } else {
        f.edit(15.0, y + 45.0, 300.0, 14.0, &mut c.mask);
    }
    f.text(15.0, y + 65.0, 300.0, 11.0, &tf("Default download directory for \"{}\" category", &[&name]));
    let mut folder = c.folder.to_string_lossy().into_owned();
    if f.edit(15.0, y + 78.0, 241.0, 14.0, &mut folder).changed() {
        c.folder = folder.into();
    }
    if f.button(261.0, y + 78.0, 54.0, 14.0, t("Browse...")) {
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            c.folder = d;
        }
    }
    if !general && f.button(15.0, y + 97.0, 90.0, 14.0, t("Delete category")) {
        s.categories.remove(*category);
        *category = 0;
    }
    f.group(7.0, y + 124.0, 316.0, 48.0, t("All categories"));
    f.text(15.0, y + 135.0, 300.0, 11.0, t("Put every category's folder inside:"));
    let mut base = s.download_dir.to_string_lossy().into_owned();
    if f.edit(15.0, y + 148.0, 182.0, 14.0, &mut base).changed() {
        s.download_dir = base.into();
    }
    if f.button(202.0, y + 148.0, 54.0, 14.0, t("Browse...")) {
        if let Some(d) = rfd::FileDialog::new().pick_folder() {
            s.download_dir = d;
        }
    }
    if f.button(261.0, y + 148.0, 54.0, 14.0, t("Apply")) {
        for c in &mut s.categories {
            c.folder = if c.name == GENERAL { s.download_dir.clone() } else { s.download_dir.join(&c.name) };
        }
    }
    f.check(15.0, y + 182.0, 300.0, 12.0, &mut s.server_date, t("Set the file date as provided by the server"));
}

fn options_downloads(f: &mut Form, id: u64, s: &mut Settings, y: f32) {
    f.check(9.0, y, 312.0, 12.0, &mut s.show_file_info, t("Show Download File Info before a download starts"));
    f.check(9.0, y + 16.0, 312.0, 12.0, &mut s.show_complete, t("Show download complete dialog"));
    f.para(19.0, y + 31.0, 302.0, 12.0, t("These settings don't relate to queue processing."));
    f.rule(9.0, y + 46.0, 312.0);
    f.text(9.0, y + 52.0, 312.0, 11.0, t("If a duplicate download link is added:"));
    let choices = [
        (Duplicate::Ask, t("Ask what to do").to_string()),
        (Duplicate::Number, t("Add it again with a numbered file name").to_string()),
        (Duplicate::Overwrite, t("Add it again and overwrite the existing file").to_string()),
        (Duplicate::Resume, t("Show it if it is complete, otherwise resume it").to_string()),
    ];
    f.combo(("dup", id), 9.0, y + 65.0, 312.0, &mut s.duplicate, &choices);
    f.rule(9.0, y + 88.0, 312.0);
    f.text(9.0, y + 94.0, 312.0, 11.0, t("User-Agent for downloads:"));
    f.edit(9.0, y + 107.0, 312.0, 14.0, &mut s.user_agent);
}

fn options_connection(
    f: &mut Form,
    s: &mut Settings,
    y: f32,
    picked: &mut Option<usize>,
    edit: &mut Option<(Option<usize>, ServerLimit)>,
) {
    f.group(7.0, y, 316.0, 128.0, t("Max. connections number"));
    f.text(15.0, y + 12.0, 168.0, 14.0, t("Default max. conn. number"));
    let mut steps = vec![1u32, 2, 4, 8, 16, 24, 32];
    if !steps.contains(&s.max_connections) {
        steps.push(s.max_connections);
        steps.sort_unstable();
    }
    let steps: Vec<(u32, String)> = steps.into_iter().map(|n| (n, n.to_string())).collect();
    f.combo("connections", 190.0, y + 12.0, 60.0, &mut s.max_connections, &steps);
    f.rule(15.0, y + 32.0, 300.0);
    f.text(15.0, y + 34.0, 300.0, 11.0, t("Exceptions:"));
    f.boxed(15.0, y + 47.0, 240.0, 74.0, |ui| {
        if s.server_limits.is_empty() {
            centered(ui, t("No exceptions"));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (n, l) in s.server_limits.iter().enumerate() {
                if pick_row(ui, *picked == Some(n), &l.server, &l.connections.to_string()) {
                    *picked = Some(n);
                }
            }
        });
    });
    let at = picked.filter(|n| *n < s.server_limits.len());
    if f.button(261.0, y + 47.0, 54.0, 14.0, t("New")) {
        *edit = Some((None, ServerLimit { server: String::new(), connections: 4 }));
    }
    if f.button_if(at.is_some(), 261.0, y + 65.0, 54.0, 14.0, t("Delete")) {
        s.server_limits.remove(at.unwrap());
        *picked = None;
    }
    if f.button_if(at.is_some(), 261.0, y + 83.0, 54.0, 14.0, t("Edit...")) {
        *edit = Some((at, s.server_limits[at.unwrap()].clone()));
    }
    f.para(9.0, y + 134.0, 312.0, 24.0, t("Some servers allow only a few connections at once. Set a lower number for those servers here."));
    f.rule(9.0, y + 162.0, 312.0);
    let mut idle = s.idle_timeout_s as u32;
    f.text(9.0, y + 168.0, 200.0, 14.0, t("Restart a silent connection after"));
    f.number(214.0, y + 168.0, 34.0, 14.0, &mut idle, 5..=300);
    f.text(254.0, y + 168.0, 60.0, 14.0, t("seconds"));
    s.idle_timeout_s = idle as u64;
    f.text(9.0, y + 186.0, 200.0, 14.0, t("Restarts before giving up"));
    f.number(214.0, y + 186.0, 34.0, 14.0, &mut s.max_retries, 0..=50);
}

/// One line of a small list: text on the left, a value on the right.
fn pick_row(ui: &mut Ui, on: bool, left: &str, right: &str) -> bool {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, left));
    if on {
        ui.painter().rect_filled(r, 3.0, p.select);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, p.hover);
    }
    let inner = r.shrink2(vec2(6.0, 0.0));
    let galley = ui.painter().layout_no_wrap(right.to_string(), egui::FontId::proportional(12.5), p.weak);
    let split = inner.right() - galley.size().x;
    ui.painter().galley(pos2(split, r.center().y - galley.size().y / 2.0), galley, p.weak);
    line(ui.painter(), inner.with_max_x(split - 6.0), left, 12.5, p.text, Align::Min);
    resp.clicked()
}

/// Dialog 196, "categories". True when it closes.
fn category_editor(ctx: &egui::Context, id: u64, s: &mut Settings, index: Option<usize>, c: &mut Category, picked: &mut usize) -> bool {
    let built_in = index.is_some_and(|n| s.categories[n].name == GENERAL);
    let (open, done) = dialog(ctx, id * 1000 + 1, true, t("Category"), 322.0, 172.0, |f| {
        f.text(9.0, 2.0, 235.0, 11.0, t("Category name"));
        if index.is_some() {
            f.shown(9.0, 14.0, 238.0, 14.0, &t_category(&c.name));
        } else {
            f.edit(9.0, 14.0, 238.0, 14.0, &mut c.name);
        }
        f.text(9.0, 32.0, 238.0, 11.0, t("File types of this category:"));
        f.edit_with(9.0, 44.0, 238.0, 14.0, &mut c.mask, |e| e.interactive(!built_in).hint_text("avi mpg mpeg"));
        f.rule(9.0, 66.0, 302.0);
        f.check(9.0, 71.0, 302.0, 12.0, &mut c.sites_only, t("Only for files from the following sites:"));
        f.edit_with(9.0, 85.0, 302.0, 14.0, &mut c.sites, |e| e.interactive(c.sites_only).hint_text("*.example.org"));
        f.text(9.0, 101.0, 302.0, 11.0, t("Separate sites by spaces. An asterisk stands for any characters."));
        f.rule(9.0, 117.0, 302.0);
        f.text(9.0, 121.0, 302.0, 11.0, t("Save future downloads of this category to:"));
        let mut folder = c.folder.to_string_lossy().into_owned();
        if f.edit(9.0, 134.0, 246.0, 14.0, &mut folder).changed() {
            c.folder = folder.into();
        }
        if f.button(261.0, 134.0, 50.0, 14.0, t("Browse...")) {
            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                c.folder = d;
            }
        }
        let name = c.name.trim();
        let used = index.is_none() && s.categories.iter().any(|x| x.name.eq_ignore_ascii_case(name));
        if used {
            f.colored(9.0, 153.0, 240.0, 12.0, t("This name is already in use."), pal().bad);
        }
        if f.main_button(!name.is_empty() && !used, 261.0, 14.0, 50.0, 14.0, t("OK")) {
            return Some(true);
        }
        f.button(261.0, 34.0, 50.0, 14.0, t("Cancel")).then_some(false)
    });
    if done.flatten() == Some(true) {
        c.name = c.name.trim().into();
        match index {
            Some(n) => s.categories[n] = c.clone(),
            None => {
                let at = s.categories.iter().position(|x| x.name == GENERAL).unwrap_or(0);
                s.categories.insert(at, c.clone());
                *picked = at;
            }
        }
    }
    !open || done.flatten().is_some()
}

/// Dialog 150, "Max. connections number for a server". True when it closes.
fn limit_editor(ctx: &egui::Context, id: u64, s: &mut Settings, index: Option<usize>, l: &mut ServerLimit) -> bool {
    let (open, done) = dialog(ctx, id * 1000 + 2, true, t("Max. connections number for a server"), 221.0, 89.0, |f| {
        f.text(7.0, 3.0, 207.0, 11.0, t("Server"));
        f.edit_with(7.0, 15.0, 207.0, 14.0, &mut l.server, |e| e.hint_text("*.example.org"));
        f.para(7.0, 31.0, 207.0, 12.0, t("You may use an asterisk as a wildcard."));
        f.text(7.0, 47.0, 150.0, 14.0, t("Max. connections number"));
        f.number(166.0, 47.0, 48.0, 14.0, &mut l.connections, 1..=32);
        if f.main_button(!l.server.trim().is_empty(), 53.0, 69.0, 54.0, 14.0, t("OK")) {
            return Some(true);
        }
        f.button(115.0, 69.0, 54.0, 14.0, t("Cancel")).then_some(false)
    });
    if done.flatten() == Some(true) {
        l.server = l.server.trim().into();
        match index {
            Some(n) => s.server_limits[n] = l.clone(),
            None => s.server_limits.push(l.clone()),
        }
    }
    !open || done.flatten().is_some()
}

// ---------------------------------------------------------------------------
// Scheduler (dialogs 308, 300, 307)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn scheduler(
    app: &mut App,
    ctx: &egui::Context,
    id: u64,
    top: bool,
    queues: &mut Vec<Queue>,
    current: &mut u32,
    tab: &mut usize,
    picked: &mut Option<u64>,
    new_name: &mut Option<String>,
) -> bool {
    if !queues.iter().any(|q| q.id == *current) {
        *current = MAIN_QUEUE;
    }
    let naming = new_name.is_some();
    let mut commit = false;
    let mut start = None;
    let (open, done) = dialog(ctx, id, top && !naming, t("Scheduler"), 434.0, 286.0, |f| {
        f.icon(8.0, 3.0, 24.0, Icon::Scheduler);
        f.text(28.0, 4.0, 96.0, 13.0, t("Queues"));
        f.boxed(7.0, 22.0, 118.0, 236.0, |ui| {
            for q in queues.iter() {
                let n = app.items.iter().filter(|i| i.queue == Some(q.id)).count();
                if pick_row(ui, q.id == *current, &t_queue(&q.name), &n.to_string()) {
                    *current = q.id;
                    *picked = None;
                }
            }
        });
        let q = queues.iter_mut().find(|q| q.id == *current).unwrap();
        f.title(140.0, 3.0, 286.0, 13.0, &t_queue(&q.name));
        // Tabs sit right of the queue list.
        f.tabs(138.0, 17.0, &[t("Schedule"), t("Files in the queue")], tab);
        if *tab == 0 {
            schedule_page(f, id, q);
        } else {
            queue_files(f, app, q, picked);
        }
        let built_in = *current <= SYNC_QUEUE;
        if f.button(7.0, 264.0, 60.0, 15.0, t("New queue")) {
            *new_name = Some(String::new());
        }
        if f.button_if(!built_in, 71.0, 264.0, 54.0, 15.0, t("Delete")) {
            queues.retain(|q| q.id != *current);
        }
        if app.running.contains(current) {
            if f.button(140.0, 264.0, 70.0, 15.0, t("Stop")) {
                app.stop_queue(*current);
            }
        } else if f.button(140.0, 264.0, 70.0, 15.0, t("Start now")) {
            commit = true;
            start = Some(*current);
        }
        if f.main_button(true, 312.0, 264.0, 54.0, 15.0, t("Apply")) {
            commit = true;
        }
        f.button(372.0, 264.0, 54.0, 15.0, t("Close"))
    });
    let mut named = None;
    if let Some(name) = new_name {
        // Dialog 310.
        let (open, answer) = dialog(ctx, id * 1000 + 3, true, t("New queue"), 186.0, 62.0, |f| {
            f.text(7.0, 5.0, 172.0, 12.0, t("Enter a name for the new queue"));
            let e = f.edit(7.0, 20.0, 172.0, 14.0, name);
            focus_once(f.ui, id * 1000 + 3, &e);
            let enter = f.ui.input(|i| i.key_pressed(egui::Key::Enter));
            if f.main_button(!name.trim().is_empty(), 36.0, 42.0, 54.0, 14.0, t("OK")) || enter {
                return Some(true);
            }
            f.button(98.0, 42.0, 54.0, 14.0, t("Cancel")).then_some(false)
        });
        if answer.flatten().is_some() || !open {
            named = Some((answer.flatten() == Some(true)).then(|| name.trim().to_string()));
        }
    }
    if let Some(name) = named {
        *new_name = None;
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            let next = queues.iter().map(|q| q.id).max().unwrap_or(SYNC_QUEUE) + 1;
            queues.push(Queue { id: next, name, ..Default::default() });
            *current = next;
        }
    }
    if commit {
        app.set.queues = queues.clone();
        for i in &mut app.items {
            if i.queue.is_some_and(|q| !queues.iter().any(|x| x.id == q)) {
                i.queue = Some(MAIN_QUEUE);
            }
        }
        app.dirty = true;
        app.note = t("The schedule was saved").into();
        app.save_settings();
        if let Some(q) = start {
            app.start_queue(q);
        }
    }
    open && done != Some(true)
}

fn schedule_page(f: &mut Form, id: u64, q: &mut Queue) {
    let (x, y) = (142.0, 37.0);
    if f.radio(x, y, 130.0, 12.0, !q.periodic, t("One-time downloading")) {
        q.periodic = false;
    }
    if f.radio(x + 141.0, y, 140.0, 12.0, q.periodic, t("Periodic synchronization")) {
        q.periodic = true;
    }
    f.rule(x, y + 15.0, 284.0);
    f.check(x, y + 18.0, 280.0, 12.0, &mut q.start_on_launch, t("Start download on program startup"));
    f.rule(x, y + 33.0, 284.0);
    f.check(x, y + 38.0, 118.0, 12.0, &mut q.start_on, t("Start download at"));
    f.clock(x + 122.0, y + 37.0, &mut q.start, q.start_on);
    let day_row = |f: &mut Form, days: &mut [bool; 7], on: bool, y: f32| {
        let names = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        for (n, name) in names.into_iter().enumerate() {
            let (col, row) = ((n / 3) as f32, (n % 3) as f32);
            let mut child = f.ui.new_child(egui::UiBuilder::new().id_salt(("day", n)));
            if !on {
                child.disable();
            }
            let mut inner = Form { ui: &mut child, origin: f.origin, k: f.k };
            inner.check(x + 62.0 + col * 74.0, y + row * 12.0, 73.0, 12.0, &mut days[n], t(name));
        }
    };
    if q.periodic {
        f.check(x, y + 56.0, 118.0, 12.0, &mut q.every_on, t("Start again every"));
        f.number(x + 122.0, y + 55.0, 22.0, 14.0, &mut q.every.0, 0..=999);
        f.text(x + 148.0, y + 55.0, 30.0, 14.0, t("hours"));
        f.number(x + 180.0, y + 55.0, 22.0, 14.0, &mut q.every.1, 0..=59);
        f.text(x + 206.0, y + 55.0, 30.0, 14.0, t("min"));
        f.colored(x + 3.0, y + 75.0, 56.0, 12.0, t("Daily"), pal().weak);
    } else {
        if f.radio(x + 3.0, y + 56.0, 70.0, 12.0, q.once, t("Once at")) {
            q.once = true;
            if q.once_date.is_empty() {
                q.once_date = chrono::Local::now().format("%Y-%m-%d").to_string();
            }
        }
        if q.once {
            let mut shown = q.once_date.clone();
            let ok = chrono::NaiveDate::parse_from_str(&shown, "%Y-%m-%d").is_ok();
            let color = if ok { pal().text } else { pal().bad };
            f.edit_with(x + 122.0, y + 55.0, 62.0, 14.0, &mut shown, |e| e.text_color(color));
            q.once_date = shown;
            f.colored(x + 188.0, y + 55.0, 90.0, 14.0, t("year-month-day"), pal().weak);
        }
        if f.radio(x + 3.0, y + 75.0, 58.0, 12.0, !q.once, t("Daily")) {
            q.once = false;
        }
    }
    day_row(f, &mut q.days, !q.once || q.periodic, y + 75.0);
    f.rule(x, y + 114.0, 284.0);
    f.check(x, y + 119.0, 118.0, 12.0, &mut q.stop_on, t("Stop download at"));
    f.clock(x + 122.0, y + 118.0, &mut q.stop, q.stop_on);
    f.check(x, y + 135.0, 236.0, 12.0, &mut q.retries_on, t("Number of retries for each file if downloading failed:"));
    f.number(x + 246.0, y + 134.0, 32.0, 14.0, &mut q.retries, 1..=999);
    f.rule(x, y + 152.0, 284.0);
    f.check(x, y + 156.0, 280.0, 12.0, &mut q.open_on, t("Open the following file when done:"));
    let on = q.open_on;
    f.edit_with(x, y + 170.0, 264.0, 14.0, &mut q.open_file, |e| e.interactive(on));
    if f.button_if(on, x + 268.0, y + 170.0, 16.0, 14.0, "…") {
        if let Some(p) = rfd::FileDialog::new().pick_file() {
            q.open_file = p.to_string_lossy().into_owned();
        }
    }
    f.check(x, y + 190.0, 280.0, 12.0, &mut q.exit_when_done, t("Exit the program when done"));
    f.check(x, y + 204.0, 280.0, 12.0, &mut q.turn_off, t("Turn off computer when done"));
    let _ = id;
}

fn queue_files(f: &mut Form, app: &mut App, q: &mut Queue, picked: &mut Option<u64>) {
    let (x, y) = (142.0, 37.0);
    f.text(x, y, 60.0, 14.0, t("Download"));
    f.number(x + 62.0, y, 30.0, 14.0, &mut q.files_at_once, 1..=20);
    f.text(x + 97.0, y, 180.0, 14.0, t("files at the same time"));
    let rows: Vec<usize> = (0..app.items.len()).filter(|&n| app.items[n].queue == Some(q.id)).collect();
    f.boxed(x, y + 19.0, 284.0, 178.0, |ui| {
        if rows.is_empty() {
            centered(ui, t("This queue is empty"));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for &n in &rows {
                let i = &app.items[n];
                let state = if i.complete { t("Complete").into() } else { format!("{:.0}%", i.progress() * 100.0) };
                if pick_row(ui, *picked == Some(i.id), &i.file_name, &state) {
                    *picked = Some(i.id);
                }
            }
        });
    });
    let at = rows.iter().position(|&n| Some(app.items[n].id) == *picked);
    let by = y + 202.0;
    if f.button_if(at.is_some_and(|a| a > 0), x, by, 62.0, 14.0, t("Move up")) {
        app.items.swap(rows[at.unwrap()], rows[at.unwrap() - 1]);
        app.dirty = true;
    }
    if f.button_if(at.is_some_and(|a| a + 1 < rows.len()), x + 66.0, by, 62.0, 14.0, t("Move down")) {
        app.items.swap(rows[at.unwrap()], rows[at.unwrap() + 1]);
        app.dirty = true;
    }
    if f.button_if(at.is_some(), x + 194.0, by, 90.0, 14.0, t("Delete from queue")) {
        app.items[rows[at.unwrap()]].queue = None;
        app.dirty = true;
        *picked = None;
    }
}

// ---------------------------------------------------------------------------
// Batch download (dialog 226) and a list of links
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn batch_dialog(
    app: &mut App,
    ctx: &egui::Context,
    id: u64,
    top: bool,
    url: &mut String,
    letters: &mut bool,
    from: &mut String,
    to: &mut String,
    size: &mut u32,
) -> bool {
    let urls = batch_urls(url.trim(), *letters, from, to, *size as usize);
    let good = !urls.is_empty() && is_url(&urls[0]);
    let (open, done) = dialog(ctx, id, top, t("Batch download"), 316.0, 204.0, |f| {
        f.para(7.0, 3.0, 302.0, 38.0, t("BATCH_NOTE"));
        f.text(7.0, 44.0, 40.0, 14.0, t("Address"));
        let e = f.edit_with(50.0, 44.0, 259.0, 14.0, url, |e| e.hint_text("https://example.org/pictures/img*.jpg"));
        focus_once(f.ui, id, &e);
        f.group(7.0, 62.0, 302.0, 54.0, t("Replace asterisk to"));
        if f.radio(15.0, 75.0, 74.0, 12.0, !*letters, t("Numbers")) && *letters {
            *letters = false;
            (*from, *to) = ("0".into(), "100".into());
        }
        if f.radio(92.0, 75.0, 74.0, 12.0, *letters, t("Letters")) && !*letters {
            *letters = true;
            (*from, *to) = ("a".into(), "z".into());
        }
        f.text(15.0, 94.0, 33.0, 14.0, t("From:"));
        f.edit(50.0, 94.0, 40.0, 14.0, from);
        f.text(104.0, 94.0, 30.0, 14.0, t("To:"));
        f.edit(136.0, 94.0, 40.0, 14.0, to);
        if !*letters {
            f.text(196.0, 94.0, 66.0, 14.0, t("Wildcard size"));
            f.number(268.0, 94.0, 32.0, 14.0, size, 1..=9);
        }
        for (y, name, at) in [
            (123.0, "First file:", 0),
            (136.0, "Second file:", 1),
            (158.0, "Last file:", urls.len().saturating_sub(1)),
        ] {
            f.colored(7.0, y, 60.0, 12.0, t(name), pal().weak);
            if good {
                f.text(68.0, y, 241.0, 12.0, urls.get(at).map_or("", String::as_str));
            }
        }
        f.colored(68.0, 147.0, 40.0, 11.0, if good { "…" } else { "" }, pal().weak);
        if good {
            f.colored(7.0, 183.0, 160.0, 14.0, &tf("{} files", &[&urls.len()]), pal().weak);
        }
        if f.main_button(good, 182.0, 183.0, 58.0, 14.0, t("OK")) {
            return Some(true);
        }
        f.button(250.0, 183.0, 58.0, 14.0, t("Cancel")).then_some(false)
    });
    if done.flatten() == Some(true) {
        app.open(Kind::Links { rows: urls.into_iter().map(|u| (true, u)).collect() });
    }
    open && done.flatten().is_none()
}

/// A web page and the files on it: pick which ones to download.
fn grabber(app: &mut App, ctx: &egui::Context, id: u64, top: bool, g: &mut Grab) -> bool {
    g.take();
    let mut load = false;
    let (open, done) = dialog(ctx, id, top, t("Grab a page"), 430.0, 250.0, |f| {
        f.text(7.0, 4.0, 36.0, 14.0, t("Address"));
        let e = f.edit_with(44.0, 4.0, 300.0, 14.0, &mut g.url, |e| e.hint_text("https://"));
        focus_once(f.ui, id, &e);
        let can_load = !g.loading && !g.url.trim().is_empty();
        if f.button_if(can_load, 350.0, 4.0, 60.0, 14.0, t("Load")) {
            load = true;
        }
        let head = if g.page.is_empty() {
            g.status.clone()
        } else {
            format!("{} - {}", g.page, g.status)
        };
        f.text(7.0, 21.0, 416.0, 12.0, &head);
        let only = g.only_files;
        f.boxed(7.0, 35.0, 416.0, 168.0, |ui| {
            let shown: Vec<usize> = (0..g.rows.len())
                .filter(|i| !only || !extension(&crate::grab::name_of(&g.rows[*i].1)).is_empty())
                .collect();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 21.0, shown.len(), |ui, range| {
                for at in &shown[range] {
                    let row = &mut g.rows[*at];
                    ui.horizontal(|ui| {
                        ui.set_height(21.0);
                        ui.checkbox(&mut row.0, "");
                        let name = crate::grab::name_of(&row.1);
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        icons::file(ui.painter(), r, &app.set.category_for(&row.1, &name));
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                        let split = r.left() + r.width() * 0.34;
                        line(ui.painter(), r.with_max_x(split - 6.0), &name, 12.5, pal().text, Align::Min);
                        line(ui.painter(), r.with_min_x(split), &row.1, 12.0, pal().weak, Align::Min);
                    });
                }
            });
        });
        f.check(7.0, 208.0, 200.0, 12.0, &mut g.only_files, t("Only files, not links"));
        if f.button(7.0, 226.0, 66.0, 15.0, t("Check all")) {
            g.rows.iter_mut().for_each(|r| r.0 = true);
        }
        if f.button(78.0, 226.0, 66.0, 15.0, t("Clear all")) {
            g.rows.iter_mut().for_each(|r| r.0 = false);
        }
        let n = g.rows.iter().filter(|r| r.0).count();
        f.colored(152.0, 226.0, 120.0, 15.0, &tf("{} files", &[&n]), pal().weak);
        if f.main_button(n > 0, 300.0, 226.0, 60.0, 15.0, t("OK")) {
            return Some(true);
        }
        f.button(364.0, 226.0, 59.0, 15.0, t("Cancel")).then_some(false)
    });
    if load {
        g.start(app);
    }
    if done.flatten() == Some(true) {
        app.add_many(g.rows.iter().filter(|r| r.0).map(|r| r.1.clone()).collect());
    }
    open && done.flatten().is_none()
}

fn links(app: &mut App, ctx: &egui::Context, id: u64, top: bool, rows: &mut [(bool, String)]) -> bool {
    let (open, done) = dialog(ctx, id, top, t("Choose the files to download"), 400.0, 232.0, |f| {
        f.text(7.0, 3.0, 386.0, 12.0, t("Choose the files to add to the main download queue:"));
        f.boxed(7.0, 18.0, 386.0, 184.0, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 21.0, rows.len(), |ui, range| {
                for (on, url) in &mut rows[range] {
                    ui.horizontal(|ui| {
                        ui.set_height(21.0);
                        ui.checkbox(on, "");
                        let name = name_from_url(url);
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        icons::file(ui.painter(), r, &app.set.category_for(url, &name));
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                        let split = r.left() + r.width() * 0.36;
                        line(ui.painter(), r.with_max_x(split - 8.0), &name, 12.5, pal().text, Align::Min);
                        line(ui.painter(), r.with_min_x(split), url, 12.0, pal().weak, Align::Min);
                    });
                }
            });
        });
        if f.button(7.0, 211.0, 66.0, 15.0, t("Check all")) {
            rows.iter_mut().for_each(|r| r.0 = true);
        }
        if f.button(78.0, 211.0, 66.0, 15.0, t("Clear all")) {
            rows.iter_mut().for_each(|r| r.0 = false);
        }
        let n = rows.iter().filter(|r| r.0).count();
        f.colored(152.0, 211.0, 100.0, 15.0, &tf("{} files", &[&n]), pal().weak);
        if f.main_button(n > 0, 262.0, 211.0, 66.0, 15.0, t("OK")) {
            return Some(true);
        }
        f.button(333.0, 211.0, 60.0, 15.0, t("Cancel")).then_some(false)
    });
    if done.flatten() == Some(true) {
        app.add_many(rows.iter().filter(|r| r.0).map(|r| r.1.clone()).collect());
    }
    open && done.flatten().is_none()
}

/// Catches video a browser plays: the proxy, and what it has kept so far.
fn video(app: &mut App, ctx: &egui::Context, id: u64, top: bool, v: &mut Video) -> bool {
    // The list lives in the app, so it survives this window being closed.
    let running = app.catch.as_ref().is_some_and(|s| s.running());
    let address = app.catch.as_ref().map(|s| s.address()).unwrap_or_default();
    let folder = app.catch.as_ref().map(|s| s.folder.clone());
    let rows = match &v.sample {
        Some(rows) => rows.clone(),
        None => app.catch.as_ref().map(|s| s.entries()).unwrap_or_default(),
    };
    let (caught, sealed) = app.catch.as_ref().map(|s| s.counts()).unwrap_or((0, 0));
    if v.picked.is_some_and(|p| p >= rows.len()) {
        v.picked = None;
    }

    let mut start = false;
    let mut stop = false;
    let mut copy = false;
    let mut open_folder = false;
    let mut open_file = false;
    let mut again: Option<String> = None;
    let mut pick: Option<usize> = None;

    let (open, done) = dialog(ctx, id, top, t("Catch video and FLV"), 520.0, 250.0, |f| {
        if running {
            if f.button(7.0, 4.0, 90.0, 15.0, t("Stop catching")) {
                stop = true;
            }
            f.colored(103.0, 4.0, 168.0, 15.0, &address, pal().text);
            if f.button(278.0, 4.0, 58.0, 15.0, t("Copy")) {
                copy = true;
            }
        } else {
            if f.button(7.0, 4.0, 90.0, 15.0, t("Start catching")) {
                start = true;
            }
            f.colored(103.0, 4.0, 168.0, 15.0, t("Not listening"), pal().weak);
        }
        f.text(7.0, 21.0, 506.0, 12.0, t("Set this address as the browser's proxy to keep the video it plays"));

        f.boxed(7.0, 35.0, 506.0, 166.0, |ui| {
            if rows.is_empty() {
                f_note(ui, t("Nothing caught yet"));
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 21.0, rows.len(), |ui, range| {
                for at in range {
                    let e = &rows[at];
                    ui.horizontal(|ui| {
                        ui.set_height(21.0);
                        let chosen = v.picked == Some(at);
                        let (dot, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        icons::file(ui.painter(), dot, "video");
                        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
                        if chosen {
                            ui.painter().rect_filled(r, 2.0, pal().select_soft);
                        }
                        if response.clicked() {
                            pick = Some(at);
                        }
                        let name_end = r.left() + r.width() * 0.30;
                        let about_end = r.left() + r.width() * 0.66;
                        let size_end = r.left() + r.width() * 0.80;
                        let span = |from: f32, to: f32| Rect::from_min_max(pos2(from, r.top()), pos2(to, r.bottom()));
                        line(ui.painter(), span(r.left(), name_end - 6.0), &e.name, 12.5, pal().text, Align::Min);
                        line(ui.painter(), span(name_end, about_end - 6.0), &e.about(), 12.0, pal().weak, Align::Min);
                        let size = if e.bytes > 0 { size_text(e.bytes) } else { String::new() };
                        line(ui.painter(), span(about_end, size_end - 6.0), &size, 12.0, pal().weak, Align::Min);
                        let (word, color) = match e.state {
                            crate::capture::State::Catching => (t("Catching..."), pal().weak),
                            crate::capture::State::Saved => (t("Whole"), pal().good),
                            crate::capture::State::Broken => (t("Incomplete"), pal().bad),
                        };
                        line(ui.painter(), span(size_end, r.right()), word, 12.0, color, Align::Min);
                    });
                }
            });
        });

        let note = if !v.note.is_empty() {
            v.note.clone()
        } else if running {
            tf("{} videos caught, {} https pages passed through", &[&caught, &sealed])
        } else {
            String::new()
        };
        f.colored(7.0, 205.0, 380.0, 12.0, &note, pal().weak);

        if f.button(7.0, 226.0, 88.0, 15.0, t("Open folder")) {
            open_folder = true;
        }
        let picked = v.picked.and_then(|p| rows.get(p));
        if f.button_if(picked.is_some(), 99.0, 226.0, 48.0, 15.0, t("Open")) {
            open_file = true;
        }
        if f.button_if(picked.is_some(), 151.0, 226.0, 122.0, 15.0, t("Add to the list")) {
            again = picked.map(|e| e.url.clone());
        }
        if f.button(453.0, 226.0, 60.0, 15.0, t("Close")) {
            return Some(false);
        }
        None::<bool>
    });

    if let Some(at) = pick {
        v.picked = Some(at);
        v.note.clear();
        if let Some(e) = rows.get(at) {
            // A file with no length in it says why in the line below the list.
            let mut parts = vec![e.at.clone()];
            if let Some(r) = &e.report {
                parts.push(r.container());
            }
            if !e.about().is_empty() {
                parts.push(e.about());
            }
            if e.state == crate::capture::State::Broken && !e.note.is_empty() {
                parts.push(crate::lang::error(&e.note));
            }
            v.note = parts.join("  ·  ");
        }
    }
    if start && !app.preview {
        match app.catch_start() {
            Ok(port) => v.note = tf("Listening on 127.0.0.1:{}", &[&port]),
            Err(e) => v.note = e,
        }
    }
    if stop {
        app.catch_stop();
        v.note = t("Catching is off").to_string();
    }
    if copy {
        app.copy_text(&address);
        v.note = t("The proxy address was copied").to_string();
    }
    if open_folder {
        if let Some(folder) = &folder {
            open_path(folder);
        }
    }
    if open_file {
        if let Some(e) = v.picked.and_then(|p| rows.get(p)) {
            open_path(&e.path);
        }
    }
    if let Some(url) = again {
        app.add_many(vec![url]);
    }
    // The list changes while a video arrives, so keep drawing.
    if running {
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
    open && done.flatten() != Some(false)
}

/// A single line in the middle of an empty list.
fn f_note(ui: &mut Ui, text: &str) {
    ui.add_space(60.0);
    centered(ui, text);
}
