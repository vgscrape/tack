//! The running app: one event loop for every note window and the notes list, plus the tray,
//! global hotkeys, reminders and saving. Notes are plain data in `store`; windows only show them.
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{FontDefinitions, Pos2, Vec2, pos2, vec2};
use egui_winit::winit;
use global_hotkey::hotkey::{Code, HotKey, Modifiers as HotMods};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::dpi::{LogicalPosition, Position};
use tray_icon::menu::{CheckMenuItem, ContextMenu as _, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::windows::WindowAttributesExtWindows as _;
use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use winit::window::{Icon, Theme, WindowAttributes, WindowId, WindowLevel};

use crate::geometry::{self, Rect};
use crate::gfx::{Gl, Gui};
use crate::hub::{self, Hub, HubAct};
use crate::markup::{self, Mark};
use crate::model::{self, Note, PAPER_MAX, PAPER_MIN, Store};
use crate::note::{self, Act, Cmd, Edge, MARGIN};
use crate::{docx, fonts, icon, pics, reminders, spell, win};

/// Saves come this long after the first unsaved change, so a burst of typing is one write.
const SAVE_AFTER: Duration = Duration::from_millis(600);
const SNAP_PX: f64 = 10.0;
const GAP_PX: f64 = 8.0;
const CASCADE_PX: f64 = 28.0;

pub enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Hotkey(GlobalHotKeyEvent),
    Wake,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn data_dir() -> PathBuf {
    // TACK_DATA points a test run at its own folder, away from the real notes.
    if let Some(d) = std::env::var_os("TACK_DATA") {
        return PathBuf::from(d);
    }
    PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA is set on Windows")).join("Tack")
}

struct NoteWin {
    id: String,
    gui: Gui,
    view: note::View,
    on_top: bool,
    hidden: bool,
    focus_on_show: bool,
}

struct HubWin {
    gui: Gui,
    hub: Hub,
}

enum Grab {
    Move { dx: i32, dy: i32, areas: Vec<Rect> },
    Resize { edge: Edge, from: (i32, i32), size: Vec2 },
}

struct Drag {
    id: String,
    grab: Grab,
}

struct HotKeys {
    _manager: GlobalHotKeyManager,
    new: u32,
    show: u32,
}

/// The misspelled word and suggestions offered by the last right-click menu, so menu item IDs
/// stay simple indices and work for words containing any characters.
struct MenuSpell {
    note_id: String,
    mistake: spell::Mistake,
    word: String,
    suggestions: Vec<String>,
}

pub struct App {
    dir: PathBuf,
    store: Store,
    fonts: FontDefinitions,
    fresh: bool,
    gl: Option<Gl>,
    _anchor: Option<winit::window::Window>,
    notes: Vec<NoteWin>,
    hub: Option<HubWin>,
    tray: Option<TrayIcon>,
    tray_startup: Option<CheckMenuItem>,
    tray_spell: Option<CheckMenuItem>,
    hotkeys: Option<HotKeys>,
    spell: Option<spell::Checker>,
    spell_rev: u64,
    menu_spell: Option<MenuSpell>,
    problem: Option<String>,
    save_at: Option<Instant>,
    save_error: Option<String>,
    drag: Option<Drag>,
    startup: bool,
    icon: Icon,
    /// TACK_TRACE=1 logs window events to stderr, with ms since start.
    trace: bool,
    started: Instant,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir = data_dir();
    let el = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = Mutex::new(el.create_proxy());
    let send = move |e: UserEvent| {
        // Fails only once the loop has exited, when there's nothing left to tell.
        let _ = proxy.lock().expect("the proxy lock").send_event(e);
    };
    let send = std::sync::Arc::new(send);
    let s = send.clone();
    if !win::claim(&dir, move || s(UserEvent::Wake))? {
        return Ok(());
    }
    let s = send.clone();
    TrayIconEvent::set_event_handler(Some(move |e| s(UserEvent::Tray(e))));
    let s = send.clone();
    MenuEvent::set_event_handler(Some(move |e| s(UserEvent::Menu(e))));
    let s = send.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e| s(UserEvent::Hotkey(e))));

    let now = now_ms();
    let loaded = model::load(&dir, now)?;
    // Images no note or backup uses: removed from a note, or on notes purged from the trash. Not
    // after a recovery, when the set-aside notes file may still need its images. A failed sweep
    // only leaves files behind, so it doesn't stop Tack opening.
    if loaded.recovered.is_none()
        && let Err(e) = pics::sweep(&dir, &loaded.store, now)
    {
        eprintln!("tack: couldn't clear unused images: {e}");
    }
    let mut app = App {
        dir,
        store: loaded.store,
        fonts: fonts::definitions()?,
        fresh: loaded.fresh,
        gl: None,
        _anchor: None,
        notes: Vec::new(),
        hub: None,
        tray: None,
        tray_startup: None,
        tray_spell: None,
        hotkeys: None,
        spell: None,
        spell_rev: 0,
        menu_spell: None,
        problem: None,
        save_at: None,
        save_error: None,
        drag: None,
        startup: win::startup_enabled(),
        icon: Icon::from_rgba(icon::rgba(32), 32, 32)?,
        trace: std::env::var_os("TACK_TRACE").is_some(),
        started: Instant::now(),
    };
    if let Some(r) = loaded.recovered {
        app.problem = Some(match r {
            model::Recovered::Backup(p) => format!("notes.json was unreadable; loaded {}", p.display()),
            model::Recovered::Nothing => "notes.json was unreadable and no backup loaded; it was set aside".to_owned(),
        });
    }
    el.run_app(&mut app)?;
    Ok(())
}

const WELCOME: &str = "**Tack**
[ ] Tick this box
[ ] Hover the top bar, then try the papers button
• Ctrl+Alt+N: a new note from anywhere
• Right-click: reminders, text size, lock
• Double-click the top bar to roll it up";

