// Data model: configuration, categories, queues and download entries.
//
// Defaults in this file come from app/MECHANICS.md, which records where each
// number was read in the original program.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::Mutex;

#[allow(dead_code)]
pub const CONFIG_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Categories (default names and file-type masks read from the original)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Category {
    pub name: String,
    pub folder: String,
    /// Space separated list of extensions; `r0*` style wildcards are allowed.
    pub mask: String,
    /// Category number the original stores under its own key (`ID`).
    /// General 0, Programs 1, Music 2, Video 3, Documents 5, Compressed 7,
    /// read from the constructor of CIDMFoldersTree (0x4cd490).
    #[serde(default)]
    pub id: u32,
}

/// Default categories, in the order the original creates them: the five typed
/// categories first (Compressed, Documents, Music, Programs, Video — the order
/// of the calls in `CIDMFoldersTree` at 0x4cd490), then the General fallback.
pub fn default_categories(download_dir: &str) -> Vec<Category> {
    let base = download_dir.trim_end_matches(['/', '\\']).to_string();
    let make = |id: u32, name: &str, mask: &str| Category {
        name: name.to_string(),
        folder: format!("{}/{}", base, name),
        mask: mask.to_string(),
        id,
    };
    vec![
        make(
            7,
            "Compressed",
            "zip rar r0* r1* arj gz sit sitx sea ace bz2 7z",
        ),
        make(5, "Documents", "doc pdf ppt pps docx pptx"),
        make(2, "Music", "mp3 wav wma mpa ram ra aac aif m4a tsa"),
        make(1, "Programs", "exe msi"),
        make(
            3,
            "Video",
            "avi mpg mpe mpeg asf wmv mov qt rm mp4 flv m4v webm ogv ogg mkv ts tsv",
        ),
        make(0, "General", ""),
    ]
}

