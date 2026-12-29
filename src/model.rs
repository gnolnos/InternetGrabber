// Settings, categories, queues and download entries, and how they are saved.
//
// MECHANICS.md records where each default comes from.

use crate::engine::Run;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Categories
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    pub name: String,
    pub folder: PathBuf,
    /// Extensions separated by spaces; `r0*` style wildcards are allowed.
    pub mask: String,
    /// Sites this category is limited to, when `sites_only` is on.
    pub sites: String,
    pub sites_only: bool,
    pub remember_path: bool,
}

pub const GENERAL: &str = "General";

/// File types per category.
pub fn default_categories(base: &Path) -> Vec<Category> {
    let make = |name: &str, mask: &str| Category {
        name: name.into(),
        folder: if name == GENERAL { base.into() } else { base.join(name) },
        mask: mask.into(),
        ..Default::default()
    };
    vec![
        make("Compressed", "zip rar r0* r1* arj gz sit sitx sea ace bz2 7z"),
        make("Documents", "doc pdf ppt pps docx pptx"),
        make("Music", "mp3 wav wma mpa ram ra aac aif m4a tsa"),
        make("Programs", "exe msi"),
        make(
            "Video",
            "avi mpg mpe mpeg asf wmv mov qt rm mp4 flv m4v webm ogv ogg mkv ts tsv",
        ),
        make(GENERAL, ""),
    ]
}

pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 8 => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// `*` stands for any run of characters, the only wildcard the original names.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text.as_str();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.to_ascii_lowercase()
}

// ---------------------------------------------------------------------------
// Queues and the scheduler
// ---------------------------------------------------------------------------

pub const MAIN_QUEUE: u32 = 1;
pub const SYNC_QUEUE: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    pub id: u32,
    pub name: String,
    /// "Download N files at the same time": 4 for the built-in queues.
    pub files_at_once: u32,
    pub periodic: bool,
    pub start_on_launch: bool,
    pub start_on: bool,
    pub start: (u32, u32),
    pub every_on: bool,
    pub every: (u32, u32),
    pub once: bool,
    pub once_date: String,
    /// Sunday first.
    pub days: [bool; 7],
    pub stop_on: bool,
    pub stop: (u32, u32),
    pub retries_on: bool,
    pub retries: u32,
    pub open_on: bool,
    pub open_file: String,
    pub exit_when_done: bool,
    pub turn_off: bool,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            files_at_once: 4,
            periodic: false,
            start_on_launch: false,
            start_on: false,
            // 23:00 to 07:30, every day, both off.
            start: (23, 0),
            every_on: false,
            every: (2, 0),
            once: false,
            once_date: String::new(),
            days: [true; 7],
            stop_on: false,
            stop: (7, 30),
            retries_on: true,
            retries: 10,
            open_on: false,
            open_file: String::new(),
            exit_when_done: false,
            turn_off: false,
        }
    }
}

pub fn default_queues() -> Vec<Queue> {
    vec![
        Queue {
            id: MAIN_QUEUE,
            name: "Main download queue".into(),
            ..Default::default()
        },
        Queue {
            id: SYNC_QUEUE,
            name: "Synchronization queue".into(),
            periodic: true,
            ..Default::default()
        },
    ]
}

// ---------------------------------------------------------------------------
// List columns, in their usual order
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Col {
    Name,
    Added,
    Queue,
    Size,
    Status,
    TimeLeft,
    Rate,
    LastTry,
    Description,
    SaveTo,
    Referer,
}