fn hwnd(w: &winit::window::Window) -> Option<isize> {
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

impl App {
    fn gl(&self) -> &Gl {
        self.gl.as_ref().expect("GL is set up in resumed")
    }

    fn note_index(&self, id: &str) -> Option<usize> {
        self.store.notes.iter().position(|n| n.id == id)
    }

    fn win_index(&self, id: &str) -> Option<usize> {
        self.notes.iter().position(|n| n.id == id)
    }

    fn dirty(&mut self) {
        self.save_at.get_or_insert(Instant::now() + SAVE_AFTER);
    }

    fn save(&mut self) {
        self.save_at = None;
        self.save_error = model::save(&self.dir, &self.store, now_ms()).err().map(|e| format!("Couldn't save notes: {e}"));
        if let Some(t) = &self.tray {
            let _ = t.set_tooltip(Some(self.save_error.as_deref().unwrap_or("Tack")));
        }
        self.redraw_hub();
    }

    fn redraw_hub(&self) {
        if let Some(h) = &self.hub {
            h.gui.window.request_redraw();
        }
    }

    /// Paper rect of an open note window, in physical pixels.
    fn paper_px(nw: &NoteWin) -> Rect {
        let s = nw.gui.window.scale_factor();
        let m = (f64::from(MARGIN) * s).round();
        let p = nw.gui.window.outer_position().unwrap_or_default();
        let z = nw.gui.window.inner_size();
        Rect::new(f64::from(p.x) + m, f64::from(p.y) + m, f64::from(z.width) - 2.0 * m, f64::from(z.height) - 2.0 * m)
    }

    fn scale_at(el: &ActiveEventLoop, x: f64, y: f64) -> f64 {
        el.available_monitors()
            .find(|m| {
                let (p, z) = (m.position(), m.size());
                x >= f64::from(p.x) && y >= f64::from(p.y) && x < f64::from(p.x) + f64::from(z.width) && y < f64::from(p.y) + f64::from(z.height)
            })
            .or_else(|| el.primary_monitor())
            .map_or(1.0, |m| m.scale_factor())
    }

    // ---- note windows ----

    fn show_note(&mut self, el: &ActiveEventLoop, id: &str, activate: bool, focus_editor: bool) {
        if let Some(i) = self.win_index(id) {
            let nw = &mut self.notes[i];
            if nw.hidden {
                nw.gui.window.set_visible(true);
                nw.hidden = false;
            }
            nw.view.focus |= focus_editor;
            raise(&nw.gui.window, nw.on_top);
            if activate {
                nw.gui.window.focus_window();
            }
            nw.gui.window.request_redraw();
            return;
        }
        let Some(k) = self.note_index(id) else { return };
        self.store.notes[k].open = true;
        let view = note::View::default();
        let paper = note::paper_size(&self.store.notes[k], &view);
        let areas = win::work_areas();
        let others: Vec<Rect> = self.notes.iter().filter(|n| !n.hidden).map(Self::paper_px).collect();
        let note = &mut self.store.notes[k];
        let placed = match (note.x, note.y) {
            (Some(x), Some(y)) => {
                let s = Self::scale_at(el, f64::from(x), f64::from(y));
                let r = Rect::new(f64::from(x), f64::from(y), f64::from(paper.x) * s, f64::from(paper.y) * s);
                areas.iter().any(|a| r.center_in(a)).then_some(r)
            }
            _ => None,
        };
        let rect = placed.unwrap_or_else(|| {
            let (cx, cy) = win::cursor();
            let s = Self::scale_at(el, f64::from(cx), f64::from(cy));
            let (w, h) = (f64::from(paper.x) * s, f64::from(paper.y) * s);
            let area = win::area_at(f64::from(cx), f64::from(cy));
            let step = CASCADE_PX * s;
            geometry::cascade((f64::from(cx) - w / 2.0 - step, f64::from(cy) - h / 2.0 - step), (w, h), &area, &others, step)
        });
        note.x = Some(rect.x.round() as i32);
        note.y = Some(rect.y.round() as i32);
        let s = Self::scale_at(el, rect.x, rect.y);
        let m = (f64::from(MARGIN) * s).round() as i32;
        let size = (paper + vec2(2.0 * MARGIN, 2.0 * MARGIN)) * s as f32;
        let attrs = WindowAttributes::default()
            .with_title(title_of(note))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(false)
            .with_active(activate)
            .with_inner_size(PhysicalSize::new(size.x.round() as u32, size.y.round() as u32))
            .with_position(PhysicalPosition::new(rect.x.round() as i32 - m, rect.y.round() as i32 - m))
            .with_window_level(if note.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal })
            .with_skip_taskbar(true)
            .with_window_icon(Some(self.icon.clone()));
        let on_top = note.on_top;
        let window = self.gl().window(el, attrs);
        let gui = Gui::new(el, self.gl(), window, &self.fonts);
        let mut nw = NoteWin { id: id.to_owned(), gui, view, on_top, hidden: false, focus_on_show: activate };
        nw.view.focus = focus_editor;
        self.notes.push(nw);
        self.dirty();
        // Windows sends no paint to a hidden window, and a window shows on its first paint.
        self.frame(el, self.notes.len() - 1);
    }

    fn close_note_window(&mut self, i: usize) {
        let mut nw = self.notes.remove(i);
        nw.gui.destroy(self.gl());
        if self.drag.as_ref().is_some_and(|d| d.id == nw.id) {
            self.drag = None;
        }
    }

    fn new_note(&mut self, el: &ActiveEventLoop, from: Option<&str>) {
        let now = now_ms();
        let src = from.and_then(|id| self.note_index(id));
        let (style, tint) = match src {
            Some(k) => (self.store.notes[k].style, self.store.notes[k].tint.clone()),
            None => (self.store.settings.default_style, self.store.settings.default_tint.clone()),
        };
        let mut n = Note::blank(now, style, tint.as_deref());
        // From a note: fan out from it. Otherwise show_note centres it on the cursor.
        if let Some(i) = from.and_then(|id| self.win_index(id)) {
            let at = Self::paper_px(&self.notes[i]);
            let s = self.notes[i].gui.window.scale_factor();
            let size = (f64::from(n.w) * s, f64::from(n.h) * s);
            let taken: Vec<Rect> = self.notes.iter().map(Self::paper_px).collect();
            let area = win::area_at(at.x + at.w / 2.0, at.y + at.h / 2.0);
            let r = geometry::cascade((at.x, at.y), size, &area, &taken, CASCADE_PX * s);
            n.x = Some(r.x.round() as i32);
            n.y = Some(r.y.round() as i32);
        }
        let id = n.id.clone();
        self.store.notes.push(n);
        self.show_note(el, &id, true, true);
        self.redraw_hub();
    }

    fn frame(&mut self, el: &ActiveEventLoop, i: usize) {
        let now = now_ms();
        let id = self.notes[i].id.clone();
        let Some(k) = self.note_index(&id) else {
            self.close_note_window(i);
            return;
        };
        let before = self.store.notes[k].clone();
        let gl = self.gl.as_ref().expect("GL is set up in resumed");
        let note = &mut self.store.notes[k];
        let nw = &mut self.notes[i];
        let dir = &self.dir;
        let spell = self.store.settings.spell_check.then_some(self.spell.as_ref()).flatten().map(|checker| note::Spell { checker, rev: self.spell_rev });
        let mut acts = Vec::new();
        // Extended, not assigned: when egui runs a second pass it has already taken the frame's
        // events, so a paste or a drop only shows up in the first.
        nw.gui.run(|ui| acts.extend(note::ui(ui, note, &mut nw.view, now, dir, spell)));
        let paper = note::paper_size(note, &nw.view);
        let t = nw.gui.ctx.input(|inp| inp.time);
        let reach = ((MARGIN - 2.0) / paper.y.max(paper.x / 2.0)).clamp(0.0, 1.0).asin();
        let angle = note::shake_angle(&nw.view, t, reach);
        nw.gui.paint(gl, Some((pos2(MARGIN + paper.x / 2.0, MARGIN), angle)));
        if nw.focus_on_show {
            nw.focus_on_show = false;
            nw.gui.window.focus_window();
        }

        let s = nw.gui.window.scale_factor() as f32;
        let want = ((paper + vec2(2.0 * MARGIN, 2.0 * MARGIN)) * s).round();
        let have = nw.gui.window.inner_size();
        if (want.x as u32, want.y as u32) != (have.width, have.height) {
            let _ = nw.gui.window.request_inner_size(PhysicalSize::new(want.x as u32, want.y as u32));
        }
        let top = note.on_top || nw.view.ringing;
        if top != nw.on_top {
            nw.on_top = top;
            nw.gui.window.set_window_level(if top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
        }
        let mut changed = *note != before;
        if note.text != before.text {
            note.updated_at = now;
            nw.gui.window.set_title(&title_of(note));
        }
        if note.style != before.style || note.tint != before.tint {
            note.updated_at = now;
            self.store.settings.default_style = note.style;
            self.store.settings.default_tint = note.tint.clone();
        }
        if note.deleted_at.is_some() && before.deleted_at.is_none() {
            note.deleted_at = Some(now);
            note.open = false;
        }
        let closing = !note.open;
        if closing && note.deleted_at.is_none() && note.is_empty() {
            // A blank note closed is nothing worth keeping.
            self.store.notes.remove(k);
            changed = true;
        }
        if changed {
            self.dirty();
            self.redraw_hub();
        }
        for act in acts {
            match act {
                Act::Drag => self.start_drag(&id, None),
                Act::Resize(edge) => self.start_drag(&id, Some(edge)),
                Act::New => self.new_note(el, Some(&id)),
                Act::List => self.open_hub(el),
                Act::Menu(at, mistake) if !closing => self.note_menu(&id, at, mistake),
                Act::Menu(_, _) => {}
                Act::PasteImage(img) => {
                    let [w, h] = img.size;
                    let rgba = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                    let got = pics::import_rgba(&self.dir, w as u32, h as u32, rgba, now).map_err(|e| e.to_string());
                    self.add_images(&id, vec![got]);
                }
                Act::DropFiles(paths) => {
                    let got = paths.iter().map(|p| pics::import_file(&self.dir, p, now).map_err(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy()))).collect();
                    self.add_images(&id, got);
                }
                Act::OpenImage(file) => {
                    if let Err(e) = win::open(&self.dir.join(pics::DIR).join(&file)) {
                        self.tell(&id, format!("Couldn't open the image: {e}"));
                    }
                }
            }
        }
        if closing && let Some(i) = self.win_index(&id) {
            self.close_note_window(i);
        }
    }

    /// Puts stored images on a note, after the ones it has. The first failure is shown on the note.
    fn add_images(&mut self, id: &str, got: Vec<Result<model::Pic, String>>) {
        let Some(k) = self.note_index(id) else { return };
        let (ok, failed): (Vec<_>, Vec<_>) = got.into_iter().partition(Result::is_ok);
        if !ok.is_empty() {
            let note = &mut self.store.notes[k];
            note.images.extend(ok.into_iter().flatten());
            note.updated_at = now_ms();
            self.dirty();
            self.redraw_hub();
        }
        if let Some(Err(e)) = failed.into_iter().next() {
            self.tell(id, format!("Couldn't add the image: {e}"));
        }
        if let Some(i) = self.win_index(id) {
            self.notes[i].gui.window.request_redraw();
        }
    }

    fn tell(&mut self, id: &str, text: String) {
        if let Some(i) = self.win_index(id) {
            let nw = &mut self.notes[i];
            nw.view.tell(&nw.gui.ctx, text);
            nw.gui.window.request_redraw();
        }
    }

    // ---- dragging and resizing ----

    fn start_drag(&mut self, id: &str, edge: Option<Edge>) {
        let Some(i) = self.win_index(id) else { return };
        let (cx, cy) = win::cursor();
        let grab = match edge {
            None => {
                let p = self.notes[i].gui.window.outer_position().unwrap_or_default();
                Grab::Move { dx: cx - p.x, dy: cy - p.y, areas: win::work_areas() }
            }
            Some(edge) => {
                let Some(k) = self.note_index(id) else { return };
                let n = &self.store.notes[k];
                Grab::Resize { edge, from: (cx, cy), size: vec2(n.w, n.h) }
            }
        };
        self.drag = Some(Drag { id: id.to_owned(), grab });
    }

    fn update_drag(&mut self) {
        let Some(drag) = &self.drag else { return };
        let (Some(i), Some(k)) = (self.win_index(&drag.id), self.note_index(&drag.id)) else {
            self.drag = None;
            return;
        };
        if !win::left_button_down() {
            self.drag = None;
            self.dirty();
            return;
        }
        let (cx, cy) = win::cursor();
        let window = &self.notes[i].gui.window;
        let s = window.scale_factor();
        match &drag.grab {
            Grab::Move { dx, dy, areas } => {
                let m = (f64::from(MARGIN) * s).round();
                let z = window.inner_size();
                let paper = Rect::new(f64::from(cx - dx) + m, f64::from(cy - dy) + m, f64::from(z.width) - 2.0 * m, f64::from(z.height) - 2.0 * m);
                let others: Vec<Rect> = self.notes.iter().filter(|o| o.id != drag.id && !o.hidden).map(Self::paper_px).collect();
                let (x, y) = geometry::snap(paper, &others, areas, SNAP_PX * s, GAP_PX * s);
                let (x, y) = (x.round() as i32, y.round() as i32);
                let note = &mut self.store.notes[k];
                if note.x != Some(x) || note.y != Some(y) {
                    window.set_outer_position(PhysicalPosition::new(x - m as i32, y - m as i32));
                    note.x = Some(x);
                    note.y = Some(y);
                }
            }
            Grab::Resize { edge, from, size } => {
                let (dx, dy) = (((cx - from.0) as f64 / s) as f32, ((cy - from.1) as f64 / s) as f32);
                let note = &mut self.store.notes[k];
                if matches!(edge, Edge::Right | Edge::Corner) {
                    note.w = (size.x + dx).clamp(PAPER_MIN[0], PAPER_MAX).round();
                }
                if matches!(edge, Edge::Bottom | Edge::Corner) {
                    note.h = (size.y + dy).clamp(PAPER_MIN[1], PAPER_MAX).round();
                }
                window.request_redraw();
            }
        }
    }

    // ---- the notes list ----

    fn open_hub(&mut self, el: &ActiveEventLoop) {
        if let Some(h) = &self.hub {
            h.gui.window.set_minimized(false);
            h.gui.window.focus_window();
            return;
        }
        let mut attrs = WindowAttributes::default()
            .with_title("Tack")
            .with_inner_size(LogicalSize::new(420.0, 640.0))
            .with_min_inner_size(LogicalSize::new(340.0, 420.0))
            .with_visible(false)
            .with_window_icon(Some(self.icon.clone()));
        if let Some([x, y, w, h]) = self.store.settings.hub {
            let r = Rect::new(f64::from(x), f64::from(y), f64::from(w), f64::from(h));
            if win::work_areas().iter().any(|a| r.center_in(a)) {
                attrs = attrs.with_position(PhysicalPosition::new(x, y)).with_inner_size(PhysicalSize::new(w as u32, h as u32));
            }
        }
        let window = self.gl().window(el, attrs);
        let gui = Gui::new(el, self.gl(), window, &self.fonts);
        self.hub = Some(HubWin { gui, hub: Hub::default() });
        // As with notes: it shows on its first paint, which a hidden window never gets asked for.
        self.hub_frame(el);
    }

    fn close_hub(&mut self) {
        let Some(mut h) = self.hub.take() else { return };
        if let Ok(p) = h.gui.window.outer_position() {
            let z = h.gui.window.inner_size();
            self.store.settings.hub = Some([p.x, p.y, z.width as i32, z.height as i32]);
            self.dirty();
        }
        h.gui.destroy(self.gl());
    }

    fn hub_frame(&mut self, el: &ActiveEventLoop) {
        let now = now_ms();
        let gl = self.gl.as_ref().expect("GL is set up in resumed");
        let Some(h) = self.hub.as_mut() else { return };
        let dark = h.gui.window.theme() == Some(Theme::Dark);
        let problem = self.save_error.as_deref().or(self.problem.as_deref());
        let facts = hub::Facts { store: &self.store, startup: self.startup, problem, dark };
        let mut acts = Vec::new();
        let state = &mut h.hub;
        h.gui.run(|ui| acts = hub::ui(ui, state, &facts, now));
        h.gui.paint(gl, None);
        for act in acts {
            self.hub_act(el, act, now);
        }
    }

    fn hub_act(&mut self, el: &ActiveEventLoop, act: HubAct, now: i64) {
        let status = |app: &mut App, s: String| {
            if let Some(h) = app.hub.as_mut() {
                h.hub.status = Some(s);
            }
        };
        match act {
            HubAct::New => self.new_note(el, None),
            HubAct::Open(id) => self.show_note(el, &id, true, true),
            HubAct::Trash(id) => {
                if let Some(k) = self.note_index(&id) {
                    self.store.notes[k].deleted_at = Some(now);
                    self.store.notes[k].open = false;
                }
                if let Some(i) = self.win_index(&id) {
                    self.close_note_window(i);
                }
            }
            HubAct::Restore(id) => {
                if let Some(k) = self.note_index(&id) {
                    self.store.notes[k].deleted_at = None;
                    self.show_note(el, &id, true, false);
                }
            }
            HubAct::Purge(id) => self.store.notes.retain(|n| n.id != id),
            HubAct::EmptyTrash => self.store.notes.retain(|n| n.deleted_at.is_none()),
            HubAct::Startup(on) => self.set_startup(on),
            HubAct::LineUp => self.line_up(),
            HubAct::Export => {
                let Some(path) = rfd::FileDialog::new().set_title("Export notes").set_file_name("Tack notes.md").add_filter("Markdown", &["md"]).save_file() else { return };
                let live: Vec<String> = self.store.notes.iter().filter(|n| n.deleted_at.is_none()).map(|n| markup::to_markdown(&n.text)).collect();
                let msg = match std::fs::write(&path, live.join("\n\n---\n\n")) {
                    Ok(()) => format!("Exported {} notes to {}", live.len(), path.display()),
                    Err(e) => format!("Couldn't export: {e}"),
                };
                status(self, msg);
            }
            HubAct::RestoreBackup => {
                let Some(path) = rfd::FileDialog::new().set_title("Restore notes from a backup").set_directory(self.dir.join("backups")).add_filter("Tack notes", &["json"]).pick_file()
                else {
                    return;
                };
                let msg = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| model::parse(&t, now).map_err(|e| e.to_string())) {
                    Ok(backup) => {
                        let (added, replaced) = model::merge(&mut self.store.notes, backup.notes);
                        let reopen: Vec<String> = added.iter().chain(&replaced).filter(|id| self.note_index(id).is_some_and(|k| self.store.notes[k].open && self.store.notes[k].deleted_at.is_none())).cloned().collect();
                        for id in reopen {
                            if let Some(i) = self.win_index(&id) {
                                self.notes[i].gui.window.request_redraw();
                            } else {
                                self.show_note(el, &id, false, false);
                            }
                        }
                        format!("Restored {} new and {} newer notes", added.len(), replaced.len())
                    }
                    Err(e) => format!("Couldn't read that backup: {e}"),
                };
                status(self, msg);
            }
        }
        self.dirty();
        self.redraw_hub();
    }

    fn set_startup(&mut self, on: bool) {
        match win::set_startup(on) {
            Ok(()) => self.startup = on,
            Err(e) => {
                if let Some(h) = self.hub.as_mut() {
                    h.hub.status = Some(format!("Couldn't change start-up: {e}"));
                }
            }
        }
        if let Some(c) = &self.tray_startup {
            c.set_checked(self.startup);
        }
        self.redraw_hub();
    }

    fn line_up(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        let (cx, cy) = win::cursor();
        let area = win::area_at(f64::from(cx), f64::from(cy));
        let s = self.notes[0].gui.window.scale_factor();
        let mut order: Vec<usize> = (0..self.notes.len()).collect();
        let updated = |i: &usize| self.note_index(&self.notes[*i].id).map_or(0, |k| self.store.notes[k].updated_at);
        order.sort_by_key(|i| std::cmp::Reverse(updated(i)));
        let sizes: Vec<(f64, f64)> = order.iter().map(|&i| Self::paper_px(&self.notes[i])).map(|r| (r.w, r.h)).collect();
        let spots = geometry::line_up(&sizes, &area, GAP_PX * s, 16.0 * s);
        let m = (f64::from(MARGIN) * s).round() as i32;
        for (&i, (x, y)) in order.iter().zip(spots) {
            let (x, y) = (x.round() as i32, y.round() as i32);
            self.notes[i].gui.window.set_outer_position(PhysicalPosition::new(x - m, y - m));
            if let Some(k) = self.note_index(&self.notes[i].id) {
                self.store.notes[k].x = Some(x);
                self.store.notes[k].y = Some(y);
            }
        }
        self.dirty();
    }

    // ---- tray, hotkeys, menus ----

    fn set_spell_check(&mut self, on: bool) {
        self.store.settings.spell_check = on;
        if let Some(c) = &self.tray_spell {
            c.set_checked(on);
        }
        for nw in &self.notes {
            nw.gui.window.request_redraw();
        }
        self.dirty();
    }

    fn build_tray(&mut self) {
        let menu = Menu::new();
        let startup = CheckMenuItem::with_id("tray:startup", "Start with Windows", true, self.startup, None);
        let spell = CheckMenuItem::with_id("tray:spell", "Spell check", self.spell.is_some(), self.store.settings.spell_check, None);
        let items: [&dyn IsMenuItem; 10] = [
            &MenuItem::with_id("tray:new", "New note\tCtrl+Alt+N", true, None),
            &MenuItem::with_id("tray:list", "Notes list", true, None),
            &MenuItem::with_id("tray:show", "Bring notes forward\tCtrl+Alt+S", true, None),
            &MenuItem::with_id("tray:hide", "Hide all notes", true, None),
            &MenuItem::with_id("tray:lineup", "Line up notes", true, None),
            &PredefinedMenuItem::separator(),
            &spell,
            &startup,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id("tray:quit", "Quit Tack", true, None),
        ];
        let built = menu.append_items(&items).map_err(|e| e.to_string()).and_then(|()| {
            let icon = tray_icon::Icon::from_rgba(icon::rgba(32), 32, 32).map_err(|e| e.to_string())?;
            TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("Tack").with_icon(icon).build().map_err(|e| e.to_string())
        });
        match built {
            Ok(t) => {
                self.tray = Some(t);
                self.tray_startup = Some(startup);
                self.tray_spell = Some(spell);
            }
            Err(e) => self.problem = Some(format!("No tray icon: {e}")),
        }
    }

    fn register_hotkeys(&mut self) {
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => m,
            Err(e) => {
                self.problem = Some(format!("No global shortcuts: {e}"));
                return;
            }
        };
        let mods = Some(HotMods::CONTROL | HotMods::ALT);
        let new = HotKey::new(mods, Code::KeyN);
        let show = HotKey::new(mods, Code::KeyS);
        let mut taken = Vec::new();
        for (key, name) in [(new, "Ctrl+Alt+N"), (show, "Ctrl+Alt+S")] {
            if manager.register(key).is_err() {
                taken.push(name);
            }
        }
        if !taken.is_empty() {
            self.problem = Some(format!("{} {} taken by another app", taken.join(" and "), if taken.len() == 1 { "is" } else { "are" }));
        }
        self.hotkeys = Some(HotKeys { _manager: manager, new: new.id(), show: show.id() });
    }

    /// Unhides every note and lifts them above other windows; with none open, opens the list.
    fn bring_forward(&mut self, el: &ActiveEventLoop) {
        if self.notes.is_empty() {
            self.open_hub(el);
            return;
        }
        for nw in &mut self.notes {
            if nw.hidden {
                nw.gui.window.set_visible(true);
                nw.hidden = false;
            }
            raise(&nw.gui.window, nw.on_top);
        }
        if let Some(last) = self.notes.last() {
            last.gui.window.focus_window();
        }
    }

    fn note_menu(&mut self, id: &str, at: Pos2, mistake: Option<spell::Mistake>) {
        let (Some(i), Some(k)) = (self.win_index(id), self.note_index(id)) else { return };
        self.menu_spell = None;
        let note = &self.store.notes[k];
        let now = now_ms();
        let cmd = |c: &str| format!("n|{id}|{c}");
        let item = |c: &str, label: &str, enabled: bool| MenuItem::with_id(cmd(c), label, enabled, None);
        let check = |c: &str, label: &str, on: bool| CheckMenuItem::with_id(cmd(c), label, true, on, None);
        let edit = !note.locked;
        let format = Submenu::with_id(cmd("format"), "Format", edit);
        let remind = Submenu::with_id(cmd("remind"), "Remind me", true);
        let size = Submenu::with_id(cmd("size"), format!("Text size ({:.0}%)", note.text_scale * 100.0), true);
        let mut result = (|| -> Result<(), tray_icon::menu::Error> {
            format.append_items(&[
                &item("bold", "Bold\tCtrl+B", true),
                &item("italic", "Italic\tCtrl+I", true),
                &item("underline", "Underline\tCtrl+U", true),
                &item("strike", "Strikethrough\tCtrl+T", true),
                &PredefinedMenuItem::separator(),
                &item("checklist", "Checklist\tCtrl+L", true),
                &item("bullets", "Bullets\tCtrl+Shift+L", true),
            ])?;
            for p in reminders::presets(now) {
                remind.append(&item(&format!("at:{}", p.at), &format!("{}\t{}", p.label, reminders::describe(p.at, now)), true))?;
            }
            remind.append_items(&[&PredefinedMenuItem::separator(), &item("pick", "Pick a time…", true)])?;
            if note.remind_at.is_some() {
                remind.append(&item("clear", "Clear reminder", true))?;
            }
            size.append_items(&[&item("larger", "Larger\tCtrl+=", true), &item("smaller", "Smaller\tCtrl+-", true), &item("reset", "Reset\tCtrl+0", true)])?;
            Ok(())
        })();
        let menu = Menu::new();
        if result.is_ok()
            && edit
            && self.store.settings.spell_check
            && let Some(m) = mistake
            && let Some(checker) = self.spell.as_ref()
        {
            let word = spell::slice_chars(&note.text, m.start, m.end).to_owned();
            if !word.is_empty() {
                result = (|| -> Result<(), tray_icon::menu::Error> {
                    let suggestions = if m.action == spell::Action::Delete {
                        menu.append(&item("spell:del", "Delete repeated word", true))?;
                        Vec::new()
                    } else {
                        let mut s = checker.suggest(&word, 6);
                        if let Some(rep) = &m.replacement
                            && !rep.is_empty()
                            && !s.iter().any(|x| x == rep)
                        {
                            s.insert(0, rep.clone());
                            s.truncate(6);
                        }
                        if s.is_empty() {
                            menu.append(&item("spell:none", "No spelling suggestions", false))?;
                        } else {
                            for (idx, sug) in s.iter().enumerate() {
                                menu.append(&item(&format!("spell:{idx}"), sug, true))?;
                            }
                        }
                        menu.append(&PredefinedMenuItem::separator())?;
                        menu.append(&item("spell:add", "Add to dictionary", true))?;
                        s
                    };
                    menu.append(&item("spell:ignore", "Ignore", true))?;
                    menu.append(&PredefinedMenuItem::separator())?;
                    self.menu_spell = Some(MenuSpell { note_id: id.to_owned(), mistake: m, word, suggestions });
                    Ok(())
                })();
            }
        }
        let spell_toggle = CheckMenuItem::with_id(cmd("spell"), "Spell check", self.spell.is_some(), self.store.settings.spell_check, None);
        if result.is_ok() {
            result = menu.append_items(&[
                &item("cut", "Cut\tCtrl+X", edit),
                &item("copy", "Copy\tCtrl+C", true),
                &item("paste", "Paste\tCtrl+V", edit),
                &PredefinedMenuItem::separator(),
                &format,
                &remind,
                &size,
                &PredefinedMenuItem::separator(),
                &check("top", "Keep on top", note.on_top),
                &check("fade", "Fade when idle", note.fade),
                &check("lock", "Lock", note.locked),
                &check("roll", "Roll up", note.rolled),
                &PredefinedMenuItem::separator(),
                &spell_toggle,
                &PredefinedMenuItem::separator(),
                &item("md", "Copy note as Markdown", true),
                &item("txt", "Copy note as plain text", true),
                &item("docx", "Save as Word document…", true),
                &PredefinedMenuItem::separator(),
                &item("list", "Notes list\tCtrl+H", true),
                &item("delete", "Delete note\tCtrl+D", true),
            ]);
        }
        if let Err(e) = result {
            self.problem = Some(format!("Couldn't build the note menu: {e}"));
            return;
        }
        let Some(h) = hwnd(&self.notes[i].gui.window) else { return };
        // Modal: Windows runs the menu's loop here, and the choice comes back as a MenuEvent.
        unsafe { menu.show_context_menu_for_hwnd(h, Some(Position::Logical(LogicalPosition::new(f64::from(at.x), f64::from(at.y))))) };
    }

    fn menu_event(&mut self, el: &ActiveEventLoop, id: &str) {
        let now = now_ms();
        if let Some(c) = id.strip_prefix("tray:") {
            match c {
                "new" => self.new_note(el, None),
                "list" => self.open_hub(el),
                "show" => self.bring_forward(el),
                "hide" => {
                    for nw in &mut self.notes {
                        nw.gui.window.set_visible(false);
                        nw.hidden = true;
                    }
                }
                "lineup" => self.line_up(),
                "spell" => self.set_spell_check(!self.store.settings.spell_check),
                "startup" => self.set_startup(!self.startup),
                "quit" => self.quit(el),
                _ => {}
            }
            return;
        }
        let mut parts = id.splitn(3, '|');
        let (Some("n"), Some(nid), Some(c)) = (parts.next(), parts.next(), parts.next()) else { return };
        let (Some(i), Some(k)) = (self.win_index(nid), self.note_index(nid)) else { return };
        let nid = nid.to_owned();
        if c == "spell" {
            self.set_spell_check(!self.store.settings.spell_check);
            return;
        }
        if let Some(sc) = c.strip_prefix("spell:") {
            let Some(ms) = self.menu_spell.take().filter(|ms| ms.note_id == nid) else { return };
            match sc {
                "add" | "ignore" => {
                    if let Some(checker) = &self.spell {
                        if sc == "add" {
                            checker.add(&ms.word);
                        } else {
                            checker.ignore(&ms.word);
                        }
                        self.spell_rev += 1;
                        for nw in &self.notes {
                            nw.gui.window.request_redraw();
                        }
                    }
                    return;
                }
                "del" => {
                    let note = &mut self.store.notes[k];
                    if !note.locked && spell::slice_chars(&note.text, ms.mistake.start, ms.mistake.end) == ms.word {
                        let (t, pos) = spell::delete_repeated(&note.text, ms.mistake.start, ms.mistake.end);
                        note.text = t;
                        note.updated_at = now;
                        self.notes[i].gui.window.set_title(&title_of(note));
                        self.notes[i].view.pending.push(Cmd::Cursor(pos));
                        self.notes[i].gui.window.request_redraw();
                        self.dirty();
                        self.redraw_hub();
                    }
                    return;
                }
                idx => {
                    if let Ok(idx) = idx.parse::<usize>()
                        && let Some(rep) = ms.suggestions.get(idx)
                    {
                        let note = &mut self.store.notes[k];
                        if !note.locked && spell::slice_chars(&note.text, ms.mistake.start, ms.mistake.end) == ms.word {
                            note.text = spell::replace_chars(&note.text, ms.mistake.start, ms.mistake.end, rep);
                            note.updated_at = now;
                            self.notes[i].gui.window.set_title(&title_of(note));
                            self.notes[i].view.pending.push(Cmd::Cursor(ms.mistake.start + rep.chars().count()));
                            self.notes[i].gui.window.request_redraw();
                            self.dirty();
                            self.redraw_hub();
                        }
                    }
                    return;
                }
            }
        }
        let note = &mut self.store.notes[k];
        let nw = &mut self.notes[i];
        let event = |nw: &mut NoteWin, e: egui::Event| nw.gui.state.egui_input_mut().events.push(e);
        match c {
            "cut" => event(nw, egui::Event::Cut),
            "copy" => event(nw, egui::Event::Copy),
            "paste" => {
                if let Some(t) = nw.gui.state.clipboard_text() {
                    event(nw, egui::Event::Paste(t));
                }
            }
            "bold" => nw.view.pending.push(Cmd::Wrap("**")),
            "italic" => nw.view.pending.push(Cmd::Wrap("*")),
            "underline" => nw.view.pending.push(Cmd::Wrap("__")),
            "strike" => nw.view.pending.push(Cmd::Wrap("~~")),
            "checklist" => nw.view.pending.push(Cmd::Lines(Mark::Check)),
            "bullets" => nw.view.pending.push(Cmd::Lines(Mark::Bullet)),
            "pick" => {
                let (date, time) = reminders::form_default(now);
                nw.view.form = Some(note::Form { date, time });
                nw.view.picker = false;
            }
            "clear" => note.remind_at = None,
            "larger" => note.text_scale = model::clamp_scale(note.text_scale + 0.1),
            "smaller" => note.text_scale = model::clamp_scale(note.text_scale - 0.1),
            "reset" => note.text_scale = 1.0,
            "top" => note.on_top = !note.on_top,
            "fade" => note.fade = !note.fade,
            "lock" => note.locked = !note.locked,
            "roll" => note.rolled = !note.rolled,
            "md" => nw.gui.ctx.copy_text(markup::to_markdown(&note.text)),
            "txt" => nw.gui.ctx.copy_text(markup::to_plain(&note.text)),
            "docx" => {
                let dialog = rfd::FileDialog::new().set_title("Save note as a Word document").set_file_name(docx::file_name(&title_of(note))).add_filter("Word document", &["docx"]);
                let Some(path) = dialog.set_parent(&nw.gui.window).save_file() else { return };
                let msg = match docx::write(&path, note, &self.dir) {
                    Ok(0) => format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()),
                    Ok(n) => format!("Saved, without {n} missing image{}", if n == 1 { "" } else { "s" }),
                    Err(e) => format!("Couldn't save: {e}"),
                };
                nw.view.tell(&nw.gui.ctx, msg);
            }
            "list" => {
                self.open_hub(el);
                return;
            }
            "delete" => {
                note.deleted_at = Some(now);
                note.open = false;
                self.close_note_window(i);
                self.dirty();
                self.redraw_hub();
                return;
            }
            other => {
                if let Some(at) = other.strip_prefix("at:").and_then(|t| t.parse::<i64>().ok()) {
                    note.remind_at = Some(at);
                }
            }
        }
        nw.gui.window.request_redraw();
        let _ = nid;
        self.dirty();
        self.redraw_hub();
    }

    fn ring(&mut self, el: &ActiveEventLoop, k: usize) {
        let id = self.store.notes[k].id.clone();
        self.store.notes[k].remind_at = None;
        self.store.notes[k].deleted_at = None;
        self.show_note(el, &id, false, false);
        if let Some(i) = self.win_index(&id) {
            let nw = &mut self.notes[i];
            nw.view.ringing = true;
            nw.view.shake_from = Some(nw.gui.ctx.input(|inp| inp.time));
            nw.gui.window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
            nw.gui.window.request_redraw();
        }
        win::beep();
        self.dirty();
        self.redraw_hub();
    }

    fn quit(&mut self, el: &ActiveEventLoop) {
        self.close_hub();
        while !self.notes.is_empty() {
            self.close_note_window(0);
        }
        self.save();
        el.exit();
    }
}

