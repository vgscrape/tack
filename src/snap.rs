//! `tack --snap <folder>`: renders all sixteen papers and the notes list (light and dark)
//! offscreen to PNGs, through the same `note::ui` and `hub::ui` the app draws with. No windows
//! show; WGL only needs a hidden one to hand out a context.
use std::path::Path;

use egui::{Color32, Rect, UiBuilder, Vec2, pos2, vec2};
use egui_winit::winit;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{WindowAttributes, WindowId};

use crate::gfx::{self, Gl};
use crate::hub::{self, Hub};
use crate::model::{DAY_MS, Note, Pic, Store};
use crate::note::{self, MARGIN};
use crate::styles::{self, Style};
use crate::{docx, fonts, pics, reminders, spell};

/// 2026-11-11 10:00 UTC, fixed so the snaps don't change from run to run.
const NOW: i64 = 1_794_391_200_000;
const COLS: usize = 4;
const PAPER: f32 = 260.0;

const SAMPLE: &str = "**Saturday market**
[x] Sourdough
[ ] Leeks, two bunches
[ ] *Ask about* the quince
• Pay back Sam £12
~~Return the crate~~
https://example.org/stalls";

fn notes() -> Vec<Note> {
    styles::ALL
        .iter()
        .enumerate()
        .map(|(i, &style)| {
            let mut n = Note::blank(NOW - (i as i64) * DAY_MS / 3, style, None);
            n.id = format!("snap-{:02}", i);
            n.text = SAMPLE.to_owned();
            n.w = PAPER;
            n.h = PAPER;
            n
        })
        .collect()
}

pub fn run(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let el = EventLoop::new()?;
    let mut snap = Snap { dir: dir.to_owned(), result: None };
    el.run_app(&mut snap)?;
    snap.result.unwrap_or_else(|| Err("the event loop ended before rendering".into()))
}

struct Snap {
    dir: std::path::PathBuf,
    result: Option<Result<(), Box<dyn std::error::Error>>>,
}

impl ApplicationHandler for Snap {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.result.is_some() {
            return;
        }
        let attrs = WindowAttributes::default().with_visible(false).with_inner_size(winit::dpi::PhysicalSize::new(1, 1));
        let (gl, _window) = Gl::new(el, attrs);
        self.result = Some(render_all(&gl, &self.dir));
        el.exit();
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
}