impl Col {
    pub fn title(self) -> &'static str {
        match self {
            Col::Name => "File Name",
            Col::Added => "Date Added",
            Col::Queue => "Q",
            Col::Size => "Size",
            Col::Status => "Status",
            Col::TimeLeft => "Time left",
            Col::Rate => "Transfer rate",
            Col::LastTry => "Last Try Date",
            Col::Description => "Description",
            Col::SaveTo => "Save To",
            Col::Referer => "Referer",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Column {
    pub col: Col,
    pub width: f32,
    pub visible: bool,
}

/// Order and visibility are the original's; widths are larger
/// because this window is.
pub fn default_columns() -> Vec<Column> {
    let c = |col, width, visible| Column { col, width, visible };
    vec![
        c(Col::Name, 262.0, true),
        c(Col::Added, 130.0, false),
        c(Col::Queue, 24.0, true),
        c(Col::Size, 82.0, true),
        c(Col::Status, 96.0, true),
        c(Col::TimeLeft, 114.0, true),
        c(Col::Rate, 104.0, true),
        c(Col::LastTry, 138.0, true),
        c(Col::Description, 170.0, true),
        c(Col::SaveTo, 220.0, false),
        c(Col::Referer, 200.0, false),
    ]
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Duplicate {
    Ask,
    Number,
    Overwrite,
    Resume,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerLimit {
    /// `host` or `scheme://host`; asterisks allowed.
    pub server: String,
    pub connections: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    pub max_connections: u32,
    pub server_limits: Vec<ServerLimit>,
    pub connect_timeout_s: u64,
    pub idle_timeout_s: u64,
    pub max_retries: u32,
    pub limiter_on: bool,
    pub limiter_kb: u32,
    pub limiter_at_startup: bool,
    pub auto_types: String,
    pub monitor_clipboard: bool,
    pub categories: Vec<Category>,
    pub show_file_info: bool,
    pub show_complete: bool,
    pub duplicate: Duplicate,
    pub server_date: bool,
    pub user_agent: String,
    pub proxy_on: bool,
    pub proxy: String,
    pub confirm_delete: bool,
    /// The browser window was shown once by itself.
    pub browsers_shown: bool,
    pub queues: Vec<Queue>,
    pub columns: Vec<Column>,
    pub sort: Option<(Col, bool)>,
    pub show_tree: bool,
    pub large_buttons: bool,
    pub dark: bool,
    pub language: String,
}

pub const AUTO_TYPES: &str = "3GP 7Z AAC ACE AIF APK ARJ ASF AVI BIN BZ2 EXE GZ GZIP IMG ISO LZH M4A M4V MKV MOV MP3 MP4 MPA MPE MPEG MPG MSI MSU OGG OGV PDF PLJ PPS PPT QT R0* R1* RA RAR RM SEA SIT SITX TAR TIF TIFF WAV WMA WMV Z ZIP";

impl Default for Settings {
    fn default() -> Self {
        let dir = dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
            .unwrap_or_else(|| PathBuf::from("."));
        let vietnamese = sys_locale::get_locale().is_some_and(|l| l.starts_with("vi"));
        Self {
            categories: default_categories(&dir),
            download_dir: dir,
            max_connections: 8, // when nothing is saved yet
            server_limits: Vec::new(),
            connect_timeout_s: 300,
            idle_timeout_s: 30,
            max_retries: 3,
            limiter_on: false,
            limiter_kb: 10,
            limiter_at_startup: false,
            auto_types: AUTO_TYPES.into(),
            monitor_clipboard: false,
            show_file_info: true,
            show_complete: true,
            duplicate: Duplicate::Ask,
            server_date: false,
            user_agent: format!("Mozilla/5.0 (compatible; InternetGrabber/{})", env!("CARGO_PKG_VERSION")),
            proxy_on: false,
            proxy: String::new(),
            confirm_delete: true,
            browsers_shown: false,
            queues: default_queues(),
            columns: default_columns(),
            sort: None,
            show_tree: true,
            large_buttons: true,
            dark: false,
            language: if vietnamese { "vi" } else { "en" }.into(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    // Another place for the settings and the list, for example on a USB stick.
    if let Some(dir) = std::env::var_os("INTERNETGRABBER_HOME") {
        return dir.into();
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("InternetGrabber")
}

/// Writes through a temporary file, so a crash never leaves half a file.
fn write_json<T: Serialize>(name: &str, value: &T) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let tmp = dir.join(format!("{name}.new"));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(name));
        }
    }
}

/// Held by the program while it is open.
pub struct OnlyOne(#[allow(dead_code)] std::fs::File);

/// `None` when the program is open already. That one then gets the link (or an
/// empty line, which only brings its window to the front).
pub fn only_one(link: Option<&str>) -> Option<OnlyOne> {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(file) = std::fs::File::create(dir.join("open.lock")) else { return None };
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {
            let links = link.map(|url| Link { url: url.into(), ..Default::default() });
            leave(&Incoming { links: links.into_iter().collect(), ..Default::default() });
            None
        }
        _ => Some(OnlyOne(file)),
    }
}

/// Whether a window of the program is open.
pub fn is_open() -> bool {
    std::fs::File::open(config_dir().join("open.lock"))
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// A link from outside: a browser, or a second start of the program.
#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Link {
    pub url: String,
    pub name: String,
    pub referer: String,
    pub cookie: String,
}

#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Incoming {
    pub links: Vec<Link>,
    pub user_agent: String,
}

/// Leaves links for the open window. Cookies may be among them, so only this
/// user can read the file, and it is gone once the window has read it.
pub fn leave(what: &Incoming) -> bool {
    let dir = config_dir().join("incoming");
    let Ok(text) = serde_json::to_vec(what) else { return false };
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("{stamp:020}-{}", std::process::id());
    let new = dir.join(format!("{name}.new"));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(&new).and_then(|mut f| std::io::Write::write_all(&mut f, &text)).is_ok()
        && std::fs::rename(&new, dir.join(format!("{name}.json"))).is_ok()
}

/// Takes what was left, oldest first.
pub fn incoming() -> Vec<Incoming> {
    let Ok(dir) = std::fs::read_dir(config_dir().join("incoming")) else { return Vec::new() };
    let mut files: Vec<PathBuf> = dir
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            std::fs::remove_file(p).ok()?;
            serde_json::from_slice(&bytes).ok()
        })
        .collect()
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = std::fs::read_to_string(config_dir().join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.repair();
        if s.limiter_at_startup {
            s.limiter_on = true;
        }
        s
    }

    /// Puts back anything a hand-edited or older file is missing.
    pub fn repair(&mut self) {
        for q in default_queues().into_iter().rev() {
            if !self.queues.iter().any(|x| x.id == q.id) {
                self.queues.insert(0, q);
            }
        }
        if !self.categories.iter().any(|c| c.name == GENERAL) {
            self.categories.push(Category {
                name: GENERAL.into(),
                folder: self.download_dir.clone(),
                ..Default::default()
            });
        }
        for c in default_columns() {
            if !self.columns.iter().any(|x| x.col == c.col) {
                self.columns.push(c);
            }
        }
        self.max_connections = self.max_connections.clamp(1, 32);
    }

    pub fn save(&self) {
        write_json("settings.json", self);
    }

    pub fn queue(&self, id: u32) -> Option<&Queue> {
        self.queues.iter().find(|q| q.id == id)
    }

    pub fn category_for(&self, url: &str, name: &str) -> String {
        let ext = extension(name);
        let host = host_of(url);
        self.categories
            .iter()
            .filter(|c| c.name != GENERAL && !ext.is_empty())
            .find(|c| {
                c.mask.split_whitespace().any(|m| wildcard(m, &ext))
                    && (!c.sites_only || c.sites.split_whitespace().any(|s| wildcard(s, &host)))
            })
            .map_or_else(|| GENERAL.to_string(), |c| c.name.clone())
    }

    pub fn folder_for(&self, category: &str) -> PathBuf {
        self.categories
            .iter()
            .find(|c| c.name == category)
            .map_or_else(|| self.download_dir.clone(), |c| c.folder.clone())
    }

    /// The default number, or the one set for this server under "Exceptions"
    /// (the exceptions table in Options).
    pub fn connections_for(&self, url: &str) -> u32 {
        let host = host_of(url);
        let scheme = url.split_once("://").map_or("", |(s, _)| s).to_ascii_lowercase();
        self.server_limits
            .iter()
            .find(|l| {
                let server = l.server.trim().trim_end_matches('/');
                match server.split_once("://") {
                    Some((s, h)) => s.eq_ignore_ascii_case(&scheme) && wildcard(h, &host),
                    None => wildcard(server, &host),
                }
            })
            .map_or(self.max_connections, |l| l.connections)
            .clamp(1, 32)
    }

    pub fn is_auto_type(&self, name: &str) -> bool {
        let ext = extension(name);
        !ext.is_empty() && self.auto_types.split_whitespace().any(|m| wildcard(m, &ext))
    }
}

// ---------------------------------------------------------------------------
// Download entries
// ---------------------------------------------------------------------------

/// One byte range of the file. `end` is inclusive, `done` counts the bytes
/// already on disk from `start`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub done: u64,
    /// The connection filling it right now.
    #[serde(skip)]
    pub owner: Option<usize>,
}