fn title_of(note: &Note) -> String {
    let t = markup::title(&note.text);
    if !t.is_empty() {
        return t;
    }
    note.images_label().unwrap_or_else(|| "Tack note".to_owned())
}

/// Lifts a window above others without leaving it always-on-top.
fn raise(window: &winit::window::Window, on_top: bool) {
    window.set_window_level(WindowLevel::AlwaysOnTop);
    if !on_top {
        window.set_window_level(WindowLevel::Normal);
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        let attrs = WindowAttributes::default()
            .with_title("Tack")
            .with_visible(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_inner_size(PhysicalSize::new(1, 1))
            .with_skip_taskbar(true);
        let (gl, anchor) = Gl::new(el, attrs);
        self.gl = Some(gl);
        self._anchor = Some(anchor);
        self.spell = spell::Checker::new();
        self.build_tray();
        self.register_hotkeys();
        if self.fresh {
            let mut welcome = Note::blank(now_ms(), self.store.settings.default_style, self.store.settings.default_tint.as_deref());
            welcome.text = WELCOME.to_owned();
            welcome.w = 300.0;
            welcome.h = 250.0;
            let area = win::work_areas().first().copied().unwrap_or(Rect::new(0.0, 0.0, 1280.0, 720.0));
            let s = Self::scale_at(el, area.x + 1.0, area.y + 1.0);
            welcome.x = Some((area.x + area.w - (300.0 + 48.0) * s).round() as i32);
            welcome.y = Some((area.y + 48.0 * s).round() as i32);
            self.store.notes.push(welcome);
            self.dirty();
        }
        let open: Vec<String> = self.store.notes.iter().filter(|n| n.open && n.deleted_at.is_none()).map(|n| n.id.clone()).collect();
        for id in open {
            self.show_note(el, &id, false, false);
        }
        if self.problem.is_some() {
            self.open_hub(el);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Wake => self.bring_forward(el),
            UserEvent::Menu(e) => self.menu_event(el, e.id().0.as_str()),
            UserEvent::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) => self.bring_forward(el),
            UserEvent::Tray(TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) => self.new_note(el, None),
            UserEvent::Tray(_) => {}
            UserEvent::Hotkey(e) if e.state() == HotKeyState::Pressed => {
                let Some(h) = &self.hotkeys else { return };
                if e.id() == h.new {
                    self.new_note(el, None);
                } else if e.id() == h.show {
                    self.bring_forward(el);
                }
            }
            UserEvent::Hotkey(_) => {}
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.trace && !matches!(event, WindowEvent::RedrawRequested) {
            eprintln!("{:>8} {id:?} {event:?}", self.started.elapsed().as_millis());
        }
        if self.hub.as_ref().is_some_and(|h| h.gui.window.id() == id) {
            match &event {
                WindowEvent::CloseRequested => {
                    self.close_hub();
                    return;
                }
                WindowEvent::RedrawRequested => {
                    self.hub_frame(el);
                    return;
                }
                WindowEvent::Resized(z) => {
                    let gl = self.gl.as_ref().expect("GL is set up in resumed");
                    if let Some(h) = self.hub.as_mut() {
                        h.gui.resize(gl, z.width, z.height);
                        h.gui.window.request_redraw();
                    }
                }
                _ => {}
            }
            if let Some(h) = self.hub.as_mut()
                && h.gui.on_event(&event)
            {
                h.gui.window.request_redraw();
            }
            return;
        }
        let Some(i) = self.notes.iter().position(|n| n.gui.window.id() == id) else { return };
        match &event {
            WindowEvent::RedrawRequested => {
                self.frame(el, i);
                return;
            }
            WindowEvent::CloseRequested => {
                let nid = self.notes[i].id.clone();
                if let Some(k) = self.note_index(&nid) {
                    self.store.notes[k].open = false;
                }
                self.notes[i].gui.window.request_redraw();
                return;
            }
            WindowEvent::Resized(z) => {
                let gl = self.gl.as_ref().expect("GL is set up in resumed");
                self.notes[i].gui.resize(gl, z.width, z.height);
                self.notes[i].gui.window.request_redraw();
            }
            WindowEvent::Moved(p) if self.drag.is_none() => {
                let s = self.notes[i].gui.window.scale_factor();
                let m = (f64::from(MARGIN) * s).round() as i32;
                let nid = self.notes[i].id.clone();
                if let Some(k) = self.note_index(&nid) {
                    self.store.notes[k].x = Some(p.x + m);
                    self.store.notes[k].y = Some(p.y + m);
                    self.dirty();
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, inner_size_writer } => {
                let nid = self.notes[i].id.clone();
                if let Some(k) = self.note_index(&nid) {
                    let paper = note::paper_size(&self.store.notes[k], &self.notes[i].view);
                    let z = (paper + vec2(2.0 * MARGIN, 2.0 * MARGIN)) * *scale_factor as f32;
                    let mut writer = inner_size_writer.clone();
                    let _ = writer.request_inner_size(PhysicalSize::new(z.x.round() as u32, z.y.round() as u32));
                }
            }
            WindowEvent::CursorMoved { .. } => self.update_drag(),
            WindowEvent::MouseInput { state: ElementState::Released, button: winit::event::MouseButton::Left, .. } if self.drag.is_some() => {
                self.update_drag();
                self.drag = None;
                self.dirty();
            }
            _ => {}
        }
        if self.notes[i].gui.on_event(&event) {
            self.notes[i].gui.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.update_drag();
        let now = now_ms();
        for k in reminders::due_now(&self.store.notes, now).into_iter().rev() {
            self.ring(el, k);
        }
        let at = Instant::now();
        if self.save_at.is_some_and(|t| t <= at) {
            self.save();
        }
        let mut next = self.save_at;
        let mut sooner = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        if let Some(due) = reminders::next_due(&self.store.notes) {
            sooner(at + Duration::from_millis((due - now).max(0) as u64));
        }
        let guis = self.notes.iter_mut().map(|n| &mut n.gui).chain(self.hub.as_mut().map(|h| &mut h.gui));
        for gui in guis {
            match gui.repaint_at {
                Some(t) if t <= at => {
                    gui.repaint_at = None;
                    gui.window.request_redraw();
                }
                Some(t) => sooner(t),
                None => {}
            }
        }
        if self.drag.is_some() {
            // The release can land outside every window; poll for it while a drag is live.
            sooner(at + Duration::from_millis(8));
        }
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if self.save_at.is_some() {
            self.save();
        }
    }
}