/// Extension of a URL path, lower case, without the dot.
pub fn url_extension(url: &str) -> Option<String> {
    let no_query = url.split(['?', '#']).next().unwrap_or(url);
    let last = no_query.rsplit('/').next().unwrap_or("");
    let ext = last.rsplit_once('.')?.1;
    if ext.is_empty() || ext.len() > 8 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

fn mask_matches(mask: &str, ext: &str) -> bool {
    mask.split_whitespace().any(|m| {
        let m = m.to_ascii_lowercase();
        if let Some(prefix) = m.strip_suffix('*') {
            ext.starts_with(prefix)
        } else {
            m == ext
        }
    })
}

pub fn category_for(cats: &[Category], url: &str) -> String {
    if let Some(ext) = url_extension(url) {
        for c in cats {
            if c.name.eq_ignore_ascii_case("General") {
                continue;
            }
            if mask_matches(&c.mask, &ext) {
                return c.name.clone();
            }
        }
    }
    "General".to_string()
}

pub fn folder_for(cats: &[Category], name: &str) -> PathBuf {
    cats.iter()
        .find(|c| c.name == name)
        .map(|c| PathBuf::from(&c.folder))
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Scheduler {
    pub enabled: bool,
    pub hour: u32,
    pub minute: u32,
    /// Sunday .. Saturday
    pub days: [bool; 7],
    pub start_queue: bool,
    pub exit_when_done: bool,
    pub last_fired: String,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self {
            enabled: false,
            hour: 1,
            minute: 0,
            // Monday .. Friday, like a working-week schedule
            days: [false, true, true, true, true, true, false],
            start_queue: true,
            exit_when_done: false,
            last_fired: String::new(),
        }
    }
}

impl Scheduler {
    /// The day set as the numbers the queue file holds. This rebuild writes
    /// 0 Sunday .. 6 Saturday in the order of `days`; which number the original
    /// gave each day was not recovered, because FUN_004a2280 only ever reads the
    /// file back as a set of longs.
    pub fn day_numbers(&self) -> Vec<i64> {
        self.days
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .map(|(i, _)| i as i64)
            .collect()
    }

    pub fn set_day_numbers(&mut self, numbers: &[i64]) {
        self.days = [false; 7];
        for n in numbers {
            if (0..7).contains(n) {
                self.days[*n as usize] = true;
            }
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub download_dir: String,
    /// "Default max. conn. number" in the original options dialog.
    pub max_connections: u32,
    /// "Max. connections number for a server".
    pub max_connections_per_server: u32,
    /// Per-server caps, keyed `scheme://host` — the original keeps these under
    /// `Software\DownloadManager\MCN\<scheme>://<host>`, value `number`
    /// (DWORD), written by CMcn::Set (0x503180).
    #[serde(default)]
    pub server_connection_caps: std::collections::BTreeMap<String, u32>,
    /// Long wait used while the server answers a connection.
    pub connect_timeout_s: u64,
    /// Short wait for data once a connection is open.
    pub idle_timeout_s: u64,
    /// "Connection restarted because of timeout (1/2/3)".
    pub max_retries: u32,
    /// 0 means no limit ("bUseSpeedLimiter" off).
    pub speed_limit_bps: u64,
    /// The 4-byte switch `bUseSpeedLimiter` (`FUN_005c03c0`, 0x5c03c0). While
    /// it is off the original deletes both speed-limit values, so an off
    /// limiter never leaves a rate behind.
    pub speed_limiter_on: bool,
    /// Files downloaded at the same time from one queue.
    pub max_simultaneous: u32,
    /// "Automatically start downloading the following extensions"
    pub auto_start_types: String,
    pub categories: Vec<Category>,
    pub scheduler: Scheduler,
}

impl Default for Config {
    fn default() -> Self {
        let dir = default_download_dir();
        Self {
            categories: default_categories(&dir),
            download_dir: dir,
            max_connections: 8,
            max_connections_per_server: 8,
            server_connection_caps: Default::default(),
            // FUN_00595410 (0x595410) / FUN_005ad2e0 (0x5ad2e0): 300 s while the
            // connection waits for the server, 30 s once data flows.
            connect_timeout_s: crate::engine::wait_seconds(true),
            idle_timeout_s: crate::engine::wait_seconds(false),
            max_retries: 3,
            speed_limit_bps: 0,
            speed_limiter_on: false,
            max_simultaneous: 1,
            auto_start_types: "3GP 7Z AAC ACE AIF APK ARJ ASF AVI BIN BZ2 EXE GZ GZIP IMG ISO LZH M4A M4V MKV MOV MP3 MP4 MPA MPE MPEG MPG MSI MSU OGG OGV PDF PLJ PPS PPT QT RA RAR RM RAR SIT SITX SEA ACE DOC DOCX XLS XLSX PPTX TSV WAV WMA WMV WEBM ZIP".to_string(),
            scheduler: Scheduler::default(),
        }
    }
}

pub fn default_download_dir() -> String {
    if let Ok(home) = std::env::var("USERPROFILE") {
        return format!("{}\\Downloads", home);
    }
    if let Ok(home) = std::env::var("HOME") {
        return format!("{}/Downloads", home);
    }
    ".".to_string()
}

pub fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("InternetGrabber");
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("internetgrabber");
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config/internetgrabber")
}

impl Config {
    pub fn load() -> Self {
        let path = config_dir().join("config.json");
        let mut cfg: Config = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Config::default(),
        };
        // FUN_005c0440 (0x5c0440) reads the switch first and the rate only when
        // that value exists, so a rate saved without its switch never throttles.
        let switch = if cfg.speed_limiter_on { Some(1) } else { None };
        cfg.apply_saved_speed_limit(switch, Some(cfg.speed_limit_bps));
        cfg
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        // FUN_005c03c0 (0x5c03c0) deletes both speed-limit values while the
        // limiter is off, so an off limiter must not leave a rate behind.
        let mut out = self.clone();
        if self.saved_speed_limit().is_none() {
            out.speed_limit_bps = 0;
        }
        if let Ok(text) = serde_json::to_string_pretty(&out) {
            let _ = std::fs::write(dir.join("config.json"), text);
        }
    }

    /// Drops every learned per-server cap, the delete side of FUN_00502ba0
    /// (0x502ba0) applied to the whole list.
    pub fn forget_all_server_caps(&mut self) {
        let keys: Vec<String> = self.server_connection_caps.keys().cloned().collect();
        for key in keys {
            self.forget_server_cap(&key);
        }
    }

    pub fn category_folder(&self, category: &str) -> PathBuf {
        folder_for(&self.categories, category)
    }

    pub fn connections(&self) -> u32 {
        self.max_connections
            .min(self.max_connections_per_server)
            .clamp(1, 32)
    }

    /// The cap the original keeps per server (`MCN\<scheme>://<host>`), or none.
    pub fn server_cap(&self, url: &str) -> Option<u32> {
        let key = scheme_host(url)?;
        self.server_connection_caps.get(&key).copied()
    }

    /// Connections this download is allowed: the general numbers, further cut
    /// by the per-server cap when the original has learned one for that host.
    pub fn connections_for(&self, url: &str) -> u32 {
        let base = self.connections();
        match self.server_cap(url) {
            Some(cap) => base.min(cap.clamp(1, 32)).max(1),
            None => base,
        }
    }

    /// Records the number of connections a host last tolerated, the way
    /// FUN_00503180 (0x503180) writes the DWORD `number` under
    /// `Software\DownloadManager\MCN\<scheme>://<host>`.
    pub fn record_server_cap(&mut self, url: &str, number: u32) {
        if let Some(key) = scheme_host(url) {
            self.server_connection_caps.insert(key, number.clamp(1, 32));
        }
    }

    /// Forgets a host's cap, the way FUN_00502ba0 (0x502ba0) deletes the MCN
    /// subkey named `<scheme>://<host>`.
    pub fn forget_server_cap(&mut self, url: &str) {
        if let Some(key) = scheme_host(url) {
            self.server_connection_caps.remove(&key);
        }
    }

    /// The rate the limiter should actually enforce: nothing while the switch
    /// is off, whatever the stored rate says.
    pub fn effective_speed_limit(&self) -> u64 {
        if self.speed_limiter_on {
            self.speed_limit_bps
        } else {
            0
        }
    }

    /// What the original writes when the limiter is saved (FUN_005c03c0,
    /// 0x5c03c0): the 4-byte switch `bUseSpeedLimiter` and the 8-byte rate
    /// `psnSpeedLimit` (stored as type 0, REG_NONE) — both, and only while the
    /// limiter is on. `None` means the original deletes both values instead,
    /// which is what an off limiter leaves behind.
    pub fn saved_speed_limit(&self) -> Option<(u32, u64)> {
        if self.speed_limiter_on {
            Some((1, self.speed_limit_bps))
        } else {
            None
        }
    }

    /// The load side (FUN_005c0440, 0x5c0440): the switch is read first and the
    /// rate only when that switch value exists, so a rate with no switch is
    /// ignored. A missing switch leaves the limiter off.
    pub fn apply_saved_speed_limit(&mut self, switch: Option<u32>, rate: Option<u64>) {
        match switch {
            Some(on) => {
                self.speed_limiter_on = on != 0;
                if let Some(bps) = rate {
                    self.speed_limit_bps = bps;
                }
            }
            None => {
                self.speed_limiter_on = false;
            }
        }
    }

    /// Writes the queue schedule files the original keeps next to its settings
    /// (`%s\Scheduler\q_%s.dt`, 0x781b40).
    pub fn write_queue_schedules(&self) {
        let dir = config_dir().join("Scheduler");
        let _ = std::fs::create_dir_all(&dir);
        let text = dt_text(&self.scheduler.day_numbers());
        for queue in 1..=2u32 {
            let _ = std::fs::write(dir.join(format!("q_{}.dt", queue)), &text);
        }
    }

    /// Reads a queue schedule file back, when one exists.
    pub fn read_queue_schedule(&self, queue: u32) -> Option<Vec<i64>> {
        let path = config_dir()
            .join("Scheduler")
            .join(format!("q_{}.dt", queue));
        let text = std::fs::read_to_string(path).ok()?;
        Some(parse_dt_text(&text))
    }
}

/// A queue's schedule file is a space separated list of decimal integers:
/// FUN_004a17d0 (0x4a17d0) writes `<base>\Scheduler\q_<n>.dt` that way and
/// FUN_004a2280 (0x4a2280) reads it back by scanning every space separated
/// field with `sscanf("%ld")`.
pub fn dt_text(numbers: &[i64]) -> String {
    numbers
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse_dt_text(text: &str) -> Vec<i64> {
    text.split_whitespace().filter_map(|f| f.parse().ok()).collect()
}

/// The scheme numbers the original uses when it files a server's connection
/// cap (FUN_00503180, 0x503180): it turns the number into a prefix and writes
/// `MCN\<prefix><host>`. The table read out of the code is 0 ftp://,
/// 1 http://, 2 https://, 4 rtmp://, 5 rtmpt://, and every other number falls
/// through to mms://.
pub fn scheme_number(scheme: &str) -> u32 {
    match scheme.to_ascii_lowercase().as_str() {
        "ftp" => 0,
        "http" => 1,
        "https" => 2,
        "rtmp" => 4,
        "rtmpt" => 5,
        _ => 3, // mms:// and the fallback branch of 0x503180
    }
}

/// The prefix a scheme number stands for, in the original's own order.
pub fn scheme_prefix(number: u32) -> &'static str {
    match number {
        0 => "ftp://",
        1 => "http://",
        2 => "https://",
        4 => "rtmp://",
        5 => "rtmpt://",
        _ => "mms://",
    }
}

/// `scheme://host` for a URL, the key the original files a server's cap under.
pub fn scheme_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    // The original builds this name from the scheme number's prefix, so a
    // scheme outside its table is filed under mms:// as well.
    Some(format!(
        "{}{}",
        scheme_prefix(scheme_number(scheme)),
        host.to_ascii_lowercase()
    ))
}

