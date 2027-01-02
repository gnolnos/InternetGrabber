// The way from a browser to this program. The browser extension starts this
// same program as a "native messaging host" and hands it links over standard
// input; they are left in the `incoming` folder, where the open window finds
// them.

use crate::model::{config_dir, is_open, is_url, leave, Incoming, Link, Settings};
use serde::Deserialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const HOST: &str = "org.internetgrabber.app";
/// Follows from the public key in the extension's manifest.
const CHROMIUM_ORIGIN: &str = "chrome-extension://fihmmpnjnjdpbifindpljjkgdlmlbeef/";
const FIREFOX_ID: &str = "internetgrabber@extension.local";
/// Browsers send far less; this only guards the memory.
const LONGEST: usize = 16 * 1024 * 1024;

const FILES: [(&str, &[u8]); 9] = [
    ("manifest.json", include_bytes!("../extension/manifest.json")),
    ("background.js", include_bytes!("../extension/background.js")),
    ("popup.html", include_bytes!("../extension/popup.html")),
    ("popup.js", include_bytes!("../extension/popup.js")),
    ("icon16.png", include_bytes!("../extension/icon16.png")),
    ("icon48.png", include_bytes!("../extension/icon48.png")),
    ("icon128.png", include_bytes!("../extension/icon128.png")),
    ("_locales/en/messages.json", include_bytes!("../extension/_locales/en/messages.json")),
    ("_locales/vi/messages.json", include_bytes!("../extension/_locales/vi/messages.json")),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Browser {
    Chromium,
    Firefox,
}

impl Browser {
    fn mark(self) -> PathBuf {
        config_dir().join(if self == Browser::Firefox { "firefox.seen" } else { "chromium.seen" })
    }
    /// When the extension last spoke to the program.
    pub fn last_seen(self) -> Option<i64> {
        let time = std::fs::metadata(self.mark()).ok()?.modified().ok()?;
        Some(chrono::DateTime::<chrono::Utc>::from(time).timestamp())
    }
}

/// Which browser started the program as its host, by the arguments it gives:
/// Chrome the extension's origin, Firefox the host file and the extension's id.
pub fn started_by(args: &[String]) -> Option<Browser> {
    if args.first().is_some_and(|a| a == CHROMIUM_ORIGIN) {
        Some(Browser::Chromium)
    } else if args.get(1).is_some_and(|a| a == FIREFOX_ID) {
        Some(Browser::Firefox)
    } else {
        None
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Message {
    r#type: String,
    links: Vec<Link>,
    user_agent: String,
}

/// Answers the browser until it closes the connection.
pub fn serve(browser: Browser) {
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    while let Some(bytes) = read_message(&mut input) {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(browser.mark(), "");
        let ok = answer(&bytes);
        let reply = serde_json::json!({
            "ok": ok,
            "types": Settings::load().auto_types,
            "version": env!("CARGO_PKG_VERSION"),
        });
        if write_message(&mut output, reply.to_string().as_bytes()).is_err() {
            return;
        }
    }
}

fn answer(bytes: &[u8]) -> bool {
    let Ok(m) = serde_json::from_slice::<Message>(bytes) else { return false };
    match m.r#type.as_str() {
        "hello" => true,
        "add" => {
            let links: Vec<Link> = m.links.into_iter().filter(|l| is_url(&l.url)).collect();
            !links.is_empty() && leave(&Incoming { links, user_agent: m.user_agent }) && (is_open() || open_window())
        }
        _ => false,
    }
}

fn read_message(input: &mut impl Read) -> Option<Vec<u8>> {
    let mut size = [0u8; 4];
    input.read_exact(&mut size).ok()?;
    let size = u32::from_ne_bytes(size) as usize;
    if size > LONGEST {
        return None;
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn write_message(output: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    output.write_all(&(bytes.len() as u32).to_ne_bytes())?;
    output.write_all(bytes)?;
    output.flush()
}

/// Starts the program itself, free of the browser that started this host.
fn open_window() -> bool {
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else { return false };
    let command = || {
        let mut c = Command::new(&exe);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Browsers end everything in their host's job; the window leaves it.
        const BREAKAWAY: u32 = 0x0100_0000;
        if command().creation_flags(BREAKAWAY).spawn().is_ok() {
            return true;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        return command().process_group(0).spawn().is_ok();
    }
    #[allow(unreachable_code)]
    command().spawn().is_ok()
}

// ---------------------------------------------------------------------------
// Telling the browsers about the program
// ---------------------------------------------------------------------------

pub fn extension_dir() -> PathBuf {
    config_dir().join("extension")
}

/// Writes only what changed, so a loaded extension isn't disturbed.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

/// Puts the extension's files next to the settings and tells the browsers of
/// this user where the program is. Runs at every start: the program may have
/// been moved.
pub fn setup() -> std::io::Result<()> {
    for (name, bytes) in FILES {
        put(&extension_dir().join(name), bytes)?;
    }
    let exe = std::env::current_exe()?;
    for browser in [Browser::Chromium, Browser::Firefox] {
        let mut host = serde_json::json!({
            "name": HOST,
            "description": "InternetGrabber",
            "path": exe,
            "type": "stdio",
        });
        if browser == Browser::Firefox {
            host["allowed_extensions"] = serde_json::json!([FIREFOX_ID]);
        } else {
            host["allowed_origins"] = serde_json::json!([CHROMIUM_ORIGIN]);
        }
        let text = serde_json::to_string_pretty(&host)?;
        let name = if browser == Browser::Firefox { "host-firefox.json" } else { "host-chromium.json" };
        let file = config_dir().join(name);
        put(&file, text.as_bytes())?;
        register(browser, &file, text.as_bytes());
    }
    Ok(())
}

#[cfg(windows)]
fn register(browser: Browser, file: &Path, _text: &[u8]) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let roots: &[&str] = match browser {
        // Every Chromium-based browser keeps its own list of hosts.
        Browser::Chromium => &[
            "Google\\Chrome",
            "Microsoft\\Edge",
            "BraveSoftware\\Brave-Browser",
            "Vivaldi",
            "Chromium",
        ],
        Browser::Firefox => &["Mozilla"],
    };
    let value: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    for root in roots {
        let key: Vec<u16> = format!("Software\\{root}\\NativeMessagingHosts\\{HOST}\0").encode_utf16().collect();
        // SAFETY: both texts end with a zero and live through the call.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            );
        }
    }
}

#[cfg(unix)]
fn register(browser: Browser, _file: &Path, text: &[u8]) {
    let (Some(home), Some(config)) = (dirs::home_dir(), dirs::config_dir()) else { return };
    let mac = cfg!(target_os = "macos");
    let folders: Vec<(PathBuf, &str)> = match (browser, mac) {
        (Browser::Chromium, true) => [
            "Google/Chrome",
            "Microsoft Edge",
            "Chromium",
            "BraveSoftware/Brave-Browser",
            "Vivaldi",
        ]
        .iter()
        .map(|d| (config.join(d), "NativeMessagingHosts"))
        .collect(),
        (Browser::Chromium, false) => [
            "google-chrome",
            "microsoft-edge",
            "chromium",
            "BraveSoftware/Brave-Browser",
            "vivaldi",
        ]
        .iter()
        .map(|d| (config.join(d), "NativeMessagingHosts"))
        .collect(),
        (Browser::Firefox, true) => vec![(config.join("Mozilla"), "NativeMessagingHosts")],
        (Browser::Firefox, false) => vec![(home.join(".mozilla"), "native-messaging-hosts")],
    };
    // Only for browsers this person has.
    for (root, name) in folders.into_iter().filter(|f| f.0.is_dir()) {
        let _ = put(&root.join(name).join(format!("{HOST}.json")), text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_keep_their_length() {
        let mut wire = Vec::new();
        write_message(&mut wire, b"{\"type\":\"hello\"}").unwrap();
        let mut input = &wire[..];
        assert_eq!(read_message(&mut input).unwrap(), b"{\"type\":\"hello\"}");
        assert!(read_message(&mut input).is_none());
        assert!(read_message(&mut &[255u8, 255, 255, 255, 1][..]).is_none());
    }

    #[test]
    fn only_the_extension_is_answered() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(started_by(&args(&[CHROMIUM_ORIGIN, "--parent-window=0"])), Some(Browser::Chromium));
        assert_eq!(started_by(&args(&["/x/host.json", FIREFOX_ID])), Some(Browser::Firefox));
        assert_eq!(started_by(&args(&["https://example.org/a.zip"])), None);
        assert!(answer(b"{\"type\":\"hello\"}"));
        assert!(!answer(b"{\"type\":\"add\",\"links\":[{\"url\":\"file:///etc/passwd\"}]}"));
        assert!(!answer(b"nonsense"));
    }

    #[test]
    fn the_manifest_names_the_same_extension_and_version() {
        let m: serde_json::Value = serde_json::from_slice(FILES[0].1).unwrap();
        assert_eq!(m["browser_specific_settings"]["gecko"]["id"], FIREFOX_ID);
        assert_eq!(m["version"], env!("CARGO_PKG_VERSION"));
        let js = std::str::from_utf8(FILES[1].1).unwrap();
        assert!(js.contains(&format!("\"{HOST}\"")));
    }
}
