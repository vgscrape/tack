//! Drawing the papers. Every function takes a `Sheet` whose `k` scales the drawing, so the same
//! code paints a 260pt note and the 40pt thumbnails in the style picker; nothing here knows which.
//! Layers, bottom to top: `shadow`, `paper` (fill, printing, motifs), `rules` (scrolls with the
//! text), the text itself, then `over` (tape, scanlines) and the controls.
use egui::epaint::{CornerRadius, Mesh, Shadow, TextShape};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use crate::styles::{Look, Style, with_alpha};

pub struct Sheet<'a> {
    /// The paper's outline, without the window's shadow margin.
    pub paper: Rect,
    /// Header band height, already multiplied by `k`.
    pub header: f32,
    pub k: f32,
    /// Per-note variation for fibres, dust and bubbles, so each note keeps its own.
    pub seed: u64,
    pub tint: Option<&'a str>,
    /// Creation time, printed on the receipt, the phone message and the blueprint's title block.
    pub created: i64,
    pub id: &'a str,
    /// The manila folder types the note's title on its tab label.
    pub title: &'a str,
    /// Width the header controls cover on the right while they show, so printing can avoid them.
    pub controls: f32,
}

impl Sheet<'_> {
    fn printed(&self, style: Style) -> f32 {
        style.printed_height() * self.k
    }
    /// Top of the area the text sits in.
    pub fn body_top(&self, style: Style) -> f32 {
        (self.paper.top() + self.header + self.printed(style)).min(self.paper.bottom())
    }
}

// ---- small helpers ----

/// SplitMix64: a few lines, no dependency, and the same dust on every run for a given note.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

pub fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn rgba(hex: u32, a: f32) -> Color32 {
    with_alpha(rgb(hex), a)
}

/// Mixes two colours in sRGB, alpha included.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(m(ar, br), m(ag, bg), m(ab, bb), m(aa, ba))
}

fn white(a: f32) -> Color32 {
    with_alpha(Color32::WHITE, a)
}

fn black(a: f32) -> Color32 {
    with_alpha(Color32::BLACK, a)
}

/// A paper is dark when light ink sits on it; chrome and the reminder chip flip for those.
pub fn is_dark(look: &Look) -> bool {
    let [r, g, b, _] = look.ink.to_srgba_unmultiplied();
    (u32::from(r) + u32::from(g) + u32::from(b)) > 3 * 150
}

fn vgrad(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(rect.left_top(), top);
    m.colored_vertex(rect.right_top(), top);
    m.colored_vertex(rect.right_bottom(), bottom);
    m.colored_vertex(rect.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// Fills a convex polygon with a colour per vertex, fanned from its centroid.
fn fan(p: &Painter, pts: &[Pos2], color_at: impl Fn(Pos2) -> Color32) {
    if pts.len() < 3 {
        return;
    }
    let c = pts.iter().fold(Vec2::ZERO, |s, q| s + q.to_vec2()) / pts.len() as f32;
    let c = c.to_pos2();
    let mut m = Mesh::default();
    m.colored_vertex(c, color_at(c));
    for q in pts {
        m.colored_vertex(*q, color_at(*q));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

/// A rounded rectangle as a convex polygon, clockwise from the top-left arc.
fn rounded(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let corners = [
        (pos2(rect.left() + r, rect.top() + r), 180.0),
        (pos2(rect.right() - r, rect.top() + r), 270.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
    ];
    let mut out = Vec::with_capacity(28);
    for (c, start) in corners {
        for i in 0..=6 {
            let a = f32::to_radians(start + 90.0 * i as f32 / 6.0);
            out.push(c + vec2(a.cos(), a.sin()) * r);
        }
    }
    out
}

fn disk(c: Pos2, r: f32, n: usize) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect()
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Sutherland–Hodgman: `subject` clipped to the convex `clip` polygon (clockwise on screen).
fn clip_convex(subject: &[Pos2], clip: &[Pos2]) -> Vec<Pos2> {
    let mut out = subject.to_vec();
    for i in 0..clip.len() {
        if out.is_empty() {
            break;
        }
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let inside = |q: Pos2| cross(b - a, q - a) >= 0.0;
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (cur, prev) = (input[j], input[(j + input.len() - 1) % input.len()]);
            let hit = |p: Pos2, q: Pos2| {
                let (d1, d2) = (cross(b - a, p - a), cross(b - a, q - a));
                p + (q - p) * (d1 / (d1 - d2))
            };
            match (inside(prev), inside(cur)) {
                (true, true) => out.push(cur),
                (true, false) => out.push(hit(prev, cur)),
                (false, true) => {
                    out.push(hit(prev, cur));
                    out.push(cur);
                }
                (false, false) => {}
            }
        }
    }
    out
}

/// Draws convex shapes cut to the paper's own outline, for motifs that run off its edge.
struct Cut<'a> {
    p: &'a Painter,
    clip: Vec<Pos2>,
}

impl Cut<'_> {
    fn poly(&self, pts: &[Pos2], color: Color32) {
        let c = clip_convex(pts, &self.clip);
        if c.len() >= 3 {
            self.p.add(Shape::convex_polygon(c, color, Stroke::NONE));
        }
    }
    fn grad(&self, pts: &[Pos2], color_at: impl Fn(Pos2) -> Color32) {
        fan(self.p, &clip_convex(pts, &self.clip), color_at);
    }
    fn disk(&self, c: Pos2, r: f32, color: Color32) {
        self.poly(&disk(c, r, 28), color);
    }
}

fn print(p: &Painter, text: &str, at: Pos2, align: Align2, face: &str, size: f32, coords: &[(&[u8; 4], f32)], color: Color32, tracking: f32) -> Rect {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: FontId::new(size, FontFamily::Name(face.into())),
            color,
            extra_letter_spacing: tracking,
            coords: egui::epaint::text::VariationCoords::new(coords.iter().copied()),
            ..TextFormat::default()
        },
    );
    let galley = p.ctx().fonts_mut(|f| f.layout_job(job));
    let rect = align.anchor_size(at, galley.size());
    p.galley(rect.min, galley, color);
    rect
}

