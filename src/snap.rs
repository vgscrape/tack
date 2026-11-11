//! `tack --snap <folder>`: renders all sixteen papers and the notes list (light and dark)
//! offscreen to PNGs, through the same `note::ui` and `hub::ui` the app draws with. No windows
//! show; WGL only needs a hidden one to hand out a context.
use std::path::Path;

use egui::{Rect, UiBuilder, pos2, vec2};
use egui_winit::winit;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{WindowAttributes, WindowId};

use crate::gfx::{self, Gl};
use crate::hub::{self, Hub};
use crate::model::{DAY_MS, Note, Store};
use crate::note::{self, MARGIN};
use crate::styles;
use crate::{fonts, reminders};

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
    let mut list = notes();
    let cell = PAPER + 2.0 * MARGIN;
    let rows = list.len().div_ceil(COLS);
    let size = [(cell * COLS as f32) as u32, (cell * rows as f32) as u32];
    let mut views: Vec<note::View> = list.iter().map(|_| note::View::default()).collect();
    // The first note is mid-edit, to show the caret's line with its markers and the format bar.
    views[0].focus = true;
    let rgba = gfx::render_offscreen(gl, &fonts, size, |ui| {
        for (i, (n, view)) in list.iter_mut().zip(&mut views).enumerate() {
            let at = pos2((i % COLS) as f32 * cell, (i / COLS) as f32 * cell);
            let rect = Rect::from_min_size(at, vec2(cell, cell));
            ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(i), |ui| note::ui(ui, n, view, NOW));
        }
    });
    gfx::write_png(&dir.join("papers.png"), size, &rgba)?;
    let problems = check_papers(&list, &rgba, size[0], cell as u32);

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
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n").into()) }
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
        let name = n.style.name();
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