// ---------------------------------------------------------------------------
// Download entries
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Queued,
    Connecting,
    Downloading,
    Stopped,
    Complete,
    Failed,
}

impl Status {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Status::Queued => "Queued",
            Status::Connecting => "Connecting...",
            Status::Downloading => "Downloading",
            Status::Stopped => "Stopped",
            Status::Complete => "Complete",
            Status::Failed => "Error",
        }
    }
    pub fn is_active(self) -> bool {
        matches!(self, Status::Connecting | Status::Downloading)
    }
}

/// One byte range of the file. `end` is inclusive, `done` counts bytes
/// already written inside that range.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub done: u64,
}

impl Segment {
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start) + 1
    }
    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.done)
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct PartMeta {
    pub url: String,
    pub total: u64,
    pub resumable: bool,
    pub connections: u32,
    pub segments: Vec<Segment>,
}

/// State shared between the window and the worker threads.
pub struct Shared {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub status: Mutex<Status>,
    pub segments: Mutex<Vec<Segment>>,
    pub cancel: AtomicBool,
    pub connections: AtomicU32,
    pub error: Mutex<Option<String>>,
    pub rate_bps: AtomicU64,
    pub resumable: AtomicBool,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            total: AtomicU64::new(0),
            done: AtomicU64::new(0),
            status: Mutex::new(Status::Queued),
            segments: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
            connections: AtomicU32::new(0),
            error: Mutex::new(None),
            rate_bps: AtomicU64::new(0),
            resumable: AtomicBool::new(false),
        }
    }
    pub fn status(&self) -> Status {
        *self.status.lock().unwrap()
    }
    pub fn set_status(&self, s: Status) {
        *self.status.lock().unwrap() = s;
    }
}

