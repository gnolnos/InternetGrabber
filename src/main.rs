// InternetGrabber: a download manager for Windows, macOS and Linux.

// No black console window next to the program on Windows.
#![windows_subsystem = "windows"]

mod app;
mod bridge;
mod capture;
mod dialogs;
mod engine;
mod flv;
mod grab;
mod icons;
mod lang;
mod model;
#[cfg(test)]
mod uitest;
mod view;
mod widgets;

use dialogs::Kind;
use eframe::egui;
use model::{Item, Settings};
use std::path::PathBuf;

const USAGE: &str = "InternetGrabber
  internetgrabber                         open the window
  internetgrabber <link>                  open the window and add this link
  internetgrabber --screenshot <file.png> draw the window with sample entries, save a picture, exit
        [--dialog add|info|progress|limiter|complete|properties|options|connection|saveto|scheduler|queue|batch|grab|flv|delete|browsers]
        [--lang en|vi] [--dark]
  internetgrabber --setup-browsers        tell the browsers about the program, print the extension's folder
  internetgrabber --selftest <link>       download without a window and report
        [--connections N] [--limit KB] [--stop-after SECONDS] [--out FOLDER]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A browser started this as the extension's other end: no window.
    if let Some(browser) = bridge::started_by(&args) {
        bridge::serve(browser);
        return;
    }
    let value = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let flag = |name: &str| args.iter().any(|a| a == name);

    if flag("--help") || flag("-h") {
        println!("{USAGE}");
        return;
    }
    if let Some(link) = value("--selftest") {
        let number = |n: &str| value(n).and_then(|v| v.parse::<u32>().ok());
        let ok = selftest(
            &link,
            number("--connections"),
            number("--limit").unwrap_or(0),
            number("--stop-after"),
            value("--out").map_or_else(|| PathBuf::from("."), PathBuf::from),
        );
        std::process::exit(if ok { 0 } else { 1 });
    }
    if flag("--setup-browsers") {
        match bridge::setup() {
            Ok(()) => println!("{}", bridge::extension_dir().display()),
            Err(e) => eprintln!("{e}"),
        }
        return;
    }
    if let Some(secs) = value("--catch-test") {
        // Runs the proxy on its own for a few seconds and says what it kept,
        // so the catching can be tried without a browser.
        let wait: u64 = secs.parse().unwrap_or(5);
        let folder = std::env::temp_dir().join("internetgrabber-catch-test");
        let sniffer = match capture::Sniffer::start(capture::PORT, folder.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        println!("listen {}", sniffer.port);
        std::thread::sleep(std::time::Duration::from_secs(wait));
        let entries = sniffer.entries();
        let (caught, sealed) = sniffer.counts();
        println!("{caught} caught, {sealed} https passed through");
        for e in entries {
            println!("{} {} bytes {}", e.name, e.bytes, e.url);
            match e.report {
                Some(r) => println!(
                    "  {} {} {} -> {}",
                    r.container(),
                    r.summary(),
                    if r.complete { "whole" } else { "incomplete" },
                    e.path.display()
                ),
                None => println!("  not readable: {}", e.note),
            }
        }
        return;
    }
    if let Some(file) = value("--flv") {
        // Says what a video file is, without opening the window.
        match flv::inspect(&PathBuf::from(&file)) {
            Ok(r) => {
                println!("{}", file);
                println!("  {}", r.container());
                if !r.picture().is_empty() {
                    println!("  picture: {} at {:.0} fps", r.picture(), r.framerate.max(0.0));
                }
                if !r.video_codec.is_empty() {
                    println!("  video: {}", r.video_codec);
                }
                if !r.audio_codec.is_empty() {
                    println!("  sound: {}", r.audio_codec);
                }
                match r.duration_ms {
                    Some(ms) => println!("  length: {} ({:.1} s, as the file says)", flv::clock(ms), ms as f64 / 1000.0),
                    None => println!("  length: not written in the file"),
                }
                println!("  last picture at: {}", flv::clock(r.last_ms));
                println!("  {} tags, {} key frames, {} bytes", r.tags, r.keyframes, r.file);
                if r.complete {
                    println!("  whole");
                } else {
                    println!("  incomplete: {}", r.why);
                }
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if flag("--screenshot") && value("--screenshot").is_none() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }

    // A picture uses sample entries and default settings, so it never shows
    // or touches the person's own list.
    let shot = value("--screenshot").map(PathBuf::from);
    let preview = shot.is_some();
    let first = args.first().filter(|a| model::is_url(a)).cloned();
    let lock = if preview { None } else { model::only_one(first.as_deref()) };
    if !preview && lock.is_none() {
        return;
    }
    let mut set = if preview { Settings::default() } else { Settings::load() };
    if preview {
        set.download_dir = PathBuf::from("Downloads");
        set.categories = model::default_categories(&set.download_dir);
    }
    if !preview {
        std::thread::spawn(bridge::setup);
    }
    if let Some(l) = value("--lang") {
        set.language = l;
    }
    set.dark |= flag("--dark");
    lang::set(&set.language);
    let items: Vec<Item> = if preview { app::sample_items() } else { model::load_items() };
    let dialog = value("--dialog");

    // A capture of a small window needs the size on the command line, since a
    // screenshot run never gets a person to drag the corner.
    let mut size = [1180.0, 680.0];
    if let Some(s) = value("--size") {
        if let Some((w, h)) = s.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>()) {
                size = [w, h];
            }
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("InternetGrabber")
        .with_app_id("internetgrabber")
        .with_icon(widgets::app_icon(128))
        .with_inner_size(size)
        .with_min_inner_size([680.0, 420.0]);
    if preview {
        // A check must never get in the way of what the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport
                .with_window_level(egui::WindowLevel::AlwaysOnBottom)
                .with_taskbar(false);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if preview {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    let result = eframe::run_native(
        "InternetGrabber",
        options,
        Box::new(move |cc| {
            widgets::install_fonts(&cc.egui_ctx);
            widgets::apply_theme(&cc.egui_ctx, set.dark);
            let mut app = app::App::new(cc.egui_ctx.clone(), set, items, preview, shot);
            if !preview && !app.set.browsers_shown {
                app.set.browsers_shown = true;
                app.save_settings();
                app.open(Kind::Browsers);
            }
            if let Some(url) = first {
                app.new_url(&url, String::new(), String::new());
            }
            if preview {
                app.selected.insert(1);
                show_dialog(&mut app, dialog.as_deref().unwrap_or(""));
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        eprintln!("The window can't be opened: {e}");
        std::process::exit(1);
    }
}

/// Opens one dialog with sample contents, for pictures.
fn show_dialog(app: &mut app::App, name: &str) {
    const URL: &str = "https://files.example.org/films/mountain-film-1080p.mkv";
    match name {
        "add" => app.open(Kind::AddUrl {
            url: URL.into(),
            auth: false,
            login: String::new(),
            password: String::new(),
        }),
        "info" => {
            let mut info = dialogs::Info::new(app, URL.into(), String::new(), String::new());
            info.total = 1_499_463_680;
            info.resumable = Some(true);
            info.path = PathBuf::from("Downloads")
                .join("Video")
                .join("mountain-film-1080p.mkv")
                .to_string_lossy()
                .into_owned();
            app.open(Kind::Info(Box::new(info)));
        }
        "progress" => app.open(Kind::Progress { item: 1, tab: 0, details: true, exit: false, off: false }),
        "limiter" => app.open(Kind::Progress { item: 1, tab: 1, details: true, exit: false, off: false }),
        "complete" => app.open(Kind::Complete { item: 4 }),
        "properties" => app.open_item(4),
        "options" => app.open_options(0),
        "saveto" => app.open_options(2),
        "connection" => app.open_options(4),
        "scheduler" => app.open_scheduler(),
        "queue" => {
            let queues = app.set.queues.clone();
            app.open(Kind::Scheduler { queues, current: 1, tab: 1, picked: None, new_name: None });
        }
        "browsers" => app.open(Kind::Browsers),
        "batch" => app.open(Kind::Batch {
            url: "https://files.example.org/pictures/img*.jpg".into(),
            letters: false,
            from: "1".into(),
            to: "100".into(),
            size: 3,
        }),
        "delete" => app.open(Kind::Delete { ids: vec![1, 4], files: false, again: false }),
        "links" => app.open(Kind::Links {
            rows: vec![
                (true, "https://files.example.org/films/mountain-film-1080p.mkv".into()),
                (true, "https://files.example.org/films/mountain-film-720p.mkv".into()),
                (false, "https://files.example.org/films/trailer.mp4".into()),
                (true, "https://files.example.org/docs/annual-report.pdf".into()),
            ],
        }),
        "grab" | "grabber" => app.open(dialogs::grabber_sample()),
        "flv" | "video" => app.open(dialogs::video_sample()),
        _ => {}
    }
}

/// Downloads one link without a window, so the engine can be checked.
fn selftest(link: &str, connections: Option<u32>, limit_kb: u32, stop_after: Option<u32>, out: PathBuf) -> bool {
    use engine::{Job, Net, Outcome};
    let set = Settings::default();
    let mut job = Job {
        url: link.into(),
        folder: out,
        file_name: model::name_from_url(link),
        login: String::new(),
        password: String::new(),
        referer: String::new(),
        cookie: String::new(),
        net: Net {
            user_agent: set.user_agent.clone(),
            proxy: None,
            connect_timeout: set.connect_timeout_s,
            idle_timeout: set.idle_timeout_s,
            retries: set.max_retries,
        },
        connections: connections.unwrap_or(set.max_connections),
        segments: Vec::new(),
        total: 0,
        etag: String::new(),
        last_modified: String::new(),
        overwrite: false,
        server_date: false,
        only_if_changed: false,
    };
    let begin = std::time::Instant::now();
    let mut run = engine::start(job.clone(), limit_kb as u64 * 1024, || {});
    let mut stop_after = stop_after;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(outcome) = run.outcome() {
            let parts = run.segments.lock().unwrap().len();
            let conns = run.conns.lock().unwrap().len();
            println!(
                "{outcome:?}: {} bytes, {conns} connections, {parts} parts, {:.1} s",
                run.done(),
                begin.elapsed().as_secs_f32()
            );
            return matches!(outcome, Outcome::Complete { .. });
        }
        if stop_after.is_some_and(|s| begin.elapsed().as_secs() >= s as u64) {
            stop_after = None;
            run.stop();
            let mut item = Item::default();
            run.copy_into(&mut item);
            job.segments = item.segments;
            job.total = item.total;
            job.etag = item.etag;
            job.last_modified = item.last_modified;
            let kept: u64 = job.segments.iter().map(|s| s.done).sum();
            println!("stopped with {kept} of {} bytes, resuming", job.total);
            run = engine::start(job.clone(), limit_kb as u64 * 1024, || {});
        }
    }
}