fn local(ms: i64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(ms).single().expect("a valid local time")
}

// ---- outlines ----

/// The chamfer on the kraft tag's left end.
fn kraft_outline(r: Rect, k: f32) -> Vec<Pos2> {
    let cut = (16.0 * k).min(r.height() * 0.3);
    vec![
        pos2(r.left() + cut, r.top()),
        r.right_top(),
        r.right_bottom(),
        pos2(r.left() + cut, r.bottom()),
        pos2(r.left(), r.bottom() - cut),
        pos2(r.left(), r.top() + cut),
    ]
}

fn kraft_hole(r: Rect, k: f32) -> Pos2 {
    pos2(r.left() + 15.0 * k, r.center().y)
}

fn manila_tab(r: Rect, s: &Sheet) -> (Vec<Pos2>, f32) {
    let k = s.k;
    let tab_w = (r.width() * 0.62).max(170.0 * k).min(r.width());
    let left = r.right() - tab_w;
    let slant = 12.0 * k;
    let top = r.top();
    let base = r.top() + s.header;
    let round = 4.0 * k;
    (
        vec![pos2(left, base), pos2(left + slant, top), pos2(r.right() - round, top), pos2(r.right(), top + round), pos2(r.right(), base)],
        left + slant,
    )
}

const TEETH_W: f32 = 8.0;

// ---- layers ----

pub fn shadow(p: &Painter, style: Style, look: &Look, s: &Sheet) {
    let k = s.k;
    let r = s.paper;
    let drop = |rect: Rect, radius: f32, alpha: f32, blur: f32, dy: f32| {
        let shadow = Shadow { offset: [0, (dy * k).round() as i8], blur: (blur * k).round().clamp(1.0, 255.0) as u8, spread: 0, color: black(alpha) };
        p.add(shadow.as_shape(rect, radius));
    };
    match style {
        // The middle lies flat; the two bottom corners curl up and throw more shadow.
        Style::Sticky => {
            drop(r, 1.0, 0.16, 6.0, 1.0);
            let curl = vec2(r.width() * 0.32, (14.0 * k).min(r.height() / 2.0));
            drop(Rect::from_min_size(pos2(r.left() + 3.0 * k, r.bottom() - curl.y), curl), 2.0, 0.2, 9.0, 4.0);
            drop(Rect::from_min_size(pos2(r.right() - 3.0 * k - curl.x, r.bottom() - curl.y), curl), 2.0, 0.2, 9.0, 4.0);
        }
        Style::Receipt => drop(Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 4.0 * k)), 0.0, 0.22, 10.0, 3.0),
        Style::Manila => {
            let (tab, _) = manila_tab(r, s);
            drop(Rect::from_min_max(pos2(r.left(), r.top() + s.header), r.max), look.radius, 0.24, 10.0, 3.0);
            drop(Rect::from_min_max(pos2(tab[0].x + 6.0 * k, r.top()), pos2(r.right(), r.top() + s.header)), 2.0, 0.16, 8.0, 2.0);
        }
        Style::Kraft => drop(Rect::from_min_max(pos2(r.left() + 6.0 * k, r.top()), r.max), 2.0, 0.26, 10.0, 3.0),
        Style::Vellum => drop(r, look.radius, 0.1, 8.0, 2.0),
        Style::Aero => drop(r, look.radius * k, 0.28, 14.0, 4.0),
        _ => drop(r, look.radius * k, 0.24, 10.0, 3.0),
    }
}