fn render_all(gl: &Gl, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let fonts = fonts::definitions()?;
    let checker = spell::Checker::new();
    let sp = checker.as_ref().map(|checker| note::Spell { checker, rev: 0 });
    let mut problems = Vec::new();

    let mut list = notes();
    let mut views: Vec<note::View> = list.iter().map(|_| note::View::default()).collect();
    // The first note is mid-edit, to show the caret's line with its markers and the format bar.
    views[0].focus = true;
    problems.extend(sheet(gl, &fonts, dir, &dir.join("papers.png"), &mut list, &mut views, sp)?);

    // Every Sticky colour, a hand-mixed one, and the picker open on its presets and its mixer.
    let tints: Vec<&str> = Style::Sticky.tints().iter().map(|t| t.id).chain(["#3d7f8c"]).collect();
    let mut list: Vec<Note> = tints
        .iter()
        .enumerate()
        .map(|(i, &tint)| {
            let mut n = Note::blank(NOW, Style::Sticky, Some(tint));
            n.id = format!("snap-tint-{i:02}");
            n.text = SAMPLE.to_owned();
            n.w = PAPER;
            n.h = PAPER;
            n
        })
        .collect();
    let mut views: Vec<note::View> = list.iter().map(|_| note::View::default()).collect();
    let mut open = list[8].clone();
    open.id = "snap-picker".into();
    let mut mixing = list[12].clone();
    mixing.id = "snap-mixer".into();
    list.extend([open, mixing]);
    let mut presets = note::View::default();
    presets.picker = true;
    views.push(presets);
    let mut mixer = note::View::default();
    mixer.mix_from(Color32::from_rgb(0x3d, 0x7f, 0x8c));
    views.push(mixer);
    problems.extend(sheet(gl, &fonts, dir, &dir.join("stickies.png"), &mut list, &mut views, sp)?);

    problems.extend(images(gl, &fonts, dir, sp)?);
    problems.extend(spelling(gl, &fonts, dir, sp)?);

    let mut store = Store { notes: notes(), ..Default::default() };
    store.notes[2].remind_at = reminders::presets(NOW).first().map(|p| p.at);
    store.notes[5].deleted_at = Some(NOW - DAY_MS);
    store.notes[7].text = "Call the landlord about the boiler".to_owned();
    for dark in [false, true] {
        let size = [420, 640];
        let facts = hub::Facts { store: &store, startup: true, problem: None, dark };
        let mut state = Hub::default();
        let rgba = gfx::render_offscreen(gl, &fonts, size, |ui| {
            hub::ui(ui, &mut state, &facts, NOW);
        });
        gfx::write_png(&dir.join(if dark { "list-dark.png" } else { "list-light.png" }), size, &rgba)?;
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("
").into()) }
}

/// Notes holding images: one over text, two stacked on a locked note, one tall enough to scroll
/// the text away, and one whose file has gone.
fn images(gl: &Gl, fonts: &egui::FontDefinitions, dir: &Path, spell: Option<note::Spell<'_>>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // Stored names are random, so clear the last run's.
    match std::fs::remove_dir_all(dir.join(pics::DIR)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let wide = pics::import_rgba(dir, 640, 400, landscape(640, 400), NOW)?;
    let tall = pics::import_rgba(dir, 300, 520, landscape(300, 520), NOW)?;
    let note = |i: usize, style: Style, text: &str, images: Vec<Pic>| {
        let mut n = Note::blank(NOW, style, None);
        n.id = format!("snap-img-{i}");
        n.text = text.to_owned();
        n.images = images;
        n.w = PAPER;
        n.h = PAPER;
        n
    };
    let mut list = vec![
        note(0, Style::Sticky, "**Ridge walk**
[ ] Check the tide table", vec![wide.clone()]),
        note(1, Style::Kraft, "Two views from the top", vec![wide.clone(), tall.clone()]),
        note(2, Style::Graph, "", vec![tall]),
        note(3, Style::Index, "Pasted last week", vec![Pic { file: "gone.png".into(), w: 400, h: 300 }]),
    ];
    list[1].locked = true;
    // The same images under every kind of markup, as a Word file to open and look at.
    let mut sample = list[0].clone();
    sample.text = SAMPLE.to_owned();
    sample.images.push(list[2].images[0].clone());
    docx::write(&dir.join("note.docx"), &sample, dir)?;
    let mut views: Vec<note::View> = list.iter().map(|_| note::View::default()).collect();
    sheet(gl, fonts, dir, &dir.join("images.png"), &mut list, &mut views, spell)
}

/// Four papers (light and dark) with typos, bold typos, a repeated word and a URL that stays clean.
fn spelling(gl: &Gl, fonts: &egui::FontDefinitions, dir: &Path, spell: Option<note::Spell<'_>>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    const TYPOS: &str = "**Grocrey list**
[ ] Fresh **tomatos**
[ ] Pick up the the bread
• Remembr *avacados*
https://exampel.org/tyop";
    let mut list: Vec<Note> = [
        (Style::Sticky, Some("yellow")),
        (Style::Sticky, Some("black")),
        (Style::Legal, None),
        (Style::Chalk, None),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (style, tint))| {
        let mut n = Note::blank(NOW, style, tint);
        n.id = format!("snap-spell-{i}");
        n.text = TYPOS.to_owned();
        n.w = PAPER;
        n.h = PAPER;
        n
    })
    .collect();
    let mut views: Vec<note::View> = list.iter().map(|_| note::View::default()).collect();
    sheet(gl, fonts, dir, &dir.join("spell.png"), &mut list, &mut views, spell)
}

/// A sky, a sun and two hills, so a misplaced or stretched image is easy to spot in the snap.
fn landscape(w: u32, h: u32) -> Vec<u8> {
    let (fw, fh) = (w as f32, h as f32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / fw, y as f32 / fh);
            let far = 0.55 + 0.08 * (u * 7.0).sin();
            let near = 0.72 + 0.06 * (u * 4.0 + 1.0).cos();
            let sun = ((u - 0.72) * fw).hypot((v - 0.28) * fh) < fw.min(fh) * 0.09;
            let c = if v > near {
                [70, 120, 60]
            } else if v > far {
                [120, 160, 95]
            } else if sun {
                [250, 215, 120]
            } else {
                [(150.0 + 70.0 * v) as u8, (190.0 + 40.0 * v) as u8, 235]
            };
            px.extend([c[0], c[1], c[2], 255]);
        }
    }
    px
}

/// Draws each note in its own window-sized cell, `COLS` across, writes the sheet to `path`, and
/// returns what `check_papers` finds wrong.
/// `data` stands in for the data folder, where notes find their images.
fn sheet(gl: &Gl, fonts: &egui::FontDefinitions, data: &Path, path: &Path, list: &mut [Note], views: &mut [note::View], spell: Option<note::Spell<'_>>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // One cell size fits all, from the largest paper (an open picker grows its note).
    let paper = list.iter().zip(views.iter()).map(|(n, v)| note::paper_size(n, v)).fold(Vec2::ZERO, Vec2::max);
    let cell = (paper.x.max(paper.y) + 2.0 * MARGIN).ceil();
    let rows = list.len().div_ceil(COLS);
    let size = [(cell * COLS as f32) as u32, (cell * rows as f32) as u32];
    let rgba = gfx::render_offscreen(gl, fonts, size, |ui| {
        for (i, (n, view)) in list.iter_mut().zip(views.iter_mut()).enumerate() {
            let at = pos2((i % COLS) as f32 * cell, (i / COLS) as f32 * cell);
            let rect = Rect::from_min_size(at, vec2(cell, cell));
            ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(i), |ui| note::ui(ui, n, view, NOW, data, spell));
        }
    });
    gfx::write_png(path, size, &rgba)?;
    Ok(check_papers(list, &rgba, size[0], cell as u32))
}

