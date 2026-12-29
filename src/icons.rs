// Every icon in the program, drawn here from lines on a 24 by 24 grid.

use crate::widgets::{dark, pal};
use egui::epaint::{PathShape, PathStroke};
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Add,
    Resume,
    Stop,
    StopAll,
    Delete,
    DeleteDone,
    Options,
    Scheduler,
    StartQueue,
    StopQueue,
    All,
    Unfinished,
    Finished,
    Folder,
    Queue,
    Done,
    Warning,
}

struct Pen<'a> {
    painter: &'a Painter,
    rect: Rect,
    from: Color32,
    to: Color32,
    width: f32,
}

impl Pen<'_> {
    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        self.rect.min + vec2(x, y) * (self.rect.width() / 24.0)
    }
    fn path(&self, points: &[(f32, f32)], closed: bool) {
        let points: Vec<Pos2> = points.iter().map(|p| self.at(*p)).collect();
        let (rect, a, b) = (self.rect, self.from, self.to);
        let stroke = PathStroke::new_uv(self.width, move |_, p| {
            let t = ((p.x - rect.left()) + (p.y - rect.top())) / (rect.width() + rect.height());
            a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
        });
        self.painter.add(Shape::Path(PathShape {
            points,
            closed,
            fill: Color32::TRANSPARENT,
            stroke,
        }));
    }
    fn arc(&self, c: (f32, f32), r: f32, from: f32, to: f32) {
        let steps = ((to - from).abs() / TAU * 48.0).ceil().max(4.0) as usize;
        let full = (to - from).abs() >= TAU - 0.01;
        let points: Vec<_> = (0..=steps - full as usize)
            .map(|i| {
                let a = from + (to - from) * i as f32 / steps as f32;
                (c.0 + r * a.cos(), c.1 + r * a.sin())
            })
            .collect();
        self.path(&points, full);
    }
    fn ring(&self, c: (f32, f32), r: f32) {
        self.arc(c, r, 0.0, TAU);
    }
    fn round(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let mut points = Vec::new();
        for (cx, cy, start) in [
            (x + w - r, y + r, -0.25),
            (x + w - r, y + h - r, 0.0),
            (x + r, y + h - r, 0.25),
            (x + r, y + r, 0.5),
        ] {
            for i in 0..=4 {
                let a = (start + i as f32 / 16.0) * TAU;
                points.push((cx + r * a.cos(), cy + r * a.sin()));
            }
        }
        self.path(&points, true);
    }
}

/// Draws an icon into a square. Icons that can't be used now are grey.
pub fn draw(painter: &Painter, rect: Rect, icon: Icon, enabled: bool) {
    let c = Color32::from_rgb;
    let (from, to) = match icon {
        Icon::Add => (c(20, 160, 120), c(10, 120, 190)),
        Icon::Resume | Icon::StartQueue => (c(16, 150, 200), c(34, 160, 90)),
        Icon::Stop | Icon::StopQueue => (c(236, 130, 40), c(206, 50, 80)),
        Icon::StopAll => (c(225, 70, 60), c(170, 30, 90)),
        Icon::Delete => (c(230, 90, 70), c(200, 50, 120)),
        Icon::DeleteDone => (c(150, 80, 200), c(30, 150, 130)),
        Icon::Options => (c(90, 100, 220), c(40, 150, 210)),
        Icon::Scheduler => (c(120, 80, 210), c(230, 110, 90)),
        Icon::Finished | Icon::Done => (c(20, 160, 100), c(20, 130, 90)),
        Icon::Unfinished | Icon::Warning => (c(230, 150, 30), c(220, 110, 40)),
        Icon::Folder => (c(224, 160, 30), c(210, 130, 20)),
        _ => (c(30, 120, 210), c(60, 90, 200)),
    };
    let tune = |x: Color32| {
        if !enabled {
            pal().border
        } else if dark() {
            x.lerp_to_gamma(Color32::WHITE, 0.25)
        } else {
            x
        }
    };
    let pen = Pen {
        painter,
        rect,
        from: tune(from),
        to: tune(to),
        width: (rect.width() / 24.0 * 1.6).max(1.2),
    };
    match icon {
        Icon::Add => {
            pen.ring((12.0, 12.0), 9.5);
            pen.path(&[(12.0, 7.2), (12.0, 16.8)], false);
            pen.path(&[(7.2, 12.0), (16.8, 12.0)], false);
        }
        Icon::Resume => {
            pen.ring((12.0, 12.0), 9.5);
            pen.path(&[(9.6, 7.8), (16.4, 12.0), (9.6, 16.2)], true);
        }
        Icon::Stop => {
            pen.ring((12.0, 12.0), 9.5);
            pen.path(&[(9.5, 8.0), (9.5, 16.0)], false);
            pen.path(&[(14.5, 8.0), (14.5, 16.0)], false);
        }
        Icon::StopAll => {
            let points: Vec<_> = (0..8)
                .map(|i| {
                    let a = (i as f32 + 0.5) / 8.0 * TAU;
                    (12.0 + 10.2 * a.cos(), 12.0 + 10.2 * a.sin())
                })
                .collect();
            pen.path(&points, true);
            pen.round(8.4, 8.4, 7.2, 7.2, 1.0);
        }
        Icon::Delete | Icon::DeleteDone => {
            pen.path(&[(3.5, 6.0), (20.5, 6.0)], false);
            pen.path(&[(9.0, 5.8), (9.6, 3.0), (14.4, 3.0), (15.0, 5.8)], false);
            pen.path(&[(5.6, 6.2), (6.8, 21.0), (17.2, 21.0), (18.4, 6.2)], false);
            if icon == Icon::Delete {
                pen.path(&[(10.0, 10.0), (10.4, 17.2)], false);
                pen.path(&[(14.0, 10.0), (13.6, 17.2)], false);
            } else {
                pen.path(&[(8.9, 13.6), (11.2, 16.0), (15.4, 11.0)], false);
            }
        }
        Icon::Options => {
            for (y, x) in [(6.0, 15.5), (12.0, 8.0), (18.0, 13.5)] {
                pen.path(&[(3.0, y), (x - 2.4, y)], false);
                pen.path(&[(x + 2.4, y), (21.0, y)], false);
                pen.ring((x, y), 2.4);
            }
        }
        Icon::Scheduler => {
            pen.ring((12.0, 13.0), 8.6);
            pen.path(&[(12.0, 8.0), (12.0, 13.0), (15.6, 15.0)], false);
            pen.path(&[(3.0, 6.2), (6.4, 3.0)], false);
            pen.path(&[(21.0, 6.2), (17.6, 3.0)], false);
        }
        Icon::StartQueue | Icon::StopQueue => {
            for (y, to) in [(5.0, 20.0), (10.5, 20.0), (16.0, 10.0)] {
                pen.path(&[(3.0, y), (to, y)], false);
            }
            if icon == Icon::StartQueue {
                pen.path(&[(14.0, 14.0), (21.2, 18.0), (14.0, 22.0)], true);
            } else {
                pen.round(14.0, 14.6, 7.0, 7.0, 1.0);
            }
        }
        Icon::All => {
            pen.path(&[(12.0, 3.0), (12.0, 14.0)], false);
            pen.path(&[(7.4, 9.8), (12.0, 14.4), (16.6, 9.8)], false);
            pen.path(&[(3.5, 14.5), (3.5, 20.5), (20.5, 20.5), (20.5, 14.5)], false);
        }
        Icon::Unfinished => {
            pen.arc((12.0, 12.0), 9.0, 0.0, TAU * 0.8);
            pen.path(&[(12.0, 7.0), (12.0, 12.4), (15.6, 12.4)], false);
        }
        Icon::Finished | Icon::Done => {
            pen.ring((12.0, 12.0), 9.0);
            pen.path(&[(7.6, 12.4), (10.8, 15.6), (16.4, 9.0)], false);
        }
        Icon::Folder => {
            pen.path(
                &[(3.0, 19.5), (3.0, 5.0), (9.5, 5.0), (11.8, 7.8), (21.0, 7.8), (21.0, 19.5)],
                true,
            );
        }
        Icon::Queue => {
            for y in [6.0, 12.0, 18.0] {
                pen.ring((4.6, y), 1.4);
                pen.path(&[(9.0, y), (21.0, y)], false);
            }
        }
        Icon::Warning => {
            pen.path(&[(12.0, 3.0), (22.0, 20.5), (2.0, 20.5)], true);
            pen.path(&[(12.0, 9.5), (12.0, 14.8)], false);
            pen.path(&[(12.0, 17.0), (12.0, 18.2)], false);
        }
    }
}

