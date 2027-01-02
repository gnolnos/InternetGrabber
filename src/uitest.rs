// Uses the program the way a person does: clicks its buttons and types into its
// fields, without a window, against a small web server on this computer.

use crate::app::{App, Filter};
use crate::dialogs::Kind;
use crate::engine::tests::{data, serve, Server};
use crate::model::*;
use egui::{pos2, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Hands {
    app: App,
    time: f64,
    /// Name, whether it can be used, and place of everything on the screen.
    seen: Vec<(String, bool, Rect)>,
}

impl Hands {
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1180.0, 700.0))),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        let ctx = self.app.ctx.clone();
        let mut out = ctx.run_ui(input, |ui| self.app.frame(ui));
        out.textures_delta.clear();
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.seen = update
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    let b = n.bounds()?;
                    let name = n.label().or_else(|| n.value())?.to_string();
                    let r = Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32));
                    Some((name, !n.is_disabled(), r))
                })
                .collect();
        }
    }

    fn click(&mut self, name: &str) {
        self.frame(vec![]);
        self.frame(vec![]);
        // The last one with this name is in the dialog on top.
        let found = self.seen.iter().rev().find(|s| s.0 == name && s.1);
        let Some(at) = found.map(|s| s.2.center()) else {
            let names: Vec<_> = self.seen.iter().map(|s| (&s.0, s.1)).collect();
            panic!("there is no \"{name}\" to click in {names:?}");
        };
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    /// Replaces the text of the field that has the cursor.
    fn write(&mut self, text: &str) {
        let key = Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
        };
        self.frame(vec![key]);
        self.frame(vec![Event::Text(text.into())]);
        self.frame(vec![]);
    }

    fn wait(&mut self, what: &str, until: impl Fn(&App) -> bool) {
        let begin = Instant::now();
        while !until(&self.app) {
            assert!(begin.elapsed() < Duration::from_secs(20), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(15));
            self.frame(vec![]);
        }
    }
}

fn start(test: &str) -> (Hands, PathBuf) {
    let home = std::env::temp_dir().join(format!("ig-ui-{}-{test}", std::process::id()));
    // Settings and the list of the person running the tests stay untouched.
    std::env::set_var("INTERNETGRABBER_HOME", home.join("settings"));
    let folder = home.join("files");
    std::fs::create_dir_all(&folder).unwrap();
    let set = Settings {
        categories: default_categories(&folder),
        download_dir: folder.clone(),
        language: "en".into(),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::widgets::apply_theme(&ctx, false);
    let app = App::new(ctx, set, Vec::new(), false, None);
    (Hands { app, time: 0.0, seen: Vec::new() }, folder)
}

#[test]
fn a_person_downloads_pauses_resumes_and_uses_the_queue() {
    let bytes = data(3_000_000);
    let (url, _) = serve(bytes.clone(), Server { slow: 25, ..Default::default() });
    let (mut h, folder) = start("all");

    // Add a link and start it.
    h.click("Add URL");
    h.write(&url);
    h.click("OK");
    assert!(matches!(h.app.dialogs.last().unwrap().kind, Kind::Info(_)));
    h.click("Start Download");
    assert_eq!(h.app.items.len(), 1);
    h.wait("the first bytes", |a| a.items[0].done() > 0);

    // Pause it, then go on.
    h.click("Pause");
    assert!(!h.app.items[0].active());
    let kept = h.app.items[0].done();
    assert!(kept > 0 && !h.app.items[0].complete);
    h.click("Resume");
    h.wait("the file", |a| a.items[0].complete);
    assert!(std::fs::read(folder.join("file.bin")).unwrap() == *bytes);
    assert!(matches!(h.app.dialogs.last().unwrap().kind, Kind::Complete { .. }));
    h.click("Close");
    assert!(h.app.dialogs.is_empty());

    // The same link again: asked about, numbered, left for the queue.
    h.click("Add URL");
    h.write(&url);
    h.click("OK");
    assert!(matches!(h.app.dialogs.last().unwrap().kind, Kind::Duplicate { .. }));
    h.click("OK");
    h.click("Download Later");
    assert_eq!(h.app.items[1].queue, Some(MAIN_QUEUE));
    assert_eq!(h.app.items[1].file_name, "file_2.bin");
    assert!(!h.app.items[1].active());
    h.click("Start queue");
    h.wait("the queue", |a| a.items[1].complete && a.running.is_empty());
    assert!(std::fs::read(folder.join("file_2.bin")).unwrap() == *bytes);
    assert_eq!(h.app.items[1].queue, None);

    // Filters, the scheduler, options in Vietnamese and back.
    h.click("Unfinished");
    assert_eq!(h.app.filter, Filter::Unfinished(None));
    assert!(h.app.visible().is_empty());
    h.click("All Downloads");
    h.click("Scheduler");
    h.click("New queue");
    h.write("Night");
    h.click("OK");
    h.click("Start download at");
    h.click("Apply");
    h.click("Close");
    let night = h.app.set.queues.iter().find(|q| q.name == "Night").expect("the new queue");
    assert!(night.start_on && night.start == (23, 0));
    h.click("Options");
    h.click("Connection");
    h.click("OK");
    assert!(h.app.dialogs.is_empty());

    // Remove one, with its file; the other file stays.
    h.click("file_2.bin");
    h.click("Delete");
    h.click("Also delete finished files from the disk");
    h.click("Yes");
    assert_eq!(h.app.items.len(), 1);
    assert!(!folder.join("file_2.bin").exists() && folder.join("file.bin").exists());

    // Everything is still there after a restart.
    h.app.close();
    let again = load_items();
    assert!(again.len() == 1 && again[0].complete && again[0].total == bytes.len() as u64);
    assert!(Settings::load().queues.iter().any(|q| q.name == "Night"));
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
}

#[test]
fn a_person_turns_catching_on_and_off() {
    let (mut h, _folder) = start("catch");
    // Through the menu, the way the person finds it.
    h.click("Tasks");
    h.click("Catch video and FLV...");
    h.frame(vec![]);
    assert!(matches!(h.app.dialogs.last().unwrap().kind, Kind::Video(_)));

    // Nothing is listening until the person asks for it.
    h.click("Start catching");
    let port = {
        let sniffer = h.app.catch.as_ref().expect("the proxy is listening");
        assert!(sniffer.running());
        sniffer.port
    };
    assert!(port > 0, "a port is chosen");

    h.frame(vec![]);
    h.click("Stop catching");
    assert!(h.app.catch.is_none(), "stopping drops the listener");
}