impl Segment {
    pub fn pos(&self) -> u64 {
        self.start + self.done
    }
    pub fn remaining(&self) -> u64 {
        (self.end + 1).saturating_sub(self.pos())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    pub url: String,
    pub file_name: String,
    pub folder: PathBuf,
    pub category: String,
    pub description: String,
    pub referer: String,
    pub login: String,
    /// Kept in memory only.
    #[serde(skip)]
    pub password: String,
    /// The browser's sign-in for this file; kept in memory only too.
    #[serde(skip)]
    pub cookie: String,
    /// The browser the link came from; empty for this program's own name.
    pub user_agent: String,
    pub queue: Option<u32>,
    pub complete: bool,
    pub overwrite: bool,
    /// 0 while the size is unknown.
    pub total: u64,
    pub segments: Vec<Segment>,
    pub resumable: Option<bool>,
    pub etag: String,
    pub last_modified: String,
    pub added: i64,
    pub last_try: i64,
    pub error: String,
    pub fails: u32,
    /// This file's own speed limit in KB/sec.
    pub limit_on: bool,
    pub limit_kb: u32,
    pub limit_keep: bool,

    #[serde(skip)]
    pub run: Option<Arc<Run>>,
    /// Smoothed bytes per second, kept by the window.
    #[serde(skip)]
    pub rate: f64,
    #[serde(skip)]
    pub last_done: u64,
    #[serde(skip)]
    pub started_by_queue: bool,
}

impl Item {
    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    pub fn done(&self) -> u64 {
        match &self.run {
            Some(run) => run.done(),
            None if self.complete => self.total,
            None => self.segments.iter().map(|s| s.done).sum(),
        }
    }

