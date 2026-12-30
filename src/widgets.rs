// Colours, fonts, and the form helper that places dialog controls by the
// original's own layout units (its dialog resources, listed in MECHANICS.md).

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static DARK: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
pub struct Pal {
    pub bg: Color32,
    pub panel: Color32,
    pub field: Color32,
    pub button: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub line: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub select: Color32,
    pub select_soft: Color32,
    pub good: Color32,
    pub bad: Color32,
}

pub fn dark() -> bool {
    DARK.load(Relaxed)
}

pub fn pal() -> Pal {
    let c = Color32::from_rgb;
    if dark() {
        Pal {
            bg: c(32, 33, 36),
            panel: c(38, 39, 43),
            field: c(25, 26, 28),
            button: c(54, 56, 61),
            hover: c(66, 69, 76),
            border: c(84, 87, 94),
            line: c(58, 60, 65),
            text: c(232, 233, 236),
            weak: c(160, 163, 170),
            accent: c(88, 160, 248),
            select: c(38, 79, 130),
            select_soft: c(46, 56, 72),
            good: c(104, 201, 132),
            bad: c(255, 128, 118),
        }
    } else {
        Pal {
            bg: c(243, 243, 243),
            panel: c(251, 251, 251),
            field: Color32::WHITE,
            button: c(253, 253, 253),
            hover: c(229, 241, 251),
            border: c(188, 191, 196),
            line: c(222, 224, 228),
            text: c(26, 27, 30),
            weak: c(98, 102, 110),
            accent: c(0, 103, 192),
            select: c(204, 228, 250),
            select_soft: c(232, 242, 252),
            good: c(16, 124, 60),
            bad: c(184, 40, 30),
        }
    }
}

/// Uses the system's own interface font, so the program looks at home and can
/// show every language; the built-in font stays as the fallback.
pub fn install_fonts(ctx: &egui::Context) {
    let candidates: &[&str] = if cfg!(windows) {
        &["C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/tahoma.ttf"]
    } else if cfg!(target_os = "macos") {
        &["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf"]
    } else {
        &[
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
    };
    let mut fonts = egui::FontDefinitions::default();
    if let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts
            .font_data
            .insert("system".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "system".into());
        ctx.set_fonts(fonts);
    }
}

pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Relaxed);
    let p = pal();
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.bg;
        v.extreme_bg_color = p.field;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        v.selection.bg_fill = if dark { p.select } else { Color32::from_rgb(170, 208, 245) };
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.hyperlink_color = p.accent;
        let round = CornerRadius::same(4);
        for (w, fill, edge) in [
            (&mut v.widgets.noninteractive, p.bg, p.line),
            (&mut v.widgets.inactive, p.button, p.border),
            (&mut v.widgets.hovered, p.hover, p.accent),
            (&mut v.widgets.active, p.select, p.accent),
            (&mut v.widgets.open, p.hover, p.border),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, edge);
            w.fg_stroke = Stroke::new(1.0, p.text);
            w.corner_radius = round;
            w.expansion = 0.0;
        }
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
        s.spacing.menu_margin = egui::Margin::same(5);
        s.interaction.selectable_labels = false;
        for (name, size) in [
            (egui::TextStyle::Body, 13.0),
            (egui::TextStyle::Button, 13.0),
            (egui::TextStyle::Small, 11.5),
            (egui::TextStyle::Heading, 15.0),
        ] {
            s.text_styles.insert(name, FontId::proportional(size));
        }
    });
}

/// One line of text cut with "…" when it doesn't fit.
pub fn line(painter: &egui::Painter, rect: Rect, text: &str, size: f32, color: Color32, align: Align) {
    if text.is_empty() || rect.width() < 4.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width(),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = painter.layout_job(job);
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - galley.size().x / 2.0,
        Align::Max => rect.right() - galley.size().x,
    };
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
}

// ---------------------------------------------------------------------------
// Forms
// ---------------------------------------------------------------------------

/// Pixels per horizontal and vertical dialog unit.
pub const SX: f32 = 1.72;
pub const SY: f32 = 1.86;

