// InternetGrabber: a cross-platform download manager with the same core
// features as the original program (multi-connection download, resume,
// queues, scheduler, categories, speed limit).

mod engine;
mod model;
mod ui;

use model::{Config, Item};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> Result<(), String> {
    let mut screenshot: Option<PathBuf> = None;
    let mut selftest: Option<String> = None;
    let mut connections: Option<u32> = None;
    let mut stop_after: Option<u64> = None;
    let mut keep = false;
    let mut dialog: Option<String> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--screenshot" {
            let value = args.get(i + 1).cloned().ok_or_else(|| {
                "--screenshot needs a file name, for example --screenshot shots/now.png".to_string()
            })?;
            screenshot = Some(PathBuf::from(value));
            i += 2;
            continue;
        }
        if let Some(rest) = a.strip_prefix("--screenshot=") {
            screenshot = Some(PathBuf::from(rest));
            i += 1;
            continue;
        }
        if a == "--selftest" {
            selftest = args.get(i + 1).cloned();
            if selftest.is_none() {
                return Err("--selftest needs a link to download".to_string());
            }
            i += 2;
            continue;
        }
        if a == "--dialog" {
            dialog = args.get(i + 1).cloned();
            i += 2;
            continue;
        }
        if a == "--keep" {
            keep = true;
            i += 1;
            continue;
        }
        if a == "--stop-after" {
            stop_after = args.get(i + 1).and_then(|v| v.parse::<u64>().ok());
            i += 2;
            continue;
        }
        if a == "--connections" {
            connections = args.get(i + 1).and_then(|v| v.parse::<u32>().ok());
            i += 2;
            continue;
        }
        if a == "--help" || a == "-h" {
            println!("InternetGrabber");
            println!("  internetgrabber                          open the window");
            println!("  internetgrabber --screenshot <file>      draw the window, save a picture, exit");
            println!("  internetgrabber --screenshot <file> --dialog add|options|scheduler");
            println!("  internetgrabber --selftest <link> [--connections N] [--keep]");
            println!("                                           download without a window and report");
            return Ok(());
        }
        i += 1;
    }

    let cfg = Config::load();

    if let Some(link) = selftest {
        return run_selftest(
            link,
            cfg,
            connections.unwrap_or(4),
            stop_after.unwrap_or(0),
            keep,
        );
    }

    let shot = screenshot.clone();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("InternetGrabber")
        .with_inner_size([1160.0, 660.0])
        .with_min_inner_size([820.0, 440.0]);
    if shot.is_some() {
        // A check must never steal the focus from what the person is doing.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport
                .with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom)
                .with_taskbar(false);
        }
    }

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        if shot.is_some() {
            // macOS: do not pull the user out of the app they are in.
            options.event_loop_builder = Some(Box::new(|builder| {
                builder.with_activate_ignoring_other_apps(false);
            }));
        }
    }

    eframe::run_native(
        "InternetGrabber",
        options,
        Box::new(move |_cc| Ok(Box::new(ui::App::new(cfg, shot, dialog)))),
    )
    .map_err(|e| format!("cannot open the window: {e}"))
}

/// Downloads one link without a window, so the engine can be checked.
fn run_selftest(
    link: String,
    mut cfg: Config,
    connections: u32,
    stop_after: u64,
    keep: bool,
) -> Result<(), String> {
    cfg.max_connections = connections;
    cfg.max_connections_per_server = connections;
    let out = PathBuf::from("selftest-out");
    let item = Arc::new(Item::new(
        1,
        &link,
        "General",
        out.clone(),
        "Main download queue",
    ));
    let limiter = Arc::new(engine::SpeedLimiter::new());
    println!(
        "downloading {} with up to {} connections",
        link, connections
    );
    engine::start(item.clone(), cfg, limiter);
    if stop_after > 0 {
        let victim = item.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(stop_after));
            engine::stop(&victim);
        });
    }
    let mut last = 0i64;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let status = item.status();
        let now = model::format_size(item.done());
        if now != model::format_size(last.max(0) as u64) || last == 0 {
            println!(
                "  {:>6}%  {} of {}  {}  {} conns",
                (item.progress() * 100.0) as i64,
                model::format_size(item.done()),
                model::format_size(item.total()),
                model::format_rate(item.rate()),
                item.connections()
            );
        }
        last = item.done() as i64;
        match status {
            model::Status::Complete | model::Status::Failed | model::Status::Stopped => break,
            _ => {}
        }
    }
    let status = item.status();
    if status == model::Status::Stopped && stop_after > 0 {
        println!(
            "stopped on purpose after {} s with {} of {} kept",
            stop_after,
            model::format_size(item.done()),
            model::format_size(item.total())
        );
        return Ok(());
    }
    if status != model::Status::Complete {
        let err = item.shared.error.lock().unwrap().clone().unwrap_or_default();
        return Err(format!("download failed: {:?} {}", status, err));
    }
    let path = item.final_path();
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if size != item.total() {
        return Err(format!(
            "size mismatch: got {} bytes, expected {}",
            size,
            item.total()
        ));
    }
    let used = item.shared.segments.lock().unwrap().len();
    println!(
        "ok: {} bytes in {} ({} connections used, {} asked for)",
        size,
        path.display(),
        used,
        connections
    );
    if !keep {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&out);
    }
    Ok(())
}