pub fn paper(p: &Painter, style: Style, look: &Look, s: &Sheet) {
    let k = s.k;
    let r = s.paper;
    let header = Rect::from_min_max(r.min, pos2(r.right(), (r.top() + s.header).min(r.bottom())));
    let body_top = s.body_top(style);
    let mut rng = Rng(s.seed);
    match style {
        Style::Sticky => {
            p.rect_filled(r, 1.0, look.paper);
            vgrad(p, r, with_alpha(Color32::BLACK, 0.0), black(0.04));
            // The glossy adhesive band.
            vgrad(p, header, white(0.24), white(0.1));
            p.hline(r.x_range(), header.bottom(), Stroke::new(k, black(0.05)));
        }
        Style::Index => {
            p.rect_filled(r, look.radius * k, look.paper);
            p.hline(r.x_range(), header.bottom() - 1.5 * k, Stroke::new(1.3 * k, rgba(0xd9_4a4a, 0.8)));
        }
        Style::Legal => {
            p.rect_filled(r, look.radius * k, look.paper);
            let rad = (look.radius * k).round() as u8;
            p.rect_filled(header, CornerRadius { nw: rad, ne: rad, sw: 0, se: 0 }, rgb(0x7b_2734));
            p.hline(header.x_range(), header.bottom() - 4.0 * k, Stroke::new(k, white(0.08)));
            vgrad(p, header, white(0.06), black(0.12));
            // Perforation under the binding.
            let mut x = r.left() + 3.0 * k;
            while x < r.right() {
                p.circle_filled(pos2(x, header.bottom() + 4.0 * k), 0.8 * k, rgba(0x8a_7d2e, 0.35));
                x += 4.0 * k;
            }
            for dx in [33.0, 36.5] {
                p.vline(r.left() + dx * k, header.bottom()..=r.bottom(), Stroke::new(0.9 * k, rgba(0xd8_5555, 0.8)));
            }
        }
        Style::Graph => {
            p.rect_filled(r, look.radius * k, look.paper);
            p.hline(r.x_range(), header.bottom() - 1.0 * k, Stroke::new(1.6 * k, rgba(0x5f_9a48, 0.7)));
        }
        Style::Kraft => kraft(p, look, s, &mut rng),
        Style::Receipt => {
            let th = Style::Receipt.bottom_edge() * k;
            let base = r.bottom() - th;
            p.rect_filled(Rect::from_min_max(r.min, pos2(r.right(), base)), 0.0, look.paper);
            let tw = TEETH_W * k;
            let n = (r.width() / tw).round().max(1.0);
            let tw = r.width() / n;
            for i in 0..n as usize {
                let x = r.left() + i as f32 * tw;
                p.add(Shape::convex_polygon(vec![pos2(x, base - 0.5), pos2(x + tw, base - 0.5), pos2(x + tw / 2.0, r.bottom())], look.paper, Stroke::NONE));
            }
            let band = s.printed(style);
            if band > 0.0 && r.bottom() > header.bottom() + band {
                let when = local(s.created).format("%m/%d/%Y   %-I:%M %p").to_string();
                print(p, &when, pos2(r.center().x, header.bottom() + band * 0.42), Align2::CENTER_CENTER, "consolas", 12.0 * k, &[], with_alpha(look.ink, 0.85), 0.0);
                let y = header.bottom() + band - 2.0 * k;
                p.extend(Shape::dashed_line(&[pos2(r.left() + 8.0 * k, y), pos2(r.right() - 8.0 * k, y)], Stroke::new(k, with_alpha(look.ink, 0.5)), 4.0 * k, 3.0 * k));
            }
        }
        Style::Chalk => chalk(p, look, s, &mut rng),
        Style::Blueprint => {
            p.rect_filled(r, 0.0, look.paper);
            let border = r.shrink(6.0 * k);
            p.rect_stroke(border, 0.0, Stroke::new(1.1 * k, white(0.7)), egui::StrokeKind::Middle);
            let block = vec2(96.0, 30.0) * k;
            if border.height() > 150.0 * k && border.width() > 160.0 * k {
                let b = Rect::from_min_size(border.right_bottom() - block, block);
                p.rect_filled(b, 0.0, look.paper);
                p.rect_stroke(b, 0.0, Stroke::new(0.9 * k, white(0.7)), egui::StrokeKind::Middle);
                p.hline(b.x_range(), b.center().y, Stroke::new(0.7 * k, white(0.5)));
                let dwg = format!("DWG {}", s.id.chars().take(7).collect::<String>().to_uppercase());
                let date = local(s.created).format("%d %b %Y").to_string().to_uppercase();
                let ink = with_alpha(look.ink, 0.85);
                let w = [(b"wght", 350.0)];
                print(p, &dwg, pos2(b.left() + 5.0 * k, b.top() + block.y * 0.25), Align2::LEFT_CENTER, "bahnschrift", 9.0 * k, &w, ink, 0.6 * k);
                print(p, &date, pos2(b.left() + 5.0 * k, b.top() + block.y * 0.75), Align2::LEFT_CENTER, "bahnschrift", 9.0 * k, &w, ink, 0.6 * k);
            }
        }
        Style::Terminal => {
            p.rect_filled(r, look.radius * k, look.paper);
            let rad = (look.radius * k).round() as u8;
            p.rect_filled(header, CornerRadius { nw: rad, ne: rad, sw: 0, se: 0 }, rgb(0x10_1a12));
            p.hline(r.x_range(), header.bottom(), Stroke::new(k, with_alpha(look.ink, 0.18)));
        }
        Style::Manila => {
            let back = mix(look.paper, Color32::BLACK, 0.07);
            let (tab, label_left) = manila_tab(r, s);
            p.add(Shape::convex_polygon(tab, back, Stroke::NONE));
            let body = Rect::from_min_max(pos2(r.left(), header.bottom() - 0.5), r.max);
            p.rect_filled(body, CornerRadius { nw: 2, ne: 0, sw: 2, se: 2 }, back);
            let front = Rect::from_min_max(pos2(r.left(), header.bottom() + 5.0 * k), r.max);
            if front.height() > 0.0 {
                p.rect_filled(front, look.radius * k, look.paper);
                p.hline(front.x_range(), front.top(), Stroke::new(k, white(0.45)));
                p.hline(front.x_range(), front.top() - k, Stroke::new(k, black(0.08)));
            }
            let label = Rect::from_min_max(pos2(label_left + 4.0 * k, r.top() + 6.0 * k), pos2(r.right() - 6.0 * k - s.controls, header.bottom() - 5.0 * k));
            if label.width() > 12.0 * k {
                p.rect_filled(label, 1.0, rgb(0xfb_f7ea));
                p.rect_stroke(label, 1.0, Stroke::new(0.7 * k, black(0.12)), egui::StrokeKind::Inside);
                if !s.title.is_empty() {
                    let clip = p.with_clip_rect(label.shrink(2.0 * k).intersect(p.clip_rect()));
                    print(&clip, s.title, pos2(label.left() + 5.0 * k, label.center().y), Align2::LEFT_CENTER, "courier", 12.0 * k, &[], look.ink, 0.0);
                }
            }
        }
        Style::Washi => {
            p.rect_filled(r, look.radius * k, look.paper);
        }
        Style::Napkin => napkin(p, look, s),
        Style::Phone => {
            p.rect_filled(r, look.radius * k, look.paper);
            let band = s.printed(style);
            let red = rgb(0xc2_3a3a);
            if band > 0.0 && r.bottom() > header.bottom() + band {
                let left = r.left() + 12.0 * k;
                let condensed = [(b"wght", 700.0), (b"wdth", 75.0)];
                print(p, "WHILE YOU WERE OUT", pos2(left, header.bottom() + 1.0 * k), Align2::LEFT_TOP, "bahnschrift", 13.0 * k, &condensed, red, 1.2 * k);
                let t = local(s.created);
                let fields = [("Date", t.format("%-m/%-d").to_string()), ("Time", t.format("%-I:%M %p").to_string())];
                let y = header.bottom() + band - 6.0 * k;
                let half = (r.width() - 24.0 * k) / 2.0;
                for (i, (label, value)) in fields.iter().enumerate() {
                    let x = left + half * i as f32;
                    let l = print(p, label, pos2(x, y), Align2::LEFT_BOTTOM, "bahnschrift", 10.0 * k, &[(b"wght", 500.0)], red, 0.0);
                    p.hline(l.right() + 3.0 * k..=x + half - 10.0 * k, y, Stroke::new(0.8 * k, with_alpha(red, 0.6)));
                    print(p, value, pos2(l.right() + 6.0 * k, y + 1.0 * k), Align2::LEFT_BOTTOM, "segoe-print", 12.0 * k, &[], look.ink, 0.0);
                }
            }
        }
        Style::Carbon => {
            p.rect_filled(r, look.radius * k, look.paper);
            let on_sheet = p.with_clip_rect(r.intersect(p.clip_rect()));
            for _ in 0..4 {
                let a = pos2(rng.range(r.left(), r.right()), rng.range(body_top, r.bottom()));
                let len = rng.range(40.0, 110.0) * k;
                on_sheet.line_segment([a, a + vec2(len, -len * 0.35)], Stroke::new(rng.range(6.0, 14.0) * k, with_alpha(look.ink, 0.03)));
            }
            if r.height() > 120.0 * k {
                let galley = p.ctx().fonts_mut(|f| {
                    f.layout_job(LayoutJob::simple_singleline("COPY".into(), FontId::new(22.0 * k, FontFamily::Name("bahnschrift".into())), with_alpha(look.ink, 0.13)))
                });
                let at = r.right_bottom() - vec2(galley.size().x + 14.0 * k, galley.size().y + 10.0 * k);
                p.add(Shape::Text(TextShape::new(at, galley, with_alpha(look.ink, 0.13)).with_angle(-0.2)));
            }
        }
        Style::Vellum => {
            p.rect_filled(r, look.radius * k, look.paper);
            let tape = rgba(0xec_e3c4, 0.92);
            tape_strip(p, pos2(r.left() + 7.0 * k, r.top() + 5.0 * k), -40f32.to_radians(), 18.0 * k, 6.5 * k, tape, None);
            tape_strip(p, pos2(r.right() - 7.0 * k, r.top() + 5.0 * k), 40f32.to_radians(), 18.0 * k, 6.5 * k, tape, None);
        }
        Style::Aero => aero(p, look, s, &mut rng),
    }
}