    pub fn progress(&self) -> f32 {
        if self.complete {
            1.0
        } else if self.total == 0 {
            0.0
        } else {
            (self.done() as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join(&self.file_name)
    }

    pub fn part_path(&self) -> PathBuf {
        part_path(&self.folder, &self.file_name)
    }

    pub fn seconds_left(&self) -> Option<u64> {
        if self.active() && self.total > 0 && self.rate > 1.0 {
            Some((self.total.saturating_sub(self.done()) as f64 / self.rate) as u64)
        } else {
            None
        }
    }
}

pub fn part_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.part"))
}

#[derive(Deserialize)]
struct OldItem {
    url: String,
    file_name: String,
    folder: String,
    category: String,
    #[serde(default)]
    description: String,
    status: String,
}

pub fn load_items() -> Vec<Item> {
    if let Ok(text) = std::fs::read_to_string(config_dir().join("downloads.json")) {
        return serde_json::from_str(&text).unwrap_or_default();
    }
    // First start after version 0.1, which kept its list in another file (and
    // wrote its sample rows there too: those point at example.* hosts).
    let Ok(text) = std::fs::read_to_string(config_dir().join("list.json")) else {
        return Vec::new();
    };
    let old: Vec<OldItem> = serde_json::from_str(&text).unwrap_or_default();
    old.into_iter()
        .filter(|o| !host_of(&o.url).contains("example."))
        .enumerate()
        .map(|(i, o)| {
            let mut item = Item {
                id: i as u64 + 1,
                url: o.url,
                file_name: o.file_name,
                folder: o.folder.into(),
                category: o.category,
                description: o.description,
                added: now(),
                ..Default::default()
            };
            if o.status == "Complete" {
                if let Ok(meta) = std::fs::metadata(item.path()) {
                    item.complete = true;
                    item.total = meta.len();
                }
            }
            item
        })
        .collect()
}

pub fn save_items(items: &[Item]) {
    let rows: Vec<Item> = items
        .iter()
        .map(|i| {
            let mut row = i.clone();
            if let Some(run) = &i.run {
                run.copy_into(&mut row);
            }
            row
        })
        .collect();
    write_json("downloads.json", &rows);
}

// ---------------------------------------------------------------------------
// File names
// ---------------------------------------------------------------------------

/// Makes a name from the internet safe to use as a file name on all three
/// systems: no folders, no reserved characters, no reserved Windows names.
pub fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let mut out = cleaned.trim().trim_matches('.').trim().to_string();
    while out.len() > 200 {
        // Shorten the stem and keep the extension.
        let ext = extension(&out);
        let cut = if ext.is_empty() { out.len() } else { out.len() - ext.len() - 1 };
        let mut stem = out[..cut].to_string();
        stem.pop();
        out = if ext.is_empty() { stem } else { format!("{stem}.{ext}") };
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        out.insert(0, '_');
    }
    if out.is_empty() {
        out = "download".into();
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len() + 0)
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok())
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn name_from_url(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.split_once("://").map_or(path, |(_, r)| r);
    let last = path.split_once('/').map_or("", |(_, p)| p.rsplit('/').next().unwrap_or(""));
    clean_name(&percent_decode(last))
}

/// `name.zip`, `name_2.zip`, `name_3.zip`… the first one nobody uses.
pub fn numbered_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.into();
    }
    let ext = extension(name);
    let stem = if ext.is_empty() { name } else { &name[..name.len() - ext.len() - 1] };
    let dot = if ext.is_empty() { "" } else { &name[stem.len()..] };
    (2..)
        .map(|n| format!("{stem}_{n}{dot}"))
        .find(|n| !taken(n))
        .unwrap()
}

