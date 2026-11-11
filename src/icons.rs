//! The one icon set: drawn on a 16px grid with a 1.5px stroke and round caps (egui strokes end
//! square, so every segment gets a dot at each end). Icons go on controls only.
use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Plus,
    Papers,
    Pin,
    Dots,
    Close,
    Bell,
    Lock,
    Search,
    Trash,
    Restore,
    Checklist,
    Bullets,
}

const STROKE: f32 = 1.5;

struct Pen<'a> {
    p: &'a Painter,
    origin: Pos2,
    k: f32,
    color: Color32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.k
    }
    fn polyline(&self, pts: &[(f32, f32)]) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.at(x, y)).collect();
        let w = STROKE * self.k;
        for pair in pts.windows(2) {
            self.p.line_segment([pair[0], pair[1]], Stroke::new(w, self.color));
        }
        for q in &pts {
            self.p.circle_filled(*q, w / 2.0, self.color);
        }
    }
    fn closed(&self, pts: &[(f32, f32)]) {
        let mut v = pts.to_vec();
        v.push(pts[0]);
        self.polyline(&v);
    }
    fn fill(&self, pts: &[(f32, f32)]) {
        let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.p.add(Shape::convex_polygon(pts, self.color, Stroke::NONE));
    }
    fn ring(&self, x: f32, y: f32, r: f32) {
        self.p.circle_stroke(self.at(x, y), r * self.k, Stroke::new(STROKE * self.k, self.color));
    }
    fn dot(&self, x: f32, y: f32, r: f32) {
        self.p.circle_filled(self.at(x, y), r * self.k, self.color);
    }
    fn arc(&self, cx: f32, cy: f32, r: f32, from_deg: f32, to_deg: f32) -> Vec<(f32, f32)> {
        let n = 12;
        (0..=n)
            .map(|i| {
                let a = (from_deg + (to_deg - from_deg) * i as f32 / n as f32).to_radians();
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    }
}

/// Draws `icon` centred on `center`; `size` is the icon's edge in points (16 at 100%).
pub fn draw(p: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32, filled: bool) {
    let k = size / 16.0;
    let pen = Pen { p, origin: center - vec2(8.0, 8.0) * k, k, color };
    match icon {
        Icon::Plus => {
            pen.polyline(&[(8.0, 3.0), (8.0, 13.0)]);
            pen.polyline(&[(3.0, 8.0), (13.0, 8.0)]);
        }
        Icon::Close => {
            pen.polyline(&[(4.0, 4.0), (12.0, 12.0)]);
            pen.polyline(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Dots => {
            for x in [3.0, 8.0, 13.0] {
                pen.dot(x, 8.0, 1.35);
            }
        }
        Icon::Papers => {
            pen.polyline(&[(5.5, 5.0), (5.5, 2.5), (13.5, 2.5), (13.5, 10.5), (11.0, 10.5)]);
            pen.closed(&[(2.5, 5.5), (10.5, 5.5), (10.5, 13.5), (2.5, 13.5)]);
        }
        Icon::Pin => {
            let body = [(6.5, 2.0), (9.5, 2.0), (9.5, 6.5), (12.0, 9.0), (4.0, 9.0), (6.5, 6.5)];
            if filled {
                pen.fill(&[(6.5, 2.0), (9.5, 2.0), (9.5, 6.5), (6.5, 6.5)]);
                pen.fill(&[(6.5, 6.5), (9.5, 6.5), (12.0, 9.0), (4.0, 9.0)]);
            }
            pen.closed(&body);
            pen.polyline(&[(5.0, 2.0), (11.0, 2.0)]);
            pen.polyline(&[(8.0, 9.0), (8.0, 14.5)]);
        }
        Icon::Bell => {
            // Screen y points down, so 180°→360° sweeps over the top of the dome.
            let mut dome = vec![(4.0, 10.5)];
            dome.extend(pen.arc(8.0, 7.0, 4.0, 180.0, 360.0));
            dome.push((12.0, 10.5));
            if filled {
                pen.fill(&dome);
            }
            pen.polyline(&dome);
            pen.polyline(&[(2.8, 10.8), (13.2, 10.8)]);
            pen.polyline(&[(6.8, 13.4), (9.2, 13.4)]);
        }
        Icon::Lock => {
            pen.closed(&[(3.5, 7.5), (12.5, 7.5), (12.5, 13.5), (3.5, 13.5)]);
            let mut shackle = vec![(5.5, 7.5)];
            shackle.extend(pen.arc(8.0, 5.0, 2.5, 180.0, 360.0));
            shackle.push((10.5, 7.5));
            pen.polyline(&shackle);
        }
        Icon::Search => {
            pen.ring(7.0, 7.0, 4.5);
            pen.polyline(&[(10.4, 10.4), (13.5, 13.5)]);
        }
        Icon::Trash => {
            pen.polyline(&[(2.5, 4.5), (13.5, 4.5)]);
            pen.polyline(&[(6.0, 4.5), (6.0, 2.5), (10.0, 2.5), (10.0, 4.5)]);
            pen.polyline(&[(4.0, 4.5), (4.8, 13.5), (11.2, 13.5), (12.0, 4.5)]);
            pen.polyline(&[(6.7, 7.0), (6.7, 11.0)]);
            pen.polyline(&[(9.3, 7.0), (9.3, 11.0)]);
        }
        Icon::Restore => {
            let arc = pen.arc(8.5, 8.5, 5.0, 200.0, 520.0);
            pen.polyline(&arc);
            let (sx, sy) = arc[0];
            pen.polyline(&[(sx - 0.5, sy - 3.2), (sx, sy), (sx + 3.0, sy - 0.8)]);
        }
        Icon::Checklist => {
            pen.closed(&[(2.0, 2.5), (6.5, 2.5), (6.5, 7.0), (2.0, 7.0)]);
            pen.polyline(&[(3.2, 4.8), (4.1, 5.8), (5.6, 3.6)]);
            pen.polyline(&[(9.0, 4.75), (14.0, 4.75)]);
            pen.closed(&[(2.0, 9.0), (6.5, 9.0), (6.5, 13.5), (2.0, 13.5)]);
            pen.polyline(&[(9.0, 11.25), (14.0, 11.25)]);
        }
        Icon::Bullets => {
            pen.dot(3.5, 4.75, 1.4);
            pen.dot(3.5, 11.25, 1.4);
            pen.polyline(&[(7.0, 4.75), (14.0, 4.75)]);
            pen.polyline(&[(7.0, 11.25), (14.0, 11.25)]);
        }
    }
}

/// A checklist tick inside a box of edge `size` with its top-left at `min`.
pub fn tick(p: &Painter, min: Pos2, size: f32, color: Color32) {
    let w = (size * 0.13).max(1.4);
    let pts = [pos2(0.2, 0.52), pos2(0.42, 0.74), pos2(0.82, 0.24)].map(|q| min + q.to_vec2() * size);
    p.line_segment([pts[0], pts[1]], Stroke::new(w, color));
    p.line_segment([pts[1], pts[2]], Stroke::new(w, color));
    for q in pts {
        p.circle_filled(q, w / 2.0, color);
    }
}