pub struct Item {
    pub id: u64,
    pub url: String,
    pub file_name: String,
    pub folder: PathBuf,
    pub category: String,
    pub description: String,
    pub queue: String,
    pub added: String,
    pub shared: std::sync::Arc<Shared>,
}

impl Item {
    pub fn new(id: u64, url: &str, category: &str, folder: PathBuf, queue: &str) -> Self {
        let file_name = file_name_from_url(url);
        Self {
            id,
            url: url.to_string(),
            file_name,
            folder,
            category: category.to_string(),
            description: String::new(),
            queue: queue.to_string(),
            added: now_clock(),
            shared: std::sync::Arc::new(Shared::new()),
        }
    }

    pub fn data_path(&self) -> PathBuf {
        self.folder.join(format!("{}.idmpart", self.file_name))
    }
    pub fn meta_path(&self) -> PathBuf {
        self.folder.join(format!("{}.idmpart.json", self.file_name))
    }
    pub fn final_path(&self) -> PathBuf {
        self.folder.join(&self.file_name)
    }

    pub fn total(&self) -> u64 {
        self.shared.total.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn done(&self) -> u64 {
        self.shared.done.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn progress(&self) -> f32 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            (self.done() as f32 / total as f32).clamp(0.0, 1.0)
        }
    }
    pub fn rate(&self) -> u64 {
        self.shared.rate_bps.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn connections(&self) -> u32 {
        self.shared
            .connections
            .load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn status(&self) -> Status {
        self.shared.status()
    }
    pub fn set_status(&self, s: Status) {
        self.shared.set_status(s);
    }
}

pub fn file_name_from_url(url: &str) -> String {
    let no_frag = url.split('#').next().unwrap_or(url);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    let last = no_query.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let decoded = percent_decode(last);
    let name = decoded.trim();
    if name.is_empty() {
        return "download".to_string();
    }
    // Keep the name usable on every platform.
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').to_string();
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn now_clock() -> String {
    // Local time is unavailable without extra crates, so a monotonic-free
    // wall clock is built from the system time in UTC.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_clock(now as i64)
}

pub fn format_clock(secs: i64) -> String {
    let secs = if secs < 0 { 0 } else { secs };
    let days = secs / 86400;
    let rem = secs % 86400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    // Days since 1970-01-01, civil-from-days conversion.
    let (y, mo, d) = civil_from_days(days);
    format!("{:02}/{:02}/{:04} {:02}:{:02}", d, mo, y, h, m)
}

/// Howard Hinnant's civil_from_days.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return "?".to_string();
    }
    let units = ["Bytes", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, units[0])
    } else {
        format!("{:.2} {}", value, units[unit])
    }
}