/// Lines under the text, given where row 0 starts and where in a row the text's baseline sits,
/// so the ruling scrolls with the text and the words sit on the lines at every text size.
pub fn rules(p: &Painter, style: Style, look: &Look, area: Rect, row0: f32, line: f32, baseline: f32, k: f32) {
    if line <= 1.0 || area.height() <= 0.0 {
        return;
    }
    let first = ((area.top() - row0) / line).floor().max(0.0) as i32;
    let horizontal = |color: Color32| {
        let mut n = first;
        loop {
            let y = row0 + n as f32 * line + baseline + 3.0 * k;
            if y > area.bottom() {
                break;
            }
            if y >= area.top() {
                p.hline(area.x_range(), y, Stroke::new(k, color));
            }
            n += 1;
        }
    };
    let grid = |minor: Color32, major: Color32, every: i32| {
        let cell = line / 2.0;
        let mut n = first * 2;
        loop {
            let y = row0 + n as f32 * cell;
            if y > area.bottom() {
                break;
            }
            if y >= area.top() {
                let c = if n.rem_euclid(every) == 0 { major } else { minor };
                p.hline(area.x_range(), y, Stroke::new(0.8 * k, c));
            }
            n += 1;
        }
        let mut i = 0;
        loop {
            let x = area.left() + i as f32 * cell;
            if x > area.right() {
                break;
            }
            let c = if i % every == 0 { major } else { minor };
            p.vline(x, area.y_range(), Stroke::new(0.8 * k, c));
            i += 1;
        }
    };
    match style {
        Style::Index | Style::Legal | Style::Phone | Style::Aero => {
            if let Some(c) = look.rule {
                horizontal(c);
            }
        }
        Style::Graph => grid(rgba(0x7f_b866, 0.32), rgba(0x5f_9a48, 0.62), 5),
        Style::Blueprint => grid(white(0.07), white(0.17), 4),
        _ => {}
    }
}

/// What lies over the text: tape, the tube's scanlines and vignette.
pub fn over(p: &Painter, style: Style, s: &Sheet) {
    let k = s.k;
    let r = s.paper;
    match style {
        Style::Washi => {
            let stripes = Some((white(0.38), 7.0 * k, 3.0 * k));
            // Centre, length and width keep the far corner of the tape inside the 14pt window margin.
            tape_strip(p, pos2(r.left() + 17.0 * k, r.top() + 17.0 * k), -45f32.to_radians(), 30.0 * k, 10.0 * k, rgba(0xee_9fb3, 0.74), stripes);
        }
        Style::Terminal => {
            let inner = r.shrink(3.0 * k);
            let core = r.shrink(26.0 * k);
            if core.is_positive() {
                let edge = black(0.55);
                let clear = black(0.0);
                let mut m = Mesh::default();
                for q in [inner.left_top(), inner.right_top(), inner.right_bottom(), inner.left_bottom()] {
                    m.colored_vertex(q, edge);
                }
                for q in [core.left_top(), core.right_top(), core.right_bottom(), core.left_bottom()] {
                    m.colored_vertex(q, clear);
                }
                for i in 0..4u32 {
                    let j = (i + 1) % 4;
                    m.add_triangle(i, j, 4 + j);
                    m.add_triangle(i, 4 + j, 4 + i);
                }
                p.add(Shape::mesh(m));
            }
            let mut y = r.top() + 2.0 * k;
            while y < r.bottom() - 2.0 * k {
                p.hline(inner.x_range(), y, Stroke::new(k, black(0.2)));
                y += 3.0 * k;
            }
        }
        _ => {}
    }
}

/// Extra copies of the text drawn under it: phosphor glow, chalk dust, carbon smudge, typewriter
/// ink spread, and the white halo text had on Vista glass.
pub fn glow_offsets(style: Style) -> &'static [Vec2] {
    const ROUND: [Vec2; 8] = [
        vec2(1.0, 0.0),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, -1.0),
        vec2(0.7, 0.7),
        vec2(-0.7, 0.7),
        vec2(0.7, -0.7),
        vec2(-0.7, -0.7),
    ];
    const CHALK: [Vec2; 2] = [vec2(0.6, 0.3), vec2(-0.4, -0.5)];
    const SMUDGE: [Vec2; 2] = [vec2(0.8, 0.5), vec2(1.4, 0.9)];
    const TYPE: [Vec2; 1] = [vec2(0.35, 0.0)];
    match style {
        Style::Terminal | Style::Aero => &ROUND,
        Style::Chalk => &CHALK,
        Style::Carbon => &SMUDGE,
        Style::Manila => &TYPE,
        _ => &[],
    }
}