/// Each cell is one note window. Its centre must be paper, and its outermost pixel ring must be
/// clear: anything painted there would be cut off hard by the real window's edge.
fn check_papers(list: &[Note], rgba: &[u8], width: u32, cell: u32) -> Vec<String> {
    // The soft shadow may just reach the edge; a visible shape is far above this.
    const EDGE_ALPHA_MAX: u8 = 6;
    // Tracing paper and Aero glass are meant to be see-through, so "paper" means mostly opaque.
    const PAPER_ALPHA_MIN: u8 = 128;
    let alpha = |x: u32, y: u32| rgba[((y * width + x) * 4 + 3) as usize];
    let mut problems = Vec::new();
    for (i, n) in list.iter().enumerate() {
        let (x0, y0) = ((i % COLS) as u32 * cell, (i / COLS) as u32 * cell);
        let name = format!("{} {}", n.style.name(), n.tint.as_deref().unwrap_or(""));
        let middle = alpha(x0 + cell / 2, y0 + cell / 2);
        if middle < PAPER_ALPHA_MIN {
            problems.push(format!("{name}: the middle of the note has alpha {middle}, not paper"));
        }
        let mut ring = (0..cell).flat_map(|t| [(x0 + t, y0), (x0 + t, y0 + cell - 1), (x0, y0 + t), (x0 + cell - 1, y0 + t)]);
        if let Some((x, y)) = ring.find(|&(x, y)| alpha(x, y) > EDGE_ALPHA_MAX) {
            problems.push(format!("{name}: paints alpha {} at the window edge ({}, {})", alpha(x, y), x - x0, y - y0));
        }
    }
    problems
}