pub fn format_rate(bytes_per_s: u64) -> String {
    if bytes_per_s == 0 {
        "".to_string()
    } else {
        format!("{}/sec", format_size(bytes_per_s))
    }
}

pub fn format_eta(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "".to_string();
    }
    let s = seconds as u64;
    if s >= 3600 {
        format!("{} hr {} min", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{} min {} sec", s / 60, s % 60)
    } else {
        format!("{} sec", s)
    }
}

// ---------------------------------------------------------------------------
// Saved list (survives restarts so unfinished downloads can resume)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedItem {
    pub url: String,
    pub file_name: String,
    pub folder: String,
    pub category: String,
    pub description: String,
    pub queue: String,
    pub added: String,
    pub status: String,
}

pub fn save_list(items: &[std::sync::Arc<Item>]) {
    let rows: Vec<SavedItem> = items
        .iter()
        .map(|i| SavedItem {
            url: i.url.clone(),
            file_name: i.file_name.clone(),
            folder: i.folder.display().to_string(),
            category: i.category.clone(),
            description: i.description.clone(),
            queue: i.queue.clone(),
            added: i.added.clone(),
            status: format!("{:?}", i.status()),
        })
        .collect();
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string_pretty(&rows) {
        let _ = std::fs::write(dir.join("list.json"), text);
    }
}