/// Icon colour for the header controls; the legal pad's maroon binding needs pale ones.
pub fn header_ink(style: Style, look: &Look) -> Color32 {
    match style {
        Style::Legal => rgba(0xfb_f2a3, 0.9),
        _ => look.chrome,
    }
}

pub fn header_hover(style: Style, look: &Look) -> Color32 {
    match style {
        Style::Legal => white(0.14),
        _ => look.hover,
    }
}

/// The manila folder shows its title on the tab label instead of in the header.
pub fn prints_title(style: Style) -> bool {
    style == Style::Manila
}

// ---- the papers that take more than a few lines ----

fn kraft(p: &Painter, look: &Look, s: &Sheet, rng: &mut Rng) {
    let k = s.k;
    let r = s.paper;
    let outline = kraft_outline(r, k);
    let hole = kraft_hole(r, k);
    let hole_r = 3.6 * k;
    // The paper is meshed around the hole so the desktop really shows through it.
    let mut angles: Vec<f32> = (0..48).map(|i| std::f32::consts::TAU * i as f32 / 48.0).collect();
    angles.extend(outline.iter().map(|q| (q.y - hole.y).atan2(q.x - hole.x).rem_euclid(std::f32::consts::TAU)));
    angles.sort_by(f32::total_cmp);
    let ray = |a: f32| {
        let d = vec2(a.cos(), a.sin());
        let mut best = f32::INFINITY;
        for i in 0..outline.len() {
            let (e0, e1) = (outline[i], outline[(i + 1) % outline.len()]);
            let e = e1 - e0;
            let den = cross(d, e);
            if den.abs() < 1e-6 {
                continue;
            }
            let t = cross(e0 - hole, e) / den;
            let u = cross(e0 - hole, d) / den;
            if t > 0.0 && (-1e-4..=1.0 + 1e-4).contains(&u) {
                best = best.min(t);
            }
        }
        hole + d * best
    };
    let mut m = Mesh::default();
    for &a in &angles {
        m.colored_vertex(hole + vec2(a.cos(), a.sin()) * hole_r, look.paper);
        m.colored_vertex(ray(a), look.paper);
    }
    let n = angles.len() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        m.add_triangle(2 * i, 2 * i + 1, 2 * j + 1);
        m.add_triangle(2 * i, 2 * j + 1, 2 * j);
    }
    p.add(Shape::mesh(m));
    let count = (r.width() * r.height() / (230.0 * k * k)).min(600.0) as usize;
    for _ in 0..count {
        let a = pos2(rng.range(r.left() + 4.0 * k, r.right()), rng.range(r.top(), r.bottom()));
        if a.distance(hole) < 11.0 * k {
            continue;
        }
        let ang = rng.range(-0.45, 0.45);
        let len = rng.range(3.0, 10.0) * k;
        let c = if rng.f() < 0.5 { rgba(0xdd_bf8f, rng.range(0.25, 0.5)) } else { rgba(0x9c_7444, rng.range(0.2, 0.4)) };
        p.line_segment([a, a + vec2(ang.cos(), ang.sin()) * len], Stroke::new(0.7 * k, c));
    }
    // Reinforcement ring around the punched hole.
    p.circle_stroke(hole, hole_r + 2.3 * k, Stroke::new(4.6 * k, rgb(0xdc_bf92)));
    p.circle_stroke(hole, hole_r + 4.6 * k, Stroke::new(0.7 * k, rgba(0x7a_5a33, 0.45)));
    p.circle_stroke(hole, hole_r, Stroke::new(0.7 * k, rgba(0x5a_3d20, 0.6)));
}

fn chalk(p: &Painter, look: &Look, s: &Sheet, rng: &mut Rng) {
    let k = s.k;
    let r = s.paper;
    let wood = rgb(0x8b_5a2b);
    p.rect_filled(r, look.radius * k, wood);
    let frame = 6.0 * k;
    let slate = r.shrink(frame);
    // Grain runs along each side of the frame.
    for _ in 0..((r.width() + r.height()) / (9.0 * k)) as usize {
        let c = if rng.f() < 0.6 { rgba(0x5e_3a18, 0.45) } else { rgba(0xb0_7a44, 0.4) };
        let st = Stroke::new(0.6 * k, c);
        let t = rng.f();
        let off = rng.range(0.8 * k, frame - 0.8 * k);
        let len = rng.range(20.0, 70.0) * k;
        match rng.next() % 4 {
            0 => p.hline(r.left() + t * r.width()..=(r.left() + t * r.width() + len).min(r.right()), r.top() + off, st),
            1 => p.hline(r.left() + t * r.width()..=(r.left() + t * r.width() + len).min(r.right()), r.bottom() - off, st),
            2 => p.vline(r.left() + off, r.top() + t * r.height()..=(r.top() + t * r.height() + len).min(r.bottom()), st),
            _ => p.vline(r.right() - off, r.top() + t * r.height()..=(r.top() + t * r.height() + len).min(r.bottom()), st),
        };
    }
    if !slate.is_positive() {
        return;
    }
    p.rect_filled(slate, k, look.paper);
    // Smudges are circles centred anywhere on the slate; they'd spill over the frame unclipped.
    let on_slate = p.with_clip_rect(slate.intersect(p.clip_rect()));
    for _ in 0..5 {
        let c = pos2(rng.range(slate.left(), slate.right()), rng.range(slate.top(), slate.bottom()));
        on_slate.circle_filled(c, rng.range(20.0, 60.0) * k, white(0.018));
    }
    // An eraser's swipes, low on the board, then dust.
    for _ in 0..3 {
        let y = rng.range(slate.center().y, slate.bottom() - 8.0 * k);
        let x = rng.range(slate.left(), slate.center().x);
        let len = rng.range(50.0, 120.0) * k;
        on_slate.line_segment([pos2(x, y), pos2((x + len).min(slate.right()), y - rng.range(-6.0, 6.0) * k)], Stroke::new(rng.range(7.0, 12.0) * k, white(0.035)));
    }
    let dust = (slate.width() * slate.height() / (140.0 * k * k)).min(700.0) as usize;
    for _ in 0..dust {
        let t = rng.f().sqrt();
        let c = pos2(rng.range(slate.left(), slate.right()), slate.top() + t * slate.height());
        on_slate.circle_filled(c, rng.range(0.3, 1.0) * k, white(rng.range(0.04, 0.14)));
    }
    p.rect_stroke(slate, k, Stroke::new(1.2 * k, rgba(0x2a_1a0c, 0.6)), egui::StrokeKind::Outside);
}