/// Every http(s) address in a text, in order, without repeats.
pub fn find_urls(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || "\"'<>".contains(c)) {
        let word = word.trim_end_matches([',', ';', ')']);
        if is_url(word) && !out.iter().any(|u| u == word) {
            out.push(word.to_string());
        }
    }
    out
}

pub fn is_url(text: &str) -> bool {
    let t = text.trim();
    let lower = t.get(..8).unwrap_or(t).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !host_of(t).is_empty()
        && !t.contains(char::is_whitespace)
}

// ---------------------------------------------------------------------------
// Batch download: one asterisk becomes a number or a letter (dialog 226)
// ---------------------------------------------------------------------------

pub fn batch_urls(pattern: &str, letters: bool, from: &str, to: &str, size: usize) -> Vec<String> {
    let mut out = Vec::new();
    if !pattern.contains('*') {
        return out;
    }
    if letters {
        let (Some(a), Some(b)) = (from.chars().next(), to.chars().next()) else {
            return out;
        };
        if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() {
            for c in a..=b {
                if c.is_ascii_alphabetic() {
                    out.push(pattern.replacen('*', &c.to_string(), 1));
                }
            }
        }
    } else if let (Ok(a), Ok(b)) = (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        for n in (a..=b).take(10_000) {
            out.push(pattern.replacen('*', &format!("{n:0size$}"), 1));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Texts for sizes, speeds and times
// ---------------------------------------------------------------------------

pub fn now() -> i64 {
    chrono::Local::now().timestamp()
}

pub fn date_text(ts: i64) -> String {
    use chrono::TimeZone;
    if ts == 0 {
        return String::new();
    }
    match chrono::Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%d/%m/%Y %H:%M").to_string(),
        _ => String::new(),
    }
}

fn scaled(bytes: f64) -> (f64, &'static str) {
    const UNITS: [&str; 5] = ["Bytes", "KB", "MB", "GB", "TB"];
    let mut v = bytes;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    (v, UNITS[u])
}

pub fn size_text(bytes: u64) -> String {
    let (v, unit) = scaled(bytes as f64);
    if unit == "Bytes" {
        format!("{bytes} Bytes")
    } else {
        format!("{v:.2} {unit}")
    }
}

/// 1234567 as "1,234,567".
pub fn bytes_text(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut out = String::new();
    for (n, c) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn rate_text(bps: f64) -> String {
    if bps < 1.0 {
        return String::new();
    }
    let (v, unit) = scaled(bps);
    if unit == "Bytes" {
        crate::lang::tf("{} Bytes/sec", &[&(v as u64)])
    } else {
        crate::lang::tf(&format!("{{}} {unit}/sec"), &[&format!("{v:.2}")])
    }
}

/// A length of time: hours and minutes, minutes and seconds, or seconds.
pub fn time_text(s: u64) -> String {
    use crate::lang::tf;
    if s >= 3600 {
        tf("{} hour(s) {} min", &[&(s / 3600), &(s % 3600 / 60)])
    } else if s >= 60 {
        tf("{} min {} sec", &[&(s / 60), &(s % 60)])
    } else {
        tf("{} sec", &[&s])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        let mut s = Settings::default();
        s.categories = default_categories(Path::new("/dl"));
        s
    }

    #[test]
    fn categories_follow_the_file_type() {
        let s = settings();
        let cat = |n: &str| s.category_for("https://a.org/x", n);
        assert_eq!(cat("movie.MKV"), "Video");
        assert_eq!(cat("part.r01"), "Compressed");
        assert_eq!(cat("setup.msi"), "Programs");
        assert_eq!(cat("thesis.pdf"), "Documents");
        assert_eq!(cat("song.m4a"), "Music");
        assert_eq!(cat("README"), GENERAL);
        assert_eq!(s.folder_for("Video"), Path::new("/dl").join("Video"));
        assert_eq!(s.folder_for(GENERAL), Path::new("/dl"));
    }

    #[test]
    fn server_exceptions_change_the_connection_count() {
        let mut s = settings();
        assert_eq!(s.connections_for("https://a.org/f"), 8);
        s.server_limits.push(ServerLimit { server: "*.slow.org".into(), connections: 2 });
        s.server_limits.push(ServerLimit { server: "http://a.org".into(), connections: 1 });
        assert_eq!(s.connections_for("https://dl.slow.org/f"), 2);
        assert_eq!(s.connections_for("http://a.org/f"), 1);
        assert_eq!(s.connections_for("https://a.org/f"), 8);
    }

    #[test]
    fn schedule_defaults_are_the_originals() {
        let q = &default_queues()[0];
        assert_eq!((q.start, q.stop), ((23, 0), (7, 30)));
        assert_eq!(q.days, [true; 7]);
        assert_eq!(q.files_at_once, 4);
        assert!(!q.start_on && !q.stop_on);
    }

    #[test]
    fn names_from_the_internet_are_safe() {
        assert_eq!(name_from_url("https://a.org/d/My%20File.zip?x=/y"), "My File.zip");
        assert_eq!(name_from_url("https://a.org"), "download");
        assert_eq!(name_from_url("https://a.org/%"), "%");
        assert_eq!(clean_name("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("con.txt"), "_con.txt");
        assert_eq!(clean_name("a:b?.txt"), "a_b_.txt");
        assert!(clean_name(&format!("{}.zip", "ă".repeat(300))).ends_with(".zip"));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["a.zip", "a_2.zip", "b"];
        let f = |n: &str| numbered_name(n, |x| taken.contains(&x));
        assert_eq!(f("a.zip"), "a_3.zip");
        assert_eq!(f("b"), "b_2");
        assert_eq!(f("c.zip"), "c.zip");
    }

    #[test]
    fn batches_replace_the_asterisk() {
        let n = batch_urls("http://a.org/img*.jpg", false, "1", "3", 3);
        assert_eq!(n[0], "http://a.org/img001.jpg");
        assert_eq!(n.len(), 3);
        let l = batch_urls("http://a.org/*.jpg", true, "a", "c", 1);
        assert_eq!(l.last().unwrap(), "http://a.org/c.jpg");
        assert!(batch_urls("http://a.org/x", false, "1", "3", 1).is_empty());
    }

    #[test]
    fn addresses_are_found_in_text() {
        let u = find_urls("see https://a.org/x.zip, and <http://b.org/y> https://a.org/x.zip ftp://c");
        assert_eq!(u, ["https://a.org/x.zip", "http://b.org/y"]);
        assert!(!is_url("https://"));
    }
}