pub fn load_list() -> Vec<SavedItem> {
    let path = config_dir().join("list.json");
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_ids_match_the_original() {
        let cats = default_categories("/tmp/dl");
        let get = |n: &str| cats.iter().find(|c| c.name == n).unwrap().id;
        assert_eq!(get("General"), 0);
        assert_eq!(get("Programs"), 1);
        assert_eq!(get("Music"), 2);
        assert_eq!(get("Video"), 3);
        assert_eq!(get("Documents"), 5);
        assert_eq!(get("Compressed"), 7);
        // General is the fallback and carries no mask; it is created last.
        assert_eq!(cats.last().unwrap().name, "General");
        assert!(cats.last().unwrap().mask.is_empty());
    }

    #[test]
    fn server_key_is_scheme_and_host_only() {
        assert_eq!(
            scheme_host("http://Example.COM:8080/a/b.zip?x=1").as_deref(),
            Some("http://example.com:8080")
        );
        assert_eq!(
            scheme_host("https://files.example.org/x").as_deref(),
            Some("https://files.example.org")
        );
        assert_eq!(scheme_host("not a url"), None);
    }

    #[test]
    fn per_server_cap_cuts_the_connection_count() {
        let mut cfg = Config::default();
        cfg.download_dir = "/tmp/dl".to_string();
        cfg.max_connections = 8;
        cfg.max_connections_per_server = 8;
        assert_eq!(cfg.connections_for("http://a.example/f"), 8);

        cfg.server_connection_caps
            .insert("http://a.example".to_string(), 2);
        assert_eq!(cfg.connections_for("http://a.example/f"), 2);
        // A different host keeps the general number.
        assert_eq!(cfg.connections_for("http://b.example/f"), 8);
        // A cap can never drop below one connection or above the ceiling.
        cfg.server_connection_caps
            .insert("http://a.example".to_string(), 99);
        assert_eq!(cfg.connections_for("http://a.example/f"), 8);
        cfg.server_connection_caps
            .insert("http://a.example".to_string(), 0);
        assert_eq!(cfg.connections_for("http://a.example/f"), 1);
    }

    #[test]
    fn scheme_numbers_follow_the_original_table() {
        // FUN_00503180, 0x503180
        assert_eq!(scheme_number("ftp"), 0);
        assert_eq!(scheme_number("http"), 1);
        assert_eq!(scheme_number("HTTPS"), 2);
        assert_eq!(scheme_number("mms"), 3);
        assert_eq!(scheme_number("rtmp"), 4);
        assert_eq!(scheme_number("rtmpt"), 5);
        assert_eq!(scheme_prefix(0), "ftp://");
        assert_eq!(scheme_prefix(2), "https://");
        assert_eq!(scheme_prefix(3), "mms://");
        assert_eq!(scheme_prefix(5), "rtmpt://");
    }

    #[test]
    fn a_learned_cap_is_filed_per_scheme_and_host() {
        let mut cfg = Config::default();
        cfg.download_dir = "/tmp/dl".to_string();
        cfg.record_server_cap("https://cdn.example.com/big.iso", 2);
        assert_eq!(
            cfg.server_cap("https://cdn.example.com/other"),
            Some(2)
        );
        // Same host, other scheme: a separate entry, as in the registry.
        assert_eq!(cfg.server_cap("http://cdn.example.com/x"), None);
        cfg.forget_server_cap("https://cdn.example.com/big.iso");
        assert_eq!(cfg.server_cap("https://cdn.example.com/big.iso"), None);
    }

    #[test]
    fn the_speed_limiter_is_saved_only_while_it_is_on() {
        // FUN_005c03c0, 0x5c03c0: both values written when on, both deleted off.
        let mut cfg = Config::default();
        cfg.speed_limit_bps = 128 * 1024;
        cfg.speed_limiter_on = false;
        assert_eq!(cfg.saved_speed_limit(), None);
        assert_eq!(cfg.effective_speed_limit(), 0);

        cfg.speed_limiter_on = true;
        assert_eq!(cfg.saved_speed_limit(), Some((1, 128 * 1024)));
        assert_eq!(cfg.effective_speed_limit(), 128 * 1024);
    }

    #[test]
    fn a_saved_rate_without_its_switch_is_ignored() {
        // FUN_005c0440, 0x5c0440: the switch is read first, the rate only when
        // that value exists.
        let mut cfg = Config::default();
        cfg.speed_limit_bps = 4096;
        cfg.speed_limiter_on = true;
        cfg.apply_saved_speed_limit(None, Some(999_999));
        assert!(!cfg.speed_limiter_on);
        assert_eq!(cfg.effective_speed_limit(), 0);
        assert_eq!(cfg.speed_limit_bps, 4096);

        cfg.apply_saved_speed_limit(Some(1), None);
        assert!(cfg.speed_limiter_on);
        assert_eq!(cfg.speed_limit_bps, 4096);

        cfg.apply_saved_speed_limit(Some(0), Some(2048));
        assert!(!cfg.speed_limiter_on);
        assert_eq!(cfg.speed_limit_bps, 2048);
    }

    #[test]
    fn queue_schedule_files_are_space_separated_numbers() {
        // FUN_004a17d0 writes, FUN_004a2280 reads.
        let mut s = Scheduler::default();
        s.set_day_numbers(&[1, 3, 6]);
        assert_eq!(dt_text(&s.day_numbers()), "1 3 6");
        let back = parse_dt_text("1 3 6 ");
        assert_eq!(back, vec![1, 3, 6]);
        let mut other = Scheduler::default();
        other.set_day_numbers(&back);
        assert_eq!(other.days, s.days);
        // Anything that is not a number is dropped, like a failed sscanf.
        assert_eq!(parse_dt_text("4  x 5"), vec![4, 5]);
    }

    #[test]
    fn queue_schedule_files_round_trip_through_disk() {
        let dir = std::env::temp_dir().join(format!("ig-q-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("APPDATA", &dir);
        let mut cfg = Config::default();
        cfg.scheduler.set_day_numbers(&[0, 4]);
        cfg.write_queue_schedules();
        let file = dir.join("InternetGrabber").join("Scheduler").join("q_1.dt");
        assert!(file.exists());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().trim(),
            "0 4"
        );
        assert_eq!(cfg.read_queue_schedule(1), Some(vec![0, 4]));
        let mut back = Scheduler::default();
        back.set_day_numbers(&cfg.read_queue_schedule(1).unwrap());
        assert_eq!(back.days, cfg.scheduler.days);
    }
}
