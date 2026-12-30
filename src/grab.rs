// Reading a web page to find the files it offers.
//
// The original program has a grabber that walks a site; this is the smaller
// part of it, one page at a time. MECHANICS.md section 9 says so.

use std::sync::Arc;
use std::time::Duration;

/// One address found on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub title: String,
    pub links: Vec<Link>,
}

/// A page being read in the background.
pub type Answer = Arc<std::sync::Mutex<Option<Result<Page, String>>>>;

const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Reads a page and lists the addresses in it.
pub fn fetch(url: &str, user_agent: &str) -> Result<Page, String> {
    let agent = ureq::AgentBuilder::new()
        .user_agent(user_agent)
        .timeout_connect(Duration::from_secs(30))
        .timeout(Duration::from_secs(60))
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("The page answered {code}"),
            ureq::Error::Transport(t) => format!("Cannot reach the page: {}", t.kind()),
        })?;
    let kind = resp.header("Content-Type").unwrap_or_default().to_ascii_lowercase();
    if !(kind.is_empty() || kind.contains("html") || kind.contains("xml") || kind.starts_with("text/")) {
        return Err("That address is not a web page".into());
    }
    let mut body = Vec::new();
    use std::io::Read;
    resp.into_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut body)
        .map_err(|e| format!("Cannot read the page: {}", e.kind()))?;
    let html = String::from_utf8_lossy(&body);
    Ok(links_in(&html, url))
}

// ---------------------------------------------------------------------------
// The page itself
// ---------------------------------------------------------------------------

/// Finds the links and files a page offers, in the order they appear.
pub fn links_in(html: &str, base: &str) -> Page {
    let mut page = Page { title: title_of(html), links: Vec::new() };
    for (tag, attrs) in tags(html) {
        let find = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        let wanted: Vec<String> = match tag.as_str() {
            "a" | "area" => find("href").map(|v| vec![v.to_string()]).unwrap_or_default(),
            "img" => find("src").map(|v| vec![v.to_string()]).unwrap_or_default(),
            "video" | "audio" | "source" | "embed" | "track" => {
                find("src").map(|v| vec![v.to_string()]).unwrap_or_default()
            }
            "object" => find("data").map(|v| vec![v.to_string()]).unwrap_or_default(),
            "meta" => {
                let key = find("property").or_else(|| find("name")).unwrap_or("").to_ascii_lowercase();
                let media = matches!(
                    key.as_str(),
                    "og:video" | "og:video:url" | "og:video:secure_url" | "og:audio" | "og:audio:url"
                        | "og:image" | "og:image:url" | "og:image:secure_url" | "twitter:image"
                        | "twitter:player:stream"
                );
                if media {
                    find("content").map(|v| vec![v.to_string()]).unwrap_or_default()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        for raw in wanted {
            match absolute(raw.trim(), base) {
                Some(url) if !page.links.iter().any(|l| l.url == url) => page.links.push(Link { url }),
                _ => {}
            }
        }
    }
    page
}

/// The page's own title, for the window.
fn title_of(html: &str) -> String {
    let low = html.to_ascii_lowercase();
    let Some(start) = low.find("<title") else { return String::new() };
    let Some(open) = low[start..].find('>') else { return String::new() };
    let text_start = start + open + 1;
    let Some(end) = low[text_start..].find("</title") else { return String::new() };
    let text = decode(&html[text_start..text_start + end]);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Turns what a page writes into an address that can be downloaded.
fn absolute(value: &str, base: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.starts_with('#') {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if ["javascript:", "mailto:", "tel:", "data:", "about:", "blob:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return None;
    }
    let scheme = base.split_once("://").map_or("https", |(s, _)| s);
    let (url, _) = match value.split_once('#') {
        Some((head, _)) => (head, ()),
        None => (value, ()),
    };
    if scheme_start(url) {
        if url.to_ascii_lowercase().starts_with("http") {
            return Some(url.to_string());
        }
        return None;
    }
    if let Some(rest) = url.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    let (host, path) = origin(base)?;
    if url.starts_with('/') {
        return Some(format!("{scheme}://{host}{url}"));
    }
    let dir = match path.rfind('/') {
        Some(at) => &path[..=at],
        None => "/",
    };
    Some(format!("{scheme}://{host}{dir}{url}"))
}

/// True when the text starts with a scheme such as `https:`.
fn scheme_start(text: &str) -> bool {
    match text.find(':') {
        Some(at) => {
            at > 0
                && !text[..at].contains(['/', '?', '#'])
                && text[..at].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        }
        None => false,
    }
}

/// The host and the path of an address, without a query.
fn origin(base: &str) -> Option<(&str, &str)> {
    let rest = base.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let path = &rest[end..];
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    Some((host, path))
}

/// The name the file will have, which tells its type.
pub fn name_of(url: &str) -> String {
    let without = url.split(['?', '#']).next().unwrap_or(url);
    let leaf = without.rsplit('/').next().unwrap_or("");
    if leaf.is_empty() { "file".into() } else { leaf.to_string() }
}

// ---------------------------------------------------------------------------
// Reading tags
// ---------------------------------------------------------------------------

/// Splits the page into tags with their attributes, in lowercase names.
fn tags(html: &str) -> Vec<(String, Vec<(String, String)>)> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = html[at..].find('<') {
        let start = at + open;
        let mut i = start + 1;
        if i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'!' || bytes[i] == b'?') {
            at = i;
            continue;
        }
        let name_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b':') {
            i += 1;
        }
        if i == name_start {
            at = start + 1;
            continue;
        }
        let name = html[name_start..i].to_ascii_lowercase();
        let mut attrs = Vec::new();
        while i < bytes.len() && bytes[i] != b'>' {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let attr_start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'='
                && bytes[i] != b'>'
                && bytes[i] != b'/'
            {
                i += 1;
            }
            let attr = html[attr_start..i].to_ascii_lowercase();
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut value = String::new();
            if i < bytes.len() && bytes[i] == b'=' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                    let quote = bytes[i];
                    let value_start = i + 1;
                    let mut j = value_start;
                    while j < bytes.len() && bytes[j] != quote {
                        j += 1;
                    }
                    value = decode(&html[value_start..j]);
                    i = (j + 1).min(bytes.len());
                } else {
                    let value_start = i;
                    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                        i += 1;
                    }
                    value = decode(&html[value_start..i]);
                }
            }
            if !attr.is_empty() {
                attrs.push((attr, value));
            } else if i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
        }
        out.push((name, attrs));
        at = (i + 1).min(html.len());
    }
    out
}