fn napkin(p: &Painter, look: &Look, s: &Sheet) {
    let k = s.k;
    let r = s.paper;
    p.rect_filled(r, look.radius * k, look.paper);
    let c = r.center();
    p.rect_filled(Rect::from_min_max(c, r.max), 0.0, black(0.018));
    p.rect_filled(Rect::from_min_max(r.min, c), 0.0, white(0.35));
    for (a, b, off) in [(pos2(c.x, r.top()), pos2(c.x, r.bottom()), vec2(1.0, 0.0)), (pos2(r.left(), c.y), pos2(r.right(), c.y), vec2(0.0, 1.0))] {
        p.line_segment([a, b], Stroke::new(0.8 * k, black(0.07)));
        p.line_segment([a + off * k, b + off * k], Stroke::new(0.8 * k, white(0.8)));
    }
    // Embossed dots: a dark dot with a light one just above-left reads as raised.
    let ring = r.shrink(8.0 * k);
    let step = 5.0 * k;
    let dot = |q: Pos2| {
        p.circle_filled(q + vec2(0.45, 0.45) * k, 1.05 * k, black(0.09));
        p.circle_filled(q - vec2(0.35, 0.35) * k, 0.95 * k, white(0.95));
    };
    if ring.is_positive() && step > 0.5 {
        let mut x = ring.left();
        while x <= ring.right() {
            dot(pos2(x, ring.top()));
            dot(pos2(x, ring.bottom()));
            x += step;
        }
        let mut y = ring.top() + step;
        while y < ring.bottom() {
            dot(pos2(ring.left(), y));
            dot(pos2(ring.right(), y));
            y += step;
        }
    }
}

/// A strip of tape centred on `c`, `half_len` and `half_w` from its middle, with torn ends.
fn tape_strip(p: &Painter, c: Pos2, angle: f32, half_len: f32, half_w: f32, color: Color32, stripes: Option<(Color32, f32, f32)>) {
    let u = vec2(angle.cos(), angle.sin());
    let n = vec2(-u.y, u.x);
    let quad = |t0: f32, t1: f32| vec![c + u * t0 - n * half_w, c + u * t1 - n * half_w, c + u * t1 + n * half_w, c + u * t0 + n * half_w];
    p.add(Shape::convex_polygon(quad(-half_len, half_len), color, Stroke::NONE));
    // Torn ends: small teeth past each end.
    let teeth = 5;
    for end in [-1.0f32, 1.0] {
        for i in 0..teeth {
            let a = -half_w + 2.0 * half_w * i as f32 / teeth as f32;
            let b = a + 2.0 * half_w / teeth as f32;
            let base = c + u * (end * half_len);
            let tip = base + u * end * (half_w * 0.22) + n * ((a + b) / 2.0);
            p.add(Shape::convex_polygon(vec![base + n * a, base + n * b, tip], color, Stroke::NONE));
        }
    }
    if let Some((stripe, every, width)) = stripes {
        let mut t = -half_len + every / 2.0;
        while t + width < half_len {
            p.add(Shape::convex_polygon(quad(t, t + width), stripe, Stroke::NONE));
            t += every;
        }
    }
    let edge = Stroke::new(0.6, black(0.08));
    p.line_segment([c - u * half_len - n * half_w, c + u * half_len - n * half_w], edge);
    p.line_segment([c - u * half_len + n * half_w, c + u * half_len + n * half_w], edge);
}

// ---- Aero glass ----