/// A small coloured sheet for a file, by its category.
pub fn file(painter: &Painter, rect: Rect, category: &str) {
    let c = Color32::from_rgb;
    let color = match category {
        "Compressed" => c(214, 146, 30),
        "Documents" => c(48, 112, 204),
        "Music" => c(196, 74, 150),
        "Programs" => c(70, 140, 100),
        "Video" => c(122, 86, 206),
        _ => c(116, 126, 140),
    };
    let u = rect.width() / 16.0;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * u;
    let white = Stroke::new(1.3 * u, Color32::WHITE);
    painter.rect(
        Rect::from_min_max(at(1.5, 0.5), at(14.5, 15.5)),
        2.5 * u,
        color,
        Stroke::NONE,
        StrokeKind::Inside,
    );
    match category {
        "Video" => {
            painter.add(Shape::convex_polygon(
                vec![at(6.0, 4.8), at(11.4, 8.0), at(6.0, 11.2)],
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
        "Music" => {
            painter.circle_filled(at(6.4, 10.8), 1.8 * u, Color32::WHITE);
            painter.line_segment([at(7.7, 10.8), at(7.7, 4.2)], white);
            painter.line_segment([at(7.7, 4.4), at(10.8, 5.8)], white);
        }
        "Compressed" => {
            for i in 0..4 {
                let y = 2.6 + i as f32 * 2.2;
                let x = if i % 2 == 0 { 6.6 } else { 8.2 };
                painter.line_segment([at(x, y), at(x + 1.4, y)], white);
            }
            painter.rect_filled(Rect::from_min_max(at(6.2, 11.0), at(9.8, 13.4)), u, Color32::WHITE);
        }
        "Programs" => {
            let r = Rect::from_min_max(at(4.0, 4.4), at(12.0, 11.6));
            painter.rect_stroke(r, u, Stroke::new(1.1 * u, Color32::WHITE), StrokeKind::Inside);
            painter.line_segment([at(4.2, 6.6), at(11.8, 6.6)], white);
        }
        _ => {
            for (y, to) in [(5.0, 11.4), (8.0, 11.4), (11.0, 9.0)] {
                painter.line_segment([at(4.6, y), at(to, y)], white);
            }
        }
    }
}

/// The little triangle of a tree branch or a sorted column.
pub fn triangle(painter: &Painter, center: Pos2, turn: f32, size: f32, color: Color32) {
    let p = |a: f32| {
        let a = (a + turn) * TAU;
        pos2(center.x + size * a.cos(), center.y + size * a.sin())
    };
    painter.add(Shape::convex_polygon(
        vec![p(0.0), p(0.36), p(0.64)],
        color,
        Stroke::NONE,
    ));
}