/// Undoes the few entities an address or a title can hold.
fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.trim().to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        let tail = &rest[at..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let Some(end) = end else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..end];
        let decoded = match name.to_ascii_lowercase().as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name
                .strip_prefix('#')
                .and_then(|n| {
                    if let Some(hex) = n.strip_prefix(['x', 'X']) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        n.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out += &tail[..=end],
        }
        rest = &tail[end + 1..];
    }
    out += rest;
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r##"
        <html><head>
          <title> Mixed  &amp; odd   page </title>
          <meta property="og:video" content="https://cdn.example.org/clip.mp4">
          <script src="https://example.org/app.js"></script>
        </head><body>
          <a href="/files/report.pdf">Report</a>
          <a href="files/song.mp3?x=1&amp;y=2">Song</a>
          <a href="#top">Top</a>
          <a href="javascript:void(0)">Nothing</a>
          <a href="/files/report.pdf">Again</a>
          <img src="//cdn.example.org/pic.jpg">
          <video src="movie.webm"><source src="movie.mkv"></video>
          <a href="mailto:someone@example.org">Mail</a>
        </body></html>"##;

    fn urls(page: &Page) -> Vec<&str> {
        page.links.iter().map(|l| l.url.as_str()).collect()
    }

    #[test]
    fn a_page_gives_up_its_files_in_order() {
        let page = links_in(PAGE, "https://example.org/news/today.html");
        assert_eq!(page.title, "Mixed & odd page");
        assert_eq!(
            urls(&page),
            vec![
                "https://cdn.example.org/clip.mp4",
                "https://example.org/files/report.pdf",
                "https://example.org/news/files/song.mp3?x=1&y=2",
                "https://cdn.example.org/pic.jpg",
                "https://example.org/news/movie.webm",
                "https://example.org/news/movie.mkv",
            ]
        );
    }

    #[test]
    fn names_come_from_the_address() {
        assert_eq!(name_of("https://a.example/x/y/report.pdf?sig=1"), "report.pdf");
        assert_eq!(name_of("https://a.example/x/"), "file");
    }

    #[test]
    fn a_page_is_read_from_a_server() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let body = PAGE.to_string();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).unwrap();
        });
        let page = fetch(&format!("http://{at}/news/today.html"), "test").unwrap();
        server.join().unwrap();
        assert_eq!(page.title, "Mixed & odd page");
        assert!(page.links.iter().any(|l| l.url.ends_with("report.pdf")));
    }

    #[test]
    fn only_real_addresses_survive() {
        assert_eq!(absolute(" /a.png ", "https://h.example/b/c").as_deref(), Some("https://h.example/a.png"));
        assert_eq!(absolute("https://o.example/f", "https://h.example/").as_deref(), Some("https://o.example/f"));
        assert_eq!(absolute("ftp://o.example/f", "https://h.example/"), None);
        assert_eq!(absolute("#here", "https://h.example/"), None);
        assert_eq!(absolute("d.png#part", "https://h.example/d/e.html").as_deref(), Some("https://h.example/d/d.png"));
    }
}