pub struct Form<'a> {
    pub ui: &'a mut Ui,
    pub origin: Pos2,
    /// Shrinks the layout when the window is smaller than the dialog asked for.
    pub k: f32,
}

impl Form<'_> {
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let k = self.k;
        Rect::from_min_size(self.origin + vec2(x * SX * k, y * SY * k), vec2(w * SX * k, h * SY * k))
    }

    fn cell<R>(&mut self, r: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut child = self
            .ui
            .new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)));
        add(&mut child)
    }

    pub fn text(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) {
        self.colored(x, y, w, h, text, pal().text);
    }

    pub fn colored(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str, color: Color32) {
        let r = self.rect(x, y, w, h);
        self.cell(r, |ui| ui.add(egui::Label::new(RichText::new(text).color(color)).truncate()));
    }

    pub fn title(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) {
        let r = self.rect(x, y, w, h);
        self.cell(r, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(15.0).color(pal().accent)).truncate())
        });
    }

    /// Text over several lines, from the top of its box.
    pub fn para(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) {
        self.wrapped(x, y, w, h, RichText::new(text).size(12.0).color(pal().weak));
    }

    /// The same for a question or a message.
    pub fn ask(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) {
        self.wrapped(x, y, w, h, RichText::new(text).size(13.0).color(pal().text));
    }

    fn wrapped(&mut self, x: f32, y: f32, w: f32, h: f32, text: RichText) {
        let r = self.rect(x, y, w, h);
        let mut child = self
            .ui
            .new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Min)));
        child.add(egui::Label::new(text).wrap());
    }

    pub fn button(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) -> bool {
        self.button_if(true, x, y, w, h, text)
    }

    pub fn button_if(&mut self, on: bool, x: f32, y: f32, w: f32, h: f32, text: &str) -> bool {
        let r = self.rect(x, y, w, h);
        let mut child = self.ui.new_child(UiBuilder::new().max_rect(r));
        if !on {
            child.disable();
        }
        child.put(r, egui::Button::new(text).truncate()).clicked()
    }

    /// The button Enter presses.
    pub fn main_button(&mut self, on: bool, x: f32, y: f32, w: f32, h: f32, text: &str) -> bool {
        let r = self.rect(x, y, w, h);
        let p = pal();
        let mut child = self.ui.new_child(UiBuilder::new().max_rect(r));
        if !on {
            child.disable();
        }
        let b = egui::Button::new(RichText::new(text).color(if dark() { Color32::BLACK } else { Color32::WHITE }))
            .fill(p.accent)
            .stroke(Stroke::new(1.0, p.accent))
            .truncate();
        child.put(r, b).clicked()
    }

    pub fn check(&mut self, x: f32, y: f32, w: f32, h: f32, on: &mut bool, text: &str) -> Response {
        let r = self.rect(x, y, w, h);
        self.cell(r, |ui| ui.add(egui::Checkbox::new(on, text)))
    }

    pub fn radio(&mut self, x: f32, y: f32, w: f32, h: f32, on: bool, text: &str) -> bool {
        let r = self.rect(x, y, w, h);
        self.cell(r, |ui| ui.radio(on, text)).clicked()
    }

    pub fn edit(&mut self, x: f32, y: f32, w: f32, h: f32, value: &mut String) -> Response {
        self.edit_with(x, y, w, h, value, |e| e)
    }

    pub fn edit_with<'t>(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        value: &'t mut String,
        set: impl FnOnce(egui::TextEdit<'t>) -> egui::TextEdit<'t>,
    ) -> Response {
        let r = self.rect(x, y, w, h);
        let e = egui::TextEdit::singleline(value)
            .desired_width(r.width())
            .min_size(r.size())
            .align(Align2::LEFT_CENTER);
        self.ui.put(r, set(e))
    }

    pub fn shown(&mut self, x: f32, y: f32, w: f32, h: f32, value: &str) {
        let mut v = value;
        let r = self.rect(x, y, w, h);
        self.ui.put(
            r,
            egui::TextEdit::singleline(&mut v)
                .desired_width(r.width())
                .min_size(r.size())
                .align(Align2::LEFT_CENTER),
        );
    }

    pub fn number(&mut self, x: f32, y: f32, w: f32, h: f32, value: &mut u32, range: std::ops::RangeInclusive<u32>) -> Response {
        let r = self.rect(x, y, w, h);
        self.ui.put(r, egui::DragValue::new(value).range(range).speed(0.1))
    }

    pub fn clock(&mut self, x: f32, y: f32, time: &mut (u32, u32), on: bool) {
        let r = self.rect(x, y, 62.0, 14.0);
        self.cell(r, |ui| {
            ui.add_enabled_ui(on, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let two = |n: f64, _: std::ops::RangeInclusive<usize>| format!("{n:02}");
                ui.add_sized([36.0, 24.0], egui::DragValue::new(&mut time.0).range(0..=23).speed(0.1).custom_formatter(two));
                ui.label(":");
                ui.add_sized([36.0, 24.0], egui::DragValue::new(&mut time.1).range(0..=59).speed(0.2).custom_formatter(two));
            });
        });
    }

    pub fn combo<T: PartialEq + Clone>(&mut self, id: impl std::hash::Hash + std::fmt::Debug, x: f32, y: f32, w: f32, value: &mut T, choices: &[(T, String)]) -> bool {
        let r = self.rect(x, y, w, 14.0);
        let now = choices.iter().find(|c| c.0 == *value).map_or(String::new(), |c| c.1.clone());
        let mut changed = false;
        self.cell(r, |ui| {
            ui.spacing_mut().interact_size.y = r.height();
            egui::ComboBox::from_id_salt(id)
                .width(r.width())
                .height(340.0)
                .truncate()
                .selected_text(now)
                .show_ui(ui, |ui| {
                    for (v, text) in choices {
                        changed |= ui.selectable_value(value, v.clone(), text.as_str()).changed();
                    }
                });
        });
        changed
    }

    pub fn group(&mut self, x: f32, y: f32, w: f32, h: f32, title: &str) {
        let p = pal();
        let r = self.rect(x, y + 4.0, w, h - 4.0);
        let painter = self.ui.painter();
        painter.rect_stroke(r, 5.0, Stroke::new(1.0, p.line), StrokeKind::Inside);
        if !title.is_empty() {
            let galley = painter.layout_no_wrap(title.to_string(), FontId::proportional(12.5), p.weak);
            let at = pos2(r.left() + 10.0, r.top() - galley.size().y / 2.0);
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 0.0)), 0.0, p.bg);
            painter.galley(at, galley, p.weak);
        }
    }

    pub fn rule(&mut self, x: f32, y: f32, w: f32) {
        let r = self.rect(x, y, w, 0.0);
        self.ui
            .painter()
            .hline(r.x_range(), r.top(), Stroke::new(1.0, pal().line));
    }

    pub fn icon(&mut self, x: f32, y: f32, px: f32, icon: crate::icons::Icon) {
        let at = self.origin + vec2(x * SX, y * SY);
        crate::icons::draw(self.ui.painter(), Rect::from_min_size(at, Vec2::splat(px)), icon, true);
    }

    /// A white box with a border for a list or table.
    pub fn boxed<R>(&mut self, x: f32, y: f32, w: f32, h: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
        let p = pal();
        let r = self.rect(x, y, w, h);
        self.ui
            .painter()
            .rect(r, 4.0, p.field, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let mut child = self.ui.new_child(
            UiBuilder::new()
                .id_salt((x as i32, y as i32))
                .max_rect(r.shrink(3.0))
                .layout(Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(r.shrink(1.0).intersect(self.ui.clip_rect()));
        add(&mut child)
    }

    /// A row of tabs; returns nothing and changes `current`.
    pub fn tabs(&mut self, x: f32, y: f32, names: &[&str], current: &mut usize) {
        let p = pal();
        let mut at = self.origin + vec2(x * SX, y * SY);
        for (i, name) in names.iter().enumerate() {
            let color = if i == *current { p.accent } else { p.text };
            let galley = self
                .ui
                .painter()
                .layout_no_wrap(name.to_string(), FontId::proportional(13.0), color);
            let r = Rect::from_min_size(at, vec2(galley.size().x + 20.0, 26.0));
            let resp = self.ui.interact(r, self.ui.scope_id().with(("tab", i)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == *current, *name));
            if resp.clicked() {
                *current = i;
            }
            let painter = self.ui.painter();
            if resp.hovered() && i != *current {
                painter.rect_filled(r, 4.0, p.hover);
            }
            painter.galley(r.center() - galley.size() / 2.0, galley, color);
            if i == *current {
                painter.rect_filled(
                    Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 3.0), pos2(r.right() - 8.0, r.bottom() - 1.0)),
                    1.0,
                    p.accent,
                );
            }
            at.x = r.right() + 2.0;
        }
        let left = self.origin.x + x * SX;
        let right = self.ui.max_rect().right();
        self.ui
            .painter()
            .hline(left..=right, at.y + 26.0, Stroke::new(1.0, p.line));
    }
}