fn aero(p: &Painter, look: &Look, s: &Sheet, rng: &mut Rng) {
    let k = s.k;
    let r = s.paper;
    let outline = rounded(r, look.radius * k);
    let cut = Cut { p, clip: outline.clone() };
    let tint = look.paper;
    let top = mix(tint, Color32::WHITE, 0.55);
    let (y0, h) = (r.top(), r.height().max(1.0));
    // Glass: pale at the top, the tint's full colour at the bottom, the desktop faintly behind.
    fan(p, &outline, |q| mix(with_alpha(top, 0.8), with_alpha(tint, 0.9), ((q.y - y0) / h).clamp(0.0, 1.0)));

    match s.tint.unwrap_or("aqua") {
        "lime" => citrus(&cut, r.right_bottom() - vec2(4.0, 4.0) * k, 50.0 * k, rgb(0x4f_9e1c), rgb(0xf2_fbd9), rgb(0xa5_d84a), 0.0),
        "orange" => citrus(&cut, r.left_top() + vec2(6.0, 8.0) * k, 48.0 * k, rgb(0xf0_8a12), rgb(0xff_f3d6), rgb(0xff_b13b), 0.3),
        "grape" => grapes(p, r.left_top() + vec2(14.0, 10.0) * k, k),
        "leaf" => leaf(&cut, r.left_bottom() + vec2(-2.0, 4.0) * k, -0.95, 92.0 * k, 22.0 * k),
        "sky" => horizon(&cut, r, k, rng),
        _ => wave(&cut, r, k),
    }

    // The gloss: a curved sheen across the top, brightest at the edge, with a bright rim.
    // The sheen's lower edge falls from the right to the left, sized by the shorter side so a
    // wide, rolled-up note gets the same sweep as a square one.
    let depth = h.min(r.width());
    let curve = |t: f32| y0 + depth * (0.48 - 0.34 * t.powf(0.7));
    let steps = 24;
    for i in 0..steps {
        let (t0, t1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
        let (x0, x1) = (r.left() + t0 * r.width(), r.left() + t1 * r.width());
        let strip = [pos2(x0, y0), pos2(x1, y0), pos2(x1, curve(t1)), pos2(x0, curve(t0))];
        cut.grad(&strip, |q| {
            let t = ((q.x - r.left()) / r.width()).clamp(0.0, 1.0);
            let f = ((q.y - y0) / (curve(t) - y0).max(1.0)).clamp(0.0, 1.0);
            white(0.34 - 0.27 * f)
        });
    }
    let arc: Vec<Pos2> = (0..=steps).map(|i| i as f32 / steps as f32).map(|t| pos2(r.left() + t * r.width(), curve(t))).collect();
    p.line(arc.into_iter().filter(|q| q.y > y0 + 2.0 * k).collect(), Stroke::new(1.2 * k, white(0.45)));

    bubbles(p, rng, Rect::from_min_max(pos2(r.right() - 42.0 * k, r.top() + s.header + 4.0 * k), pos2(r.right() - 8.0 * k, r.top() + s.header + 46.0 * k)), 4, tint, k, r);
    bubbles(p, rng, Rect::from_min_max(pos2(r.right() - 30.0 * k, r.bottom() - 46.0 * k), pos2(r.right() - 8.0 * k, r.bottom() - 10.0 * k)), 3, tint, k, r);

    let mut ring = outline.clone();
    ring.push(outline[0]);
    p.line(ring.clone(), Stroke::new(1.0 * k, with_alpha(mix(tint, Color32::BLACK, 0.35), 0.55)));
    let inner = rounded(r.shrink(1.2 * k), (look.radius - 1.2) * k);
    let mut inner_ring = inner.clone();
    inner_ring.push(inner[0]);
    p.line(inner_ring, Stroke::new(1.4 * k, white(0.7)));
}

fn bubbles(p: &Painter, rng: &mut Rng, area: Rect, n: usize, tint: Color32, k: f32, paper: Rect) {
    if !area.is_positive() || area.top() < paper.top() || area.bottom() > paper.bottom() {
        return;
    }
    for _ in 0..n {
        let rad = rng.range(2.4, 6.5) * k;
        let c = pos2(rng.range(area.left() + rad, area.right() - rad), rng.range(area.top() + rad, area.bottom() - rad));
        p.circle_filled(c, rad, with_alpha(mix(tint, Color32::WHITE, 0.6), 0.3));
        p.circle_stroke(c, rad, Stroke::new(0.8 * k, white(0.75)));
        // Dark crescent at the lower right, highlight at the upper left: a drop of water.
        let crescent: Vec<Pos2> = (0..=8).map(|i| (20.0 + 70.0 * i as f32 / 8.0).to_radians()).map(|a| c + vec2(a.cos(), a.sin()) * (rad * 0.78)).collect();
        p.line(crescent, Stroke::new(0.9 * k, with_alpha(mix(tint, Color32::BLACK, 0.45), 0.4)));
        p.circle_filled(c - vec2(0.38, 0.38) * rad, rad * 0.3, white(0.95));
    }
}

/// A citrus slice: rind, pith, segments, cut by the glass edge.
fn citrus(cut: &Cut, c: Pos2, rad: f32, rind: Color32, pith: Color32, flesh: Color32, turn: f32) {
    cut.disk(c, rad, rind);
    cut.disk(c, rad - 3.5 * rad / 48.0, mix(rind, Color32::WHITE, 0.25));
    cut.disk(c, rad - 6.0 * rad / 48.0, pith);
    let segs = 10;
    let inner = rad * 0.1;
    let outer = rad * 0.8;
    for i in 0..segs {
        let a0 = turn + std::f32::consts::TAU * (i as f32 + 0.06) / segs as f32;
        let a1 = turn + std::f32::consts::TAU * (i as f32 + 0.94) / segs as f32;
        let mut wedge = vec![c + vec2(((a0 + a1) / 2.0).cos(), ((a0 + a1) / 2.0).sin()) * inner];
        for j in 0..=6 {
            let a = a0 + (a1 - a0) * j as f32 / 6.0;
            wedge.push(c + vec2(a.cos(), a.sin()) * outer);
        }
        let mid = (a0 + a1) / 2.0;
        cut.grad(&wedge, |q| mix(mix(flesh, Color32::WHITE, 0.35), flesh, ((q - c).length() / outer).clamp(0.0, 1.0)));
        let gleam = c + vec2(mid.cos(), mid.sin()) * outer * 0.62;
        cut.disk(gleam, rad * 0.035, white(0.55));
    }
    cut.disk(c, inner * 0.9, pith);
}

fn grapes(p: &Painter, top_left: Pos2, k: f32) {
    let rad = 6.0 * k;
    // Leaf and stem first, then the fruit in rows of 3, 2, 1.
    let stem = top_left + vec2(19.0, 2.0) * k;
    let leaf_pts: Vec<Pos2> = lens(stem + vec2(4.0, -1.0) * k, 0.25, 16.0 * k, 6.0 * k);
    p.add(Shape::convex_polygon(leaf_pts, rgb(0x3f_9a2a), Stroke::NONE));
    p.line_segment([stem, stem + vec2(0.0, 8.0) * k], Stroke::new(1.6 * k, rgb(0x5a_4a20)));
    let rows: [&[f32]; 3] = [&[0.0, 1.0, 2.0], &[0.5, 1.5], &[1.0]];
    for (row, xs) in rows.iter().enumerate() {
        for &x in *xs {
            let c = top_left + vec2(x * 2.0 * rad * 0.92 + rad, 10.0 * k + row as f32 * rad * 1.65 + rad);
            p.circle_filled(c, rad, rgb(0x5b_33a8));
            p.circle_filled(c - vec2(0.15, 0.15) * rad, rad * 0.78, rgb(0x76_4cc8));
            p.circle_stroke(c, rad, Stroke::new(0.7 * k, rgba(0x2e_1766, 0.6)));
            p.circle_filled(c - vec2(0.38, 0.4) * rad, rad * 0.26, white(0.85));
        }
    }
}

/// A leaf: two arcs meeting at base and tip, which is a convex lens.
fn lens(base: Pos2, angle: f32, len: f32, half_w: f32) -> Vec<Pos2> {
    let u = vec2(angle.cos(), angle.sin());
    let n = vec2(-u.y, u.x);
    let mut pts = Vec::with_capacity(26);
    for i in 0..=12 {
        let t = i as f32 / 12.0;
        pts.push(base + u * (t * len) + n * (half_w * (std::f32::consts::PI * t).sin()));
    }
    for i in (1..12).rev() {
        let t = i as f32 / 12.0;
        pts.push(base + u * (t * len) - n * (half_w * (std::f32::consts::PI * t).sin()));
    }
    pts
}

fn leaf(cut: &Cut, base: Pos2, angle: f32, len: f32, half_w: f32) {
    let u = vec2(angle.cos(), angle.sin());
    let n = vec2(-u.y, u.x);
    let whole = lens(base, angle, len, half_w);
    cut.grad(&whole, |q| {
        let side = (q - base).dot(n);
        if side > 0.0 { rgb(0x3f_a52a) } else { rgb(0x7c_cf45) }
    });
    let rib: Vec<Pos2> = (0..=10).map(|i| base + u * (len * i as f32 / 10.0)).collect();
    for w in rib.windows(2) {
        cut.poly(&[w[0] - n * 0.6, w[1] - n * 0.6, w[1] + n * 0.6, w[0] + n * 0.6], white(0.45));
    }
    for i in 1..6 {
        let t = i as f32 / 6.5;
        let a = base + u * (len * t);
        for sgn in [-1.0f32, 1.0] {
            let b = a + (u * 0.55 + n * sgn) * (half_w * 0.75 * (std::f32::consts::PI * t).sin());
            let v = (b - a).normalized();
            let m = vec2(-v.y, v.x) * 0.45;
            cut.poly(&[a - m, b - m, b + m, a + m], white(0.3));
        }
    }
}

fn wave(cut: &Cut, r: Rect, k: f32) {
    let w = (130.0 * k).min(r.width() * 0.7);
    let h = (56.0 * k).min(r.height() * 0.4);
    let crest = |t: f32| r.bottom() - h * (t.powf(1.6) * 0.85 + 0.15 * (t * 9.0).sin().abs() * t);
    let steps = 26;
    let deep = rgb(0x1a_76c9);
    let light = rgb(0x6c_c8f5);
    for i in 0..steps {
        let (t0, t1) = (i as f32 / steps as f32, (i + 1) as f32 / steps as f32);
        let (x0, x1) = (r.right() - w + t0 * w, r.right() - w + t1 * w);
        let strip = [pos2(x0, crest(t0)), pos2(x1, crest(t1)), pos2(x1, r.bottom() + 2.0), pos2(x0, r.bottom() + 2.0)];
        cut.grad(&strip, |q| {
            let f = ((r.bottom() - q.y) / h).clamp(0.0, 1.0);
            with_alpha(mix(deep, light, f), 0.85)
        });
    }
    // Foam along the crest.
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let q = pos2(r.right() - w + t * w, crest(t));
        cut.disk(q, (1.0 + 1.6 * t) * k, white(0.75));
    }
}