/// A dialog of `w` by `h` layout units. False in the first value once closed.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: u64,
    top: bool,
    title: &str,
    w: f32,
    h: f32,
    add: impl FnOnce(&mut Form) -> R,
) -> (bool, Option<R>) {
    let mut open = true;
    let area = ctx.content_rect();
    // A dialog keeps its proportions but shrinks to fit a small window.
    let room_x = (area.width() - 24.0).max(200.0) / (w * SX);
    let room_y = (area.height() - 90.0).max(160.0) / (h * SY);
    let k = room_x.min(room_y).min(1.0);
    let size = vec2(w * SX * k, h * SY * k);
    let shift = (id % 6) as f32 * 18.0;
    let pos = area.center() - (size + vec2(14.0, 46.0)) / 2.0 + vec2(shift, shift);
    let result = egui::Window::new(RichText::new(title).size(13.5))
        .id(Id::unique(("dialog", id)))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(pos.max(area.min))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let mut form = Form { ui, origin: rect.min, k };
            add(&mut form)
        });
    if top && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    (open, result.and_then(|r| r.inner))
}

/// The picture of the program itself: a rounded tile with an arrow into a tray.
pub fn app_icon(size: usize) -> egui::IconData {
    let n = size as f32;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let (mut tile, mut mark) = (0.0, 0.0);
            for s in 0..16 {
                let px = (x as f32 + (s % 4) as f32 / 4.0 + 0.125) / n;
                let py = (y as f32 + (s / 4) as f32 / 4.0 + 0.125) / n;
                let d = vec2((px - 0.5).abs() - 0.26, (py - 0.5).abs() - 0.26).max(Vec2::ZERO).length();
                if d < 0.2 {
                    tile += 1.0 / 16.0;
                }
                let shaft = (px - 0.5).abs() < 0.065 && (0.2..0.5).contains(&py);
                let head = (0.42..0.62).contains(&py) && (px - 0.5).abs() < 0.62 - py;
                let tray = (0.25..0.75).contains(&px)
                    && ((0.7..0.79).contains(&py) || ((0.58..0.79).contains(&py) && !(0.33..0.67).contains(&px)));
                if shaft || head || tray {
                    mark += 1.0 / 16.0;
                }
            }
            let t = (x + y) as f32 / (2.0 * n);
            let mix = |a: f32, b: f32| {
                let base = a + (b - a) * t;
                (base + (255.0 - base) * mark) as u8
            };
            rgba.extend([mix(20.0, 92.0), mix(150.0, 70.0), mix(168.0, 214.0), (tile * 255.0) as u8]);
        }
    }
    egui::IconData { rgba, width: size as u32, height: size as u32 }
}

pub fn centered(ui: &Ui, text: &str) {
    ui.painter().text(
        ui.max_rect().center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(13.0),
        pal().weak,
    );
}