fn horizon(cut: &Cut, r: Rect, k: f32, rng: &mut Rng) {
    let y = r.top() + r.height() * 0.76;
    let sea = [pos2(r.left(), y), pos2(r.right(), y), pos2(r.right(), r.bottom()), pos2(r.left(), r.bottom())];
    cut.grad(&sea, |q| {
        let f = ((q.y - y) / (r.bottom() - y).max(1.0)).clamp(0.0, 1.0);
        with_alpha(mix(rgb(0x2a_8fdc), rgb(0x0c_5aa6), f), 0.8)
    });
    cut.poly(&[pos2(r.left(), y - 0.6 * k), pos2(r.right(), y - 0.6 * k), pos2(r.right(), y + 0.6 * k), pos2(r.left(), y + 0.6 * k)], white(0.55));
    // Clouds sitting on the horizon, right of centre.
    for _ in 0..7 {
        let c = pos2(rng.range(r.center().x, r.right() - 10.0 * k), y - rng.range(2.0, 12.0) * k);
        cut.disk(c, rng.range(5.0, 11.0) * k, white(0.4));
    }
    // A four-point sparkle, as two thin diamonds.
    let c = r.left_top() + vec2(22.0, 20.0) * k;
    let (long, thin) = (13.0 * k, 2.4 * k);
    cut.poly(&[c + vec2(0.0, -long), c + vec2(thin, 0.0), c + vec2(0.0, long), c + vec2(-thin, 0.0)], white(0.95));
    cut.poly(&[c + vec2(-long, 0.0), c + vec2(0.0, -thin), c + vec2(long, 0.0), c + vec2(0.0, thin)], white(0.95));
    cut.disk(c, 4.0 * k, white(0.35));
}

/// A style's paper in miniature for the picker and the notes list: the real thing, scaled.
pub fn thumb(p: &Painter, style: Style, tint: Option<&str>, rect: Rect, seed: u64, created: i64) {
    let look = style.look(tint);
    let k = rect.width() / 200.0;
    let sheet = Sheet { paper: rect, header: 30.0 * k, k, seed, tint, created, id: "", title: "", controls: 0.0 };
    shadow(p, style, &look, &sheet);
    paper(p, style, &look, &sheet);
    let body = Rect::from_min_max(pos2(rect.left() + 4.0 * k, sheet.body_top(style)), pos2(rect.right() - 4.0 * k, rect.bottom() - style.bottom_edge() * k));
    let line = look.line * k;
    rules(p, style, &look, body, body.top() + 2.0 * k, line, line * 0.75, k);
    over(p, style, &sheet);
}
