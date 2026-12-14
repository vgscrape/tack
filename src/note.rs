//! One note's window contents: header and controls, the editor, checklist boxes, the format bar,
//! the style picker and the reminder form. It changes the note directly; the window shell diffs
//! the note after each frame, and `Act`s carry what only the shell can do (move and resize the
//! window, native menus, new windows).
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::ecolor::HsvaGamma;
use egui::{
    Align2, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Margin, Modifiers, Painter, PointerButton, Pos2, Rect, RichText, ScrollArea, Sense,
    Shape, Stroke, TextBuffer, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::markup::{self, Kind, Mark};
use crate::model::{self, Note, Pic};
use crate::paint::{self, Sheet};
use crate::{pics, reminders, spell};
use crate::styles::{self, Look, Style, with_alpha};

pub const HEADER: f32 = 30.0;
/// Room around the paper for its drawn shadow; transparent windows get none from Windows.
pub const MARGIN: f32 = 14.0;
const PAD: f32 = 12.0;
const BAR: f32 = 30.0;
const BUTTON: Vec2 = vec2(24.0, 24.0);
const CONTROLS: f32 = 5.0 * 24.0 + 8.0;
const GRIP: f32 = 6.0;
const FADE_TO: f32 = 0.45;
const FADE_S: f32 = 0.2;
pub const SHAKE_S: f64 = 0.42;
const NOTICE_S: f64 = 4.0;
/// Space above each image, so a stack of them reads as separate prints.
const IMAGE_GAP: f32 = 8.0;
/// The style picker needs a 4×4 grid of real papers and one row of tints; a smaller note grows
/// while it's open, and grows a row more for each further row of tints.
const PICKER_MIN: Vec2 = vec2(268.0, 262.0);
const TINT_ROW: f32 = 26.0;
const TINTS_PER_ROW: usize = 6;
const FORM_MIN: Vec2 = vec2(220.0, 190.0);

pub const TACK_LIGHT: Color32 = Color32::from_rgb(0xc8, 0x41, 0x2c);
pub const TACK_DARK: Color32 = Color32::from_rgb(0xef, 0x6a, 0x52);

#[derive(Default)]
pub struct View {
    pub picker: bool,
    pub form: Option<Form>,
    pub ringing: bool,
    /// egui time the reminder shake started.
    pub shake_from: Option<f64>,
    /// Editor commands from the native menu, applied on the next frame.
    pub pending: Vec<Cmd>,
    /// Put the caret in the editor next frame (a new note, or one opened from the list).
    pub focus: bool,
    hover_style: Option<Style>,
    last_cursor: Option<usize>,
    /// Mixing a custom paper colour: the grid of papers gives way to a colour field.
    mix: Option<Mix>,
    /// Image textures by file name; `None` when the file wouldn't load.
    textures: HashMap<String, Option<egui::TextureHandle>>,
    /// A short message across the bottom of the paper, until this egui time.
    notice: Option<(String, f64)>,
    /// Cached spell-check results so we only re-check when the note's text or dictionary changes.
    checked_text: String,
    checked_rev: u64,
    checked_on: bool,
    mistakes: Vec<spell::Mistake>,
}

/// Live spell-checker handle passed into `note::ui` when spell check is on.
#[derive(Clone, Copy)]
pub struct Spell<'a> {
    pub checker: &'a spell::Checker,
    /// Bumped whenever a word is added or ignored, so open notes re-check.
    pub rev: u64,
}

impl View {
    /// Shows `text` across the bottom of the note for a few seconds.
    pub fn tell(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        self.notice = Some((text.into(), ctx.input(|i| i.time) + NOTICE_S));
    }

    /// Opens the picker on the colour mixer, starting from `paper`.
    pub fn mix_from(&mut self, paper: Color32) {
        self.picker = true;
        self.mix = Some(Mix { hsv: HsvaGamma::from(paper), hex: styles::hex(paper) });
    }
}

/// The colour being mixed, kept as hue/saturation/value so the hue holds while the colour is
/// grey, plus the hex field's text while it's being typed in.
struct Mix {
    hsv: HsvaGamma,
    hex: String,
}

pub struct Form {
    pub date: String,
    pub time: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Wrap(&'static str),
    Lines(Mark),
    Tick,
    /// Move the caret to this char index (e.g. after a right-click spelling fix).
    Cursor(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Right,
    Bottom,
    Corner,
}

#[derive(Clone, Debug)]
pub enum Act {
    Drag,
    Resize(Edge),
    New,
    /// Open the note's menu at this point, in points from the window's top-left, with the
    /// misspelled word under the pointer if any.
    Menu(Pos2, Option<spell::Mistake>),
    List,
    /// An image pasted with Ctrl+V, to store and add.
    PasteImage(Arc<egui::ColorImage>),
    /// Image files dropped on the note, to store and add.
    DropFiles(Vec<PathBuf>),
    /// Open one of the note's image files in the default viewer.
    OpenImage(String),
}

pub fn rolled_height(style: Style) -> f32 {
    HEADER + style.bottom_edge() + if style == Style::Manila { 8.0 } else { 0.0 }
}

fn shows_rolled(note: &Note, view: &View) -> bool {
    note.rolled && !view.picker && view.form.is_none() && !view.ringing
}

/// The paper's size on screen, in points: the note's own, rolled up, or grown for the picker.
pub fn paper_size(note: &Note, view: &View) -> Vec2 {
    let mut s = vec2(note.w, if shows_rolled(note, view) { rolled_height(note.style) } else { note.h });
    if view.picker {
        let rows = note.style.tints().len().div_ceil(TINTS_PER_ROW).max(1);
        s = s.max(PICKER_MIN + vec2(0.0, (rows - 1) as f32 * TINT_ROW));
    }
    if view.form.is_some() {
        s = s.max(FORM_MIN);
    }
    s
}

pub fn tack_color(dark: bool) -> Color32 {
    if dark { TACK_DARK } else { TACK_LIGHT }
}

fn text_id(note: &Note) -> Id {
    Id::NULL.with(("tack-text", &note.id))
}

/// Draws the whole note into `ui.max_rect()`, which is the window: paper plus shadow margin.
/// `dir` is the data folder, where the note's images are.
pub fn ui(ui: &mut Ui, note: &mut Note, view: &mut View, now: i64, dir: &Path, spell: Option<Spell<'_>>) -> Vec<Act> {
    let mut acts = Vec::new();
    let ctx = ui.ctx().clone();
    let look = note.style.look(note.tint.as_deref());
    let paper_rect = Rect::from_min_size(ui.max_rect().min + vec2(MARGIN, MARGIN), paper_size(note, view));
    let tid = text_id(note);
    let id = tid.with("note");
    let focused = ctx.memory(|m| m.has_focus(tid));
    let hover = ui.rect_contains_pointer(paper_rect);
    let live = hover || focused || view.picker || view.form.is_some() || view.ringing;
    let opacity = ctx.animate_value_with_time(id.with("fade"), if note.fade && !live { FADE_TO } else { 1.0 }, FADE_S);
    ui.multiply_opacity(opacity);

    keys(ui, note, view, now, &mut acts);
    if !view.picker {
        view.mix = None;
    }
    let hovering = images_in(ui, note, view, &mut acts);
    let rolled = shows_rolled(note, view);
    let show_controls = hover || view.picker;
    let title = markup::title(&note.text);
    let seed = paint::seed_of(&note.id);
    let (nid, tint) = (note.id.clone(), note.tint.clone());
    let sheet = Sheet {
        paper: paper_rect,
        header: HEADER,
        k: 1.0,
        seed,
        tint: tint.as_deref(),
        created: note.created_at,
        id: &nid,
        title: &title,
        controls: if show_controls { CONTROLS } else { 0.0 },
    };
    let p = ui.painter().clone();
    paint::shadow(&p, note.style, &look, &sheet);
    paint::paper(&p, note.style, &look, &sheet);

    let header = Rect::from_min_size(paper_rect.min, vec2(paper_rect.width(), HEADER));
    let head = ui.interact(header, id.with("head"), Sense::click_and_drag());
    if head.drag_started_by(PointerButton::Primary) && !note.locked {
        acts.push(Act::Drag);
    }
    if head.double_clicked() {
        note.rolled = !note.rolled;
        view.picker = false;
        view.form = None;
    }

    let mut body = Rect::from_min_max(
        pos2(paper_rect.left() + look.inset_left, sheet.body_top(note.style)),
        pos2(paper_rect.right() - look.inset_right, paper_rect.bottom() - note.style.bottom_edge()),
    );
    let mut hit_mistake: Option<spell::Mistake> = None;
    if !rolled {
        if view.ringing {
            let banner = Rect::from_min_max(pos2(paper_rect.left(), body.bottom() - BAR), pos2(paper_rect.right(), body.bottom()));
            body.max.y = banner.top();
            ringing(ui, note, view, banner, now);
        }
        if view.picker {
            picker(ui, note, view, body, seed);
        } else if view.form.is_some() {
            form(ui, note, view, body, &look, now);
        } else {
            editor(ui, note, view, body, paper_rect, &look, dir, spell, &mut hit_mistake, &mut acts);
        }
    }

    paint::over(&p, note.style, &sheet);
    if !hovering.is_empty() {
        drop_target(&p, note, &hovering, paper_rect, &look);
    }
    if let Some((text, until)) = view.notice.clone() {
        let t = ctx.input(|i| i.time);
        if t < until {
            let bar = Rect::from_min_max(pos2(paper_rect.left(), paper_rect.bottom() - note.style.bottom_edge() - BAR), pos2(paper_rect.right(), paper_rect.bottom() - note.style.bottom_edge()));
            p.rect_filled(bar, 0.0, with_alpha(look.ink, 0.88));
            p.text(pos2(bar.left() + PAD, bar.center().y), Align2::LEFT_CENTER, text, FontId::new(12.0, FontFamily::Proportional), look.paper);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - t));
        } else {
            view.notice = None;
        }
    }
    header_left(&p, note, view, header, &look, rolled, show_controls, now);
    if show_controls {
        controls(ui, note, view, header, &mut acts);
    }
    grips(ui, note, paper_rect, rolled, hover, &look, id, &mut acts);

    if ui.input(|i| i.pointer.secondary_clicked())
        && let Some(at) = ui.input(|i| i.pointer.interact_pos())
        && paper_rect.contains(at)
    {
        acts.push(Act::Menu(at, hit_mistake));
    }
    if let Some(from) = view.shake_from {
        if ctx.input(|i| i.time) - from < SHAKE_S {
            ctx.request_repaint();
        } else {
            view.shake_from = None;
        }
    }
    acts
}

/// The swing angle of the reminder shake at egui time `t`: two 6° swings over 420ms, from a tack
/// at the top centre. `max` keeps the bottom corners inside the shadow margin.
pub fn shake_angle(view: &View, t: f64, max: f32) -> f32 {
    let Some(from) = view.shake_from else { return 0.0 };
    let f = ((t - from) / SHAKE_S) as f32;
    if !(0.0..1.0).contains(&f) {
        return 0.0;
    }
    let amp = 6f32.to_radians().min(max);
    amp * (f * std::f32::consts::TAU * 2.0).sin() * (1.0 - f)
}

fn keys(ui: &mut Ui, note: &mut Note, view: &mut View, now: i64, acts: &mut Vec<Act>) {
    let cmd = Modifiers::COMMAND;
    ui.input_mut(|i| {
        if i.consume_key(cmd, Key::N) {
            acts.push(Act::New);
        }
        if i.consume_key(cmd, Key::H) {
            acts.push(Act::List);
        }
        if i.consume_key(cmd, Key::W) {
            note.open = false;
        }
        if i.consume_key(cmd, Key::D) {
            note.deleted_at = Some(now);
            note.open = false;
        }
        let mut scale = note.text_scale;
        if i.consume_key(cmd, Key::Plus) || i.consume_key(cmd, Key::Equals) {
            scale += 0.1;
        }
        if i.consume_key(cmd, Key::Minus) {
            scale -= 0.1;
        }
        if i.consume_key(cmd, Key::Num0) {
            scale = 1.0;
        }
        let zoom = i.zoom_delta();
        if zoom != 1.0 {
            scale *= zoom;
        }
        note.text_scale = model::clamp_scale(scale);
        // Only while an overlay is open: otherwise Escape belongs to the editor (it drops focus).
        if (view.picker || view.form.is_some()) && i.consume_key(Modifiers::NONE, Key::Escape) {
            view.picker = false;
            view.form = None;
        }
    });
}

fn button(ui: &Ui, rect: Rect, id: Id, hover_fill: Color32) -> egui::Response {
    let r = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if r.hovered() {
        ui.painter().rect_filled(rect, 4.0, hover_fill);
    }
    r
}

fn controls(ui: &Ui, note: &mut Note, view: &mut View, header: Rect, acts: &mut Vec<Act>) {
    let look = note.style.look(note.tint.as_deref());
    let ink = paint::header_ink(note.style, &look);
    let fill = paint::header_hover(note.style, &look);
    let y = header.center().y;
    let base = text_id(note);
    let mut x = header.right() - 4.0 - BUTTON.x;
    let mut next = |ui: &Ui, icon: Icon, active: bool, tip: &str| {
        let rect = Rect::from_min_size(pos2(x, y - BUTTON.y / 2.0), BUTTON);
        x -= BUTTON.x;
        let r = button(ui, rect, base.with(("ctl", icon as u8)), fill).on_hover_text(tip);
        icons::draw(ui.painter(), icon, rect.center(), 16.0, ink, active);
        r.clicked()
    };
    if next(ui, Icon::Close, false, "Close (Ctrl+W)") {
        note.open = false;
    }
    if next(ui, Icon::Dots, false, "Menu") {
        acts.push(Act::Menu(pos2(header.right() - 4.0 - 2.0 * BUTTON.x, header.bottom()), None));
    }
    if next(ui, Icon::Pin, note.on_top, if note.on_top { "Stop keeping on top" } else { "Keep on top" }) {
        note.on_top = !note.on_top;
    }
    if next(ui, Icon::Papers, view.picker, "Paper") {
        view.picker = !view.picker;
        view.form = None;
    }
    if next(ui, Icon::Plus, false, "New note (Ctrl+N)") {
        acts.push(Act::New);
    }
}

#[allow(clippy::too_many_arguments)]
fn header_left(p: &Painter, note: &Note, view: &View, header: Rect, look: &Look, rolled: bool, show_controls: bool, now: i64) {
    let right = header.right() - if show_controls { CONTROLS } else { 6.0 };
    let mut x = header.left() + PAD + look.inset_left.min(18.0);
    let y = header.center().y;
    let ink = paint::header_ink(note.style, look);
    if note.locked {
        icons::draw(p, Icon::Lock, pos2(x + 7.0, y), 14.0, ink, false);
        x += 20.0;
    }
    let small = FontId::new(11.0, FontFamily::Proportional);
    if let Some(at) = note.remind_at {
        let dark = paint::is_dark(look);
        let color = if note.style == Style::Legal { ink } else { tack_color(dark) };
        icons::draw(p, Icon::Bell, pos2(x + 7.0, y), 14.0, color, false);
        x += 17.0;
        let label = reminders::describe(at, now);
        let g = p.layout_no_wrap(label, small.clone(), color);
        if x + g.size().x < right - 4.0 {
            x += g.size().x + 10.0;
            p.galley(pos2(x - g.size().x - 10.0, y - g.size().y / 2.0), g, color);
        }
    }
    let name = match (view.picker, view.hover_style) {
        (true, Some(s)) => Some(s.name().to_owned()),
        (true, None) => Some(note.style.name().to_owned()),
        _ if rolled && !paint::prints_title(note.style) => Some(markup::title(&note.text)),
        _ => None,
    };
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        let font = if view.picker { small } else { FontId::new(13.0, FontFamily::Name(look.face.into())) };
        let clip = p.with_clip_rect(Rect::from_x_y_ranges(x..=right - 4.0, header.y_range()).intersect(p.clip_rect()));
        clip.text(pos2(x, y), Align2::LEFT_CENTER, name, font, with_alpha(look.ink, if view.picker { 0.75 } else { 0.9 }));
    }
}

#[allow(clippy::too_many_arguments)]
fn grips(ui: &Ui, note: &Note, paper: Rect, rolled: bool, hover: bool, look: &Look, id: Id, acts: &mut Vec<Act>) {
    if note.locked {
        return;
    }
    let right = Rect::from_min_max(pos2(paper.right() - GRIP, paper.top() + HEADER), pos2(paper.right() + 3.0, paper.bottom() - 2.0 * GRIP));
    let edges = [
        (Edge::Right, if rolled { Rect::from_min_max(pos2(paper.right() - GRIP, paper.top()), pos2(paper.right() + 3.0, paper.bottom())) } else { right }, CursorIcon::ResizeHorizontal),
        (Edge::Bottom, Rect::from_min_max(pos2(paper.left(), paper.bottom() - GRIP), pos2(paper.right() - 2.0 * GRIP, paper.bottom() + 3.0)), CursorIcon::ResizeVertical),
        (Edge::Corner, Rect::from_min_max(paper.right_bottom() - vec2(14.0, 14.0), paper.right_bottom() + vec2(3.0, 3.0)), CursorIcon::ResizeNwSe),
    ];
    for (edge, rect, cursor) in edges {
        if rolled && edge != Edge::Right {
            continue;
        }
        let r = ui.interact(rect, id.with(("grip", edge as u8)), Sense::drag()).on_hover_cursor(cursor);
        if r.drag_started_by(PointerButton::Primary) {
            acts.push(Act::Resize(edge));
        }
    }
    if hover && !rolled {
        let c = paper.right_bottom() - vec2(4.0, 4.0 + note.style.bottom_edge());
        for i in 1..=3 {
            let d = i as f32 * 3.0;
            ui.painter().line_segment([c - vec2(d, 0.0), c - vec2(0.0, d)], Stroke::new(1.0, with_alpha(look.ink, 0.28)));
        }
    }
}

/// Where the text's baseline sits in a row, from a laid-out "x" in the note's own format.
fn baseline(ui: &Ui, look: &Look, scale: f32) -> f32 {
    let mut job = egui::text::LayoutJob::default();
    job.append("x", 0.0, markup::base_format(look, scale));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    g.rows.first().and_then(|r| r.row.glyphs.first().map(|gl| r.pos.y + gl.pos.y)).unwrap_or(look.line * scale * 0.75)
}

/// Wavy underline for misspelled words, scaled with the note's text size.
fn draw_wave(p: &Painter, x0: f32, x1: f32, y: f32, scale: f32, color: Color32) {
    if x1 - x0 < 2.0 {
        return;
    }
    let step = (2.2 * scale).max(2.0);
    let amp = (1.1 * scale).max(1.0);
    let mut pts = Vec::with_capacity(((x1 - x0) / step) as usize + 2);
    let mut x = x0;
    let mut sign = 1.0f32;
    pts.push(pos2(x, y + amp * sign));
    while x < x1 {
        let next = x + step;
        sign = -sign;
        if next <= x1 {
            pts.push(pos2(next, y + amp * sign));
        } else {
            let t = (x1 - x) / step;
            let prev = -sign;
            pts.push(pos2(x1, y + amp * (prev + (sign - prev) * t)));
        }
        x = next;
    }
    p.add(Shape::line(pts, Stroke::new((1.15 * scale).max(1.0), color)));
}

fn set_selection(ctx: &egui::Context, id: Id, a: usize, b: usize) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    st.store(ctx, id);
}

fn apply(text: &str, sel: (usize, usize), cmd: Cmd) -> Option<(String, (usize, usize))> {
    match cmd {
        Cmd::Wrap(m) => Some(markup::wrap(text, sel, m)),
        Cmd::Lines(mark) => Some(markup::toggle_lines(text, sel, mark)),
        Cmd::Tick => {
            let line = markup::line_at(text, sel.0);
            matches!(line.kind, Kind::Check(_)).then(|| (markup::toggle_check(text, line.start), sel))
        }
        Cmd::Cursor(at) => Some((text.to_owned(), (at, at))),
    }
}

#[allow(clippy::too_many_arguments)]
fn editor(
    ui: &mut Ui,
    note: &mut Note,
    view: &mut View,
    body: Rect,
    paper: Rect,
    look: &Look,
    dir: &Path,
    spell: Option<Spell<'_>>,
    hit_mistake: &mut Option<spell::Mistake>,
    acts: &mut Vec<Act>,
) {
    let ctx = ui.ctx().clone();
    let tid = text_id(note);
    let editable = !note.locked;
    let scale = note.text_scale;
    let focused = ctx.memory(|m| m.has_focus(tid));
    let sel = TextEditState::load(&ctx, tid).and_then(|s| s.cursor.char_range()).map(|r| (r.secondary.index.0, r.primary.index.0));
    let mut cmds = std::mem::take(&mut view.pending);
    let mut keep_focus = !cmds.is_empty();

    // The format bar sits at the bottom while typing. It reacts on press, before the editor
    // runs, because a click outside a TextEdit takes its focus away.
    let mut text_area = body;
    let bar = (focused && editable).then(|| {
        text_area.max.y -= BAR;
        Rect::from_min_max(pos2(paper.left(), body.bottom() - BAR), pos2(paper.right(), body.bottom()))
    });
    let mut bar_buttons = Vec::new();
    if let Some(bar) = bar {
        let items: [(&str, Cmd); 6] = [
            ("B", Cmd::Wrap("**")),
            ("I", Cmd::Wrap("*")),
            ("U", Cmd::Wrap("__")),
            ("S", Cmd::Wrap("~~")),
            ("check", Cmd::Lines(Mark::Check)),
            ("bullet", Cmd::Lines(Mark::Bullet)),
        ];
        let mut x = bar.left() + PAD - 6.0 + look.inset_left;
        for (label, cmd) in items {
            let rect = Rect::from_center_size(pos2(x + 13.0, bar.center().y), vec2(26.0, 24.0));
            x += 28.0;
            if rect.right() > bar.right() - 4.0 {
                break;
            }
            let r = ui.interact(rect, tid.with(("fmt", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                cmds.push(cmd);
                keep_focus = true;
            }
            bar_buttons.push((label, rect, r.hovered()));
        }
    }

    let mut set: Option<(usize, usize)> = None;
    if focused && editable {
        ui.input_mut(|i| {
            let c = Modifiers::COMMAND;
            for (key, m) in [(Key::B, "**"), (Key::I, "*"), (Key::U, "__"), (Key::T, "~~")] {
                if i.consume_key(c, key) {
                    cmds.push(Cmd::Wrap(m));
                }
            }
            if i.consume_key(c | Modifiers::SHIFT, Key::L) {
                cmds.push(Cmd::Lines(Mark::Bullet));
            } else if i.consume_key(c, Key::L) {
                cmds.push(Cmd::Lines(Mark::Check));
            }
            if i.consume_key(c, Key::Enter) {
                cmds.push(Cmd::Tick);
            }
            // Enter and Backspace are only taken when a list needs them; otherwise the
            // editor gets the key as usual.
            if let Some((a, _)) = sel.filter(|(a, b)| a == b)
                && i.modifiers.is_none()
            {
                let list_edit = if i.key_pressed(Key::Enter) {
                    markup::on_enter(&note.text, a).map(|e| (Key::Enter, e))
                } else if i.key_pressed(Key::Backspace) {
                    markup::on_backspace(&note.text, a).map(|e| (Key::Backspace, e))
                } else {
                    None
                };
                if let Some((key, (t, at))) = list_edit {
                    i.consume_key(Modifiers::NONE, key);
                    note.text = t;
                    set = Some((at, at));
                }
            }
        });
    }
    for cmd in cmds {
        if let Cmd::Cursor(at) = cmd {
            set = Some((at, at));
        } else if let Some(range) = set.or(sel)
            && let Some((t, s)) = apply(&note.text, range, cmd)
        {
            note.text = t;
            set = Some(s);
        }
    }
    if let Some((a, b)) = set {
        set_selection(&ctx, tid, a, b);
    }

    let wide = Rect::from_x_y_ranges(paper.x_range(), text_area.y_range());
    let mut child = ui.new_child(UiBuilder::new().max_rect(text_area).id_salt(tid.with("body")));
    child.set_clip_rect(text_area.intersect(ui.clip_rect()));
    {
        let v = child.visuals_mut();
        v.text_cursor.stroke = Stroke::new(2.0, look.ink);
        v.selection.bg_fill = look.selection;
        v.selection.stroke = Stroke::new(1.0, look.ink);
        v.extreme_bg_color = Color32::TRANSPARENT;
        v.widgets.inactive.fg_stroke.color = with_alpha(look.ink, 0.35);
        v.widgets.hovered.fg_stroke.color = with_alpha(look.ink, 0.5);
        v.widgets.active.fg_stroke.color = with_alpha(look.ink, 0.6);
    }
    let line = look.line * scale;
    let base = baseline(&child, look, scale);
    let style = note.style;
    let glow = look.glow.map(|g| Look { ink: g, chrome: g, ..*look });
    let snapshot = note.text.clone();
    // Markers show on the caret's line only, so the rest of the note reads as finished text.
    let reveal = sel.filter(|_| focused && editable).map(|(_, at)| snapshot.chars().take(at).filter(|&c| c == '\n').count());
    ScrollArea::vertical().id_salt(tid.with("scroll")).auto_shrink(false).show(&mut child, |ui| {
        let clip = ui.clip_rect();
        // Images take the top of the scroll; the text starts below them.
        let used = pictures_height(&note.images, ui.available_width(), ui.spacing().item_spacing.y);
        // The editor puts its galley at its top-left plus its margin, so the ruling and the glow
        // can be drawn first, underneath, from the same origin. The ruling goes down before the
        // images too, so a photo sits on the paper's lines rather than under them.
        let origin = ui.cursor().left_top() + vec2(PAD, 2.0 + used);
        let under = Painter::new(ui.ctx().clone(), ui.layer_id(), Rect::from_x_y_ranges(wide.x_range(), clip.y_range()));
        paint::rules(&under, style, look, under.clip_rect(), origin.y, line, base, 1.0);
        if let Some(file) = pictures(ui, &mut note.images, &mut view.textures, dir, look, editable, tid) {
            acts.push(Act::OpenImage(file));
        }
        if let Some(glow) = glow {
            let wrap = ui.available_width() - 2.0 * PAD;
            let g = ui.fonts_mut(|f| f.layout_job(markup::layout_job(&snapshot, &glow, scale, wrap, reveal)));
            for o in paint::glow_offsets(style) {
                ui.painter().add(Shape::galley(origin + *o * scale, g.clone(), glow.ink));
            }
        }
        let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, wrap: f32| ui.fonts_mut(|f| f.layout_job(markup::layout_job(buf.as_str(), look, scale, wrap, reveal)));
        let hint = RichText::new("Write it down…").font(FontId::new(look.size * scale, FontFamily::Name(look.face.into()))).color(with_alpha(look.ink, 0.38));
        let mut read_only: &str = &snapshot;
        let buffer: &mut dyn TextBuffer = if editable { &mut note.text } else { &mut read_only };
        let out = TextEdit::multiline(buffer)
            .id(tid)
            // The margin goes in the frame: given a custom frame, egui ignores `.margin()`.
            .frame(Frame::NONE.inner_margin(Margin { left: PAD as i8, right: PAD as i8, top: 2, bottom: 10 }))
            .desired_width(f32::INFINITY)
            // Fill what the images leave of the view, so a click anywhere below the text lands
            // in it. Measured from the content's top, not the scrolled view, or it would grow as
            // it scrolled.
            .min_size(vec2(0.0, (clip.height() - used).max(0.0)))
            .layouter(&mut layouter)
            .hint_text(hint)
            .show(ui);
        let galley_pos = out.galley_pos;
        debug_assert!((galley_pos - origin).length() < 0.5, "galley at {galley_pos:?}, ruling drawn from {origin:?}");

        // Spell check: refresh cache on text/dictionary change, draw wavy red underlines, and note
        // whether a right-click landed on a misspelled word.
        if editable && let Some(sp) = spell {
            if !view.checked_on || view.checked_text != note.text || view.checked_rev != sp.rev {
                view.mistakes = sp.checker.check(&note.text);
                view.checked_text = note.text.clone();
                view.checked_rev = sp.rev;
                view.checked_on = true;
            }
        } else if view.checked_on {
            view.mistakes.clear();
            view.checked_text.clear();
            view.checked_on = false;
        }
        if !view.mistakes.is_empty() {
            let typing_caret = out
                .cursor_range
                .filter(|r| focused && editable && r.primary == r.secondary)
                .map(|r| r.primary.index.0);
            let right_click = (editable && ui.input(|i| i.pointer.secondary_clicked()))
                .then(|| ui.input(|i| i.pointer.interact_pos()))
                .flatten()
                .filter(|p| text_area.contains(*p));
            let wave_color = with_alpha(tack_color(paint::is_dark(look)), 0.88);
            let p = ui.painter();
            let mut row_start = 0usize;
            for row in &out.galley.rows {
                let row_len = row.char_count_excluding_newline().0;
                let row_end = row_start + row_len;
                let top = galley_pos.y + row.min_y();
                let bottom = galley_pos.y + row.max_y();
                if bottom >= clip.top() && top <= clip.bottom() {
                    for m in &view.mistakes {
                        if m.end <= row_start || m.start >= row_end {
                            continue;
                        }
                        let lo = m.start.max(row_start) - row_start;
                        let hi = m.end.min(row_end) - row_start;
                        if lo >= hi {
                            continue;
                        }
                        let x0 = galley_pos.x + row.pos.x + row.x_offset(egui::text::CharIndex(lo));
                        let x1 = galley_pos.x + row.pos.x + row.x_offset(egui::text::CharIndex(hi));
                        let rect = Rect::from_min_max(pos2(x0, top), pos2(x1, bottom));
                        if right_click.is_some_and(|pt| rect.expand2(vec2(2.0, 1.0)).contains(pt)) {
                            *hit_mistake = Some(m.clone());
                        }
                        if !typing_caret.is_some_and(|c| c >= m.start && c <= m.end) {
                            let y = (top + base + (2.0 * scale).max(1.5)).min(bottom - 1.0);
                            draw_wave(p, x0, x1, y, scale, wave_color);
                        }
                    }
                }
                row_start += row.char_count_including_newline().0;
            }
        }

        // Checklist boxes, over the hidden "[ ] " prefixes. Added after the editor so they win the click.
        let size = (look.size * scale * 0.8).round();
        let text = note.text.clone();
        for l in markup::lines(&text) {
            let Kind::Check(done) = l.kind else { continue };
            let at = out.galley.pos_from_cursor(CCursor::new(l.start)).translate(galley_pos.to_vec2());
            // Centred on the x-height, so the box sits with the words rather than the row.
            let rect = Rect::from_center_size(pos2(at.left() + 1.0 + size / 2.0, at.top() + base - 0.34 * look.size * scale), vec2(size, size));
            if !clip.intersects(rect) {
                continue;
            }
            let r = ui.interact(rect.expand(3.0), tid.with(("check", l.start)), Sense::click());
            let r = if editable { r.on_hover_cursor(CursorIcon::PointingHand) } else { r };
            let p = ui.painter();
            if r.hovered() && editable {
                p.rect_filled(rect.expand(2.0), 3.0, look.hover);
            }
            p.rect_stroke(rect, 2.0 * scale, Stroke::new((1.3 * scale).max(1.0), with_alpha(look.ink, 0.78)), egui::StrokeKind::Inside);
            if done {
                p.rect_filled(rect, 2.0 * scale, with_alpha(look.ink, 0.1));
                icons::tick(p, rect.min, size, look.ink);
            }
            if r.clicked() && editable {
                note.text = markup::toggle_check(&note.text, l.start);
            }
        }

        // Ctrl+click opens a link.
        let command = ui.input(|i| i.modifiers.command);
        if command
            && let Some(pos) = out.response.hover_pos()
        {
            let c = out.galley.cursor_from_pos(pos - galley_pos);
            if markup::url_at(&text, c.index.0).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if out.response.clicked()
                    && let Some(url) = markup::url_at(&text, c.index.0)
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        }

        if let Some(range) = out.cursor_range
            && range.primary == range.secondary
            && editable
        {
            let c = range.primary.index.0;
            if out.response.changed()
                && let Some((t, at)) = markup::after_typing(&note.text, c)
            {
                note.text = t;
                set_selection(ui.ctx(), tid, at, at);
                ui.ctx().request_repaint();
            } else {
                let line = markup::line_at(&note.text, c);
                if matches!(line.kind, Kind::Check(_)) && c < line.start + markup::CHECK_CHARS {
                    let to = if view.last_cursor == Some(line.start + markup::CHECK_CHARS) && line.start > 0 { line.start - 1 } else { line.start + markup::CHECK_CHARS };
                    set_selection(ui.ctx(), tid, to, to);
                    ui.ctx().request_repaint();
                }
            }
            view.last_cursor = Some(c);
        }

        if view.focus {
            out.response.request_focus();
            let end = note.text.chars().count();
            set_selection(ui.ctx(), tid, end, end);
            view.focus = false;
        }
    });
    if keep_focus {
        ctx.memory_mut(|m| m.request_focus(tid));
    }

    if let Some(bar) = bar {
        let p = ui.painter();
        p.rect_filled(bar, 0.0, with_alpha(look.paper, 0.94));
        p.hline(bar.x_range(), bar.top(), Stroke::new(1.0, with_alpha(look.ink, 0.12)));
        let ink = look.chrome;
        for (label, rect, hovered) in bar_buttons {
            if hovered {
                p.rect_filled(rect, 4.0, look.hover);
            }
            let c = rect.center();
            let font = |fam: &str| FontId::new(14.0, FontFamily::Name(fam.into()));
            match label {
                "check" => icons::draw(p, Icon::Checklist, c, 16.0, ink, false),
                "bullet" => icons::draw(p, Icon::Bullets, c, 16.0, ink, false),
                _ => {
                    let mut fmt = egui::text::TextFormat { font_id: font("segoe-var"), color: ink, ..Default::default() };
                    match label {
                        "B" => fmt.coords = egui::epaint::text::VariationCoords::new([(b"wght", 750.0)]),
                        "I" => fmt.italics = true,
                        "U" => fmt.underline = Stroke::new(1.2, ink),
                        _ => fmt.strikethrough = Stroke::new(1.2, ink),
                    }
                    let mut job = egui::text::LayoutJob::default();
                    job.append(label, 0.0, fmt);
                    let g = p.ctx().fonts_mut(|f| f.layout_job(job));
                    p.galley(c - g.size() / 2.0, g, ink);
                }
            }
        }
    }
}

fn picker(ui: &mut Ui, note: &mut Note, view: &mut View, area: Rect, seed: u64) {
    let dark = ui.visuals().dark_mode;
    let desk = if dark { Color32::from_rgb(0x1d, 0x1e, 0x21) } else { Color32::from_rgb(0xf4, 0xf3, 0xef) };
    let ink = if dark { Color32::from_rgb(0xec, 0xeb, 0xe6) } else { Color32::from_rgb(0x1c, 0x1c, 0x1a) };
    let panel = area.shrink(6.0);
    let p = ui.painter();
    p.rect_filled(panel, 6.0, desk);
    let tints = note.style.tints();
    let inner = panel.shrink(8.0);
    let rows = tints.len().div_ceil(TINTS_PER_ROW);
    let grid = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - rows as f32 * TINT_ROW));
    view.hover_style = None;
    if view.mix.is_some() {
        mixer(ui, note, view, grid, ink, dark);
    } else {
        papers(ui, note, view, grid, seed, dark);
    }

    let slot = |i: usize| {
        let (col, row) = (i % TINTS_PER_ROW, i / TINTS_PER_ROW);
        pos2(inner.left() + 11.0 + col as f32 * 26.0, grid.bottom() + TINT_ROW / 2.0 + row as f32 * TINT_ROW)
    };
    let ring = |r: &egui::Response, chosen: bool, c: Pos2| {
        if chosen {
            ui.painter().circle_stroke(c, 11.0, Stroke::new(1.6, tack_color(dark)));
        } else if r.hovered() {
            ui.painter().circle_stroke(c, 11.0, Stroke::new(1.0, with_alpha(ink, 0.4)));
        }
    };
    for (i, t) in tints.iter().enumerate() {
        let c = slot(i);
        let r = ui.interact(Rect::from_center_size(c, vec2(22.0, 22.0)), text_id(note).with(("tint", i)), Sense::click()).on_hover_text(t.name);
        ui.painter().circle_filled(c, 8.5, t.paper);
        ui.painter().circle_stroke(c, 8.5, Stroke::new(1.0, with_alpha(ink, 0.2)));
        ring(&r, note.tint.as_deref() == Some(t.id), c);
        if r.clicked() {
            note.tint = Some(t.id.to_owned());
            view.picker = false;
        }
    }
    if note.style.mixes() {
        // Beside the presets, halfway down their rows: a hue wheel, filled with the custom colour
        // once there is one.
        let c = pos2(slot(TINTS_PER_ROW - 1).x + 34.0, grid.bottom() + rows as f32 * TINT_ROW / 2.0);
        let r = ui.interact(Rect::from_center_size(c, vec2(26.0, 26.0)), text_id(note).with("mix"), Sense::click()).on_hover_text("Any colour");
        let custom = note.tint.as_deref().and_then(styles::parse_hex);
        hue_wheel(ui.painter(), c, 10.0, 3.5);
        if let Some(col) = custom {
            ui.painter().circle_filled(c, 6.0, col);
        }
        ring(&r, custom.is_some() || view.mix.is_some(), c);
        let r = r.on_hover_cursor(CursorIcon::PointingHand);
        if r.clicked() {
            if view.mix.is_some() {
                view.mix = None;
            } else {
                view.mix_from(note.style.paper_of(note.tint.as_deref()).unwrap_or(Color32::WHITE));
            }
        }
    }
}

/// The sixteen papers, 4×4.
fn papers(ui: &Ui, note: &mut Note, view: &mut View, grid: Rect, seed: u64, dark: bool) {
    let p = ui.painter();
    let gap = 6.0;
    let cell = vec2((grid.width() - 3.0 * gap) / 4.0, (grid.height() - 3.0 * gap) / 4.0);
    for (i, style) in styles::ALL.into_iter().enumerate() {
        let (col, row) = ((i % 4) as f32, (i / 4) as f32);
        let rect = Rect::from_min_size(grid.min + vec2(col * (cell.x + gap), row * (cell.y + gap)), cell);
        let r = ui.interact(rect, text_id(note).with(("paper", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let tint = if style == note.style { note.tint.clone() } else { style.tint_for(None) };
        let lift = if r.hovered() { 1.5 } else { 0.0 };
        paint::thumb(p, style, tint.as_deref(), rect.shrink(3.0).translate(vec2(0.0, -lift)), seed, note.created_at);
        if style == note.style {
            p.rect_stroke(rect.expand(1.0), 4.0, Stroke::new(2.0, tack_color(dark)), egui::StrokeKind::Inside);
        }
        if r.hovered() {
            view.hover_style = Some(style);
        }
        if r.clicked() {
            note.set_style(style, tint.as_deref());
            if style.tints().is_empty() {
                view.picker = false;
            }
        }
    }
}

/// A ring of hues, for the "any colour" swatch.
fn hue_wheel(p: &Painter, c: Pos2, r: f32, width: f32) {
    const SEGMENTS: usize = 24;
    let mut mesh = egui::Mesh::default();
    for i in 0..=SEGMENTS {
        let t = i as f32 / SEGMENTS as f32;
        let (sin, cos) = (t * std::f32::consts::TAU).sin_cos();
        let col = Color32::from(HsvaGamma { h: t, s: 0.75, v: 1.0, a: 1.0 });
        mesh.colored_vertex(c + vec2(cos, sin) * r, col);
        mesh.colored_vertex(c + vec2(cos, sin) * (r - width), col);
        if i > 0 {
            let k = (2 * i) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(mesh);
}

/// Mixing a custom paper: saturation and brightness in a field, hue in a strip beside it, then
/// the paper as it will look with its pen, its hex code (typed or read), and Done.
fn mixer(ui: &mut Ui, note: &mut Note, view: &mut View, grid: Rect, ink: Color32, dark: bool) {
    let tid = text_id(note);
    let Some(mix) = view.mix.as_mut() else { return };
    const SIDE: f32 = 64.0;
    const STRIP: f32 = 16.0;
    const GAP: f32 = 8.0;
    let field = Rect::from_min_max(grid.min, pos2(grid.right() - SIDE - STRIP - 2.0 * GAP, grid.bottom()));
    let strip = Rect::from_min_size(pos2(field.right() + GAP, grid.top()), vec2(STRIP, grid.height()));
    let side = Rect::from_min_max(pos2(strip.right() + GAP, grid.top()), grid.max);
    let mut changed = false;

    // Saturation runs left to right and value bottom to top, in a mesh fine enough that the
    // vertex blending reads as smooth.
    const N: usize = 12;
    let mut mesh = egui::Mesh::default();
    for j in 0..=N {
        for i in 0..=N {
            let (s, v) = (i as f32 / N as f32, 1.0 - j as f32 / N as f32);
            let at = pos2(field.left() + s * field.width(), field.top() + (1.0 - v) * field.height());
            mesh.colored_vertex(at, Color32::from(HsvaGamma { s, v, a: 1.0, ..mix.hsv }));
            if i > 0 && j > 0 {
                let k = (j * (N + 1) + i) as u32;
                let w = (N + 1) as u32;
                mesh.add_triangle(k - w - 1, k - w, k);
                mesh.add_triangle(k - w - 1, k - 1, k);
            }
        }
    }
    let p = ui.painter().clone();
    p.add(mesh);
    p.rect_stroke(field, 2.0, Stroke::new(1.0, with_alpha(ink, 0.2)), egui::StrokeKind::Outside);
    let r = ui.interact(field, tid.with("mix-field"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
    if (r.dragged() || r.clicked())
        && let Some(at) = r.interact_pointer_pos()
    {
        mix.hsv.s = ((at.x - field.left()) / field.width()).clamp(0.0, 1.0);
        mix.hsv.v = 1.0 - ((at.y - field.top()) / field.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let dot = pos2(field.left() + mix.hsv.s * field.width(), field.top() + (1.0 - mix.hsv.v) * field.height());
    p.circle_stroke(dot, 5.0, Stroke::new(2.0, Color32::WHITE));
    p.circle_stroke(dot, 6.5, Stroke::new(1.0, Color32::from_black_alpha(140)));

    let mut mesh = egui::Mesh::default();
    for i in 0..=N * 2 {
        let t = i as f32 / (N * 2) as f32;
        let col = Color32::from(HsvaGamma { h: t, s: 1.0, v: 1.0, a: 1.0 });
        let y = strip.top() + t * strip.height();
        mesh.colored_vertex(pos2(strip.left(), y), col);
        mesh.colored_vertex(pos2(strip.right(), y), col);
        if i > 0 {
            let k = (2 * i) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(mesh);
    let r = ui.interact(strip.expand2(vec2(3.0, 0.0)), tid.with("mix-hue"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeVertical);
    if (r.dragged() || r.clicked())
        && let Some(at) = r.interact_pointer_pos()
    {
        mix.hsv.h = ((at.y - strip.top()) / strip.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let y = strip.top() + mix.hsv.h * strip.height();
    let notch = Rect::from_center_size(pos2(strip.center().x, y), vec2(STRIP + 4.0, 5.0));
    p.rect_stroke(notch, 2.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Middle);
    p.rect_stroke(notch.expand(1.5), 3.0, Stroke::new(1.0, Color32::from_black_alpha(140)), egui::StrokeKind::Middle);

    let colour = Color32::from(HsvaGamma { a: 1.0, ..mix.hsv });
    let swatch = Rect::from_min_size(side.min, vec2(side.width(), 48.0));
    p.rect_filled(swatch, 3.0, colour);
    p.rect_stroke(swatch, 3.0, Stroke::new(1.0, with_alpha(ink, 0.2)), egui::StrokeKind::Outside);
    p.text(swatch.center(), Align2::CENTER_CENTER, "Aa", FontId::new(18.0, FontFamily::Name("segoe-var".into())), styles::ink_on(colour));

    let hex_id = tid.with("mix-hex");
    let typing = ui.ctx().memory(|m| m.has_focus(hex_id));
    let field_rect = Rect::from_min_size(pos2(side.left(), swatch.bottom() + 8.0), vec2(side.width(), 24.0));
    p.rect_filled(field_rect, 3.0, if dark { Color32::from_rgb(0x27, 0x28, 0x2c) } else { Color32::WHITE });
    p.rect_stroke(field_rect, 3.0, Stroke::new(1.0, if typing { tack_color(dark) } else { with_alpha(ink, 0.2) }), egui::StrokeKind::Inside);
    let out = ui.put(
        field_rect,
        TextEdit::singleline(&mut mix.hex)
            .id(hex_id)
            .font(FontId::new(12.0, FontFamily::Name("consolas".into())))
            .text_color(ink)
            .char_limit(7)
            // The margin goes in the frame: given a custom frame, egui ignores `.margin()`.
            .frame(Frame::NONE.inner_margin(Margin::symmetric(5, 4))),
    );
    if out.changed() {
        let typed = mix.hex.trim();
        let typed = if typed.starts_with('#') { typed.to_owned() } else { format!("#{typed}") };
        if let Some(c) = styles::parse_hex(&typed) {
            mix.hsv = HsvaGamma::from(c);
            note.tint = Some(styles::hex(c));
        }
    }
    if changed {
        let c = Color32::from(HsvaGamma { a: 1.0, ..mix.hsv });
        note.tint = Some(styles::hex(c));
        mix.hex = styles::hex(c);
    } else if !typing && !out.changed() {
        mix.hex = styles::hex(colour);
    }

    let done = Rect::from_min_max(pos2(side.left(), side.bottom() - 26.0), side.max);
    if text_button(ui, done, tid.with("mix-done"), "Done", Color32::WHITE, tack_color(dark), with_alpha(tack_color(dark), 0.85)).clicked() {
        view.picker = false;
    }
}

/// Pasted and dropped images become `Act`s for the window shell to store; a locked note or a
/// drop with no image in it says why nothing happened. Returns the files being dragged over the
/// note right now, for the drop target.
fn images_in(ui: &Ui, note: &Note, view: &mut View, acts: &mut Vec<Act>) -> Vec<PathBuf> {
    let (pasted, dropped, hovering) = ui.input(|i| {
        let pasted: Vec<Arc<egui::ColorImage>> = i.events.iter().filter_map(|e| if let egui::Event::PasteImage(img) = e { Some(img.clone()) } else { None }).collect();
        let dropped: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect();
        let hovering: Vec<PathBuf> = i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect();
        (pasted, dropped, hovering)
    });
    if pasted.is_empty() && dropped.is_empty() {
        return hovering;
    }
    if note.locked {
        view.tell(ui.ctx(), "Unlock the note to add images");
        return hovering;
    }
    acts.extend(pasted.into_iter().map(Act::PasteImage));
    let (images, other): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| pics::is_image(p));
    if !other.is_empty() {
        view.tell(ui.ctx(), "Only images can go on a note");
    }
    if !images.is_empty() {
        acts.push(Act::DropFiles(images));
    }
    hovering
}

/// While files are dragged over the note: a dashed target over the body, saying what a drop does.
fn drop_target(p: &Painter, note: &Note, hovering: &[PathBuf], paper: Rect, look: &Look) {
    let label = if note.locked {
        "Locked"
    } else if hovering.iter().any(|f| pics::is_image(f)) {
        "Drop to add"
    } else {
        "Images only"
    };
    let area = Rect::from_min_max(pos2(paper.left() + 6.0, paper.top() + HEADER + 4.0), pos2(paper.right() - 6.0, paper.bottom() - note.style.bottom_edge() - 6.0));
    if !area.is_positive() {
        return;
    }
    p.rect_filled(area, 4.0, with_alpha(look.paper, 0.9));
    let path = [area.left_top(), area.right_top(), area.right_bottom(), area.left_bottom(), area.left_top()];
    p.extend(Shape::dashed_line(&path, Stroke::new(1.5, look.chrome), 6.0, 4.0));
    p.text(area.center(), Align2::CENTER_CENTER, label, FontId::new(15.0, FontFamily::Proportional), look.ink);
}

/// The note's images, full width above the text. Hovering one shows its remove button (not on a
/// locked note); double-clicking opens it. Returns the file to open.
fn pictures(ui: &mut Ui, images: &mut Vec<Pic>, textures: &mut HashMap<String, Option<egui::TextureHandle>>, dir: &Path, look: &Look, editable: bool, id: Id) -> Option<String> {
    let clip = ui.clip_rect();
    let width = picture_width(ui.available_width());
    let mut remove = None;
    let mut open = None;
    for (i, pic) in images.iter().enumerate() {
        let h = picture_height(pic, width);
        let (slot, r) = ui.allocate_exact_size(vec2(ui.available_width(), h + IMAGE_GAP), Sense::click());
        let rect = Rect::from_min_size(slot.min + vec2(PAD, IMAGE_GAP), vec2(width, h));
        if !clip.intersects(rect) {
            continue;
        }
        let texture = textures.entry(pic.file.clone()).or_insert_with(|| texture(ui.ctx(), dir, pic));
        match texture {
            Some(t) => egui::Image::new(egui::load::SizedTexture::new(t.id(), rect.size())).corner_radius(2).paint_at(ui, rect),
            None => {
                ui.painter().rect_filled(rect, 2.0, with_alpha(look.ink, 0.06));
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Image missing", FontId::new(12.0, FontFamily::Proportional), look.chrome);
            }
        }
        ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.0, with_alpha(look.ink, 0.14)), egui::StrokeKind::Outside);
        if r.on_hover_text("Double-click to open").double_clicked() {
            open = Some(pic.file.clone());
        }
        // By pointer position, not the image's hover: the button covers the image, and hovering
        // the button would otherwise hide it.
        if editable && ui.rect_contains_pointer(rect) {
            let c = rect.right_top() + vec2(-15.0, 15.0);
            let b = ui.interact(Rect::from_center_size(c, vec2(24.0, 24.0)), id.with(("unpin", i)), Sense::click()).on_hover_text("Remove image");
            ui.painter().circle_filled(c, 11.0, Color32::from_black_alpha(if b.hovered() { 190 } else { 130 }));
            icons::draw(ui.painter(), Icon::Close, c, 14.0, Color32::WHITE, false);
            if b.clicked() {
                remove = Some(i);
            }
        }
    }
    if let Some(i) = remove {
        let gone = images.remove(i);
        textures.remove(&gone.file);
    }
    open
}

fn picture_width(available: f32) -> f32 {
    (available - 2.0 * PAD).max(1.0)
}

fn picture_height(pic: &Pic, width: f32) -> f32 {
    (width * pic.h as f32 / pic.w as f32).round().max(1.0)
}

/// How far down the text starts: what `pictures` will allocate, known before it draws. `spacing`
/// is the gap egui leaves after each allocation.
fn pictures_height(images: &[Pic], available: f32, spacing: f32) -> f32 {
    let width = picture_width(available);
    images.iter().map(|p| picture_height(p, width) + IMAGE_GAP + spacing).sum()
}

fn texture(ctx: &egui::Context, dir: &Path, pic: &Pic) -> Option<egui::TextureHandle> {
    let (w, h, rgba) = pics::load(dir, pic).ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    // Mipmaps: a 2048px image shown 240px wide shimmers and aliases without them.
    let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    Some(ctx.load_texture(pic.file.as_str(), image, options))
}

fn text_button(ui: &Ui, rect: Rect, id: Id, label: &str, color: Color32, fill: Color32, hover: Color32) -> egui::Response {
    let r = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(rect, 4.0, if r.hovered() { hover } else { fill });
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::new(12.0, FontFamily::Proportional), color);
    r
}

fn form(ui: &mut Ui, note: &mut Note, view: &mut View, area: Rect, look: &Look, now: i64) {
    let tid = text_id(note);
    let Some(f) = view.form.as_mut() else { return };
    let dark = paint::is_dark(look);
    let p = ui.painter().clone();
    p.rect_filled(area, 0.0, with_alpha(look.paper, 0.97));
    let x = area.left() + PAD;
    let label = |y: f32, s: &str| {
        p.text(pos2(x, y), Align2::LEFT_TOP, s, FontId::new(11.0, FontFamily::Proportional), with_alpha(look.ink, 0.7));
    };
    label(area.top() + 6.0, "Remind me on");
    let field = |ui: &mut Ui, rect: Rect, text: &mut String, salt: &str, hint: &str| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        let v = child.visuals_mut();
        v.extreme_bg_color = with_alpha(Color32::WHITE, if dark { 0.06 } else { 0.55 });
        v.text_cursor.stroke = Stroke::new(2.0, look.ink);
        v.selection.bg_fill = look.selection;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, with_alpha(look.ink, 0.25));
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, with_alpha(look.ink, 0.45));
        v.selection.stroke = Stroke::new(1.5, tack_color(dark));
        child.add_sized(
            rect.size(),
            TextEdit::singleline(text)
                .id(tid.with(salt))
                .font(FontId::new(14.0, FontFamily::Proportional))
                .text_color(look.ink)
                .hint_text(RichText::new(hint).color(with_alpha(look.ink, 0.35)))
                .margin(Margin::symmetric(6, 4)),
        );
    };
    let row = area.top() + 22.0;
    let w = (area.width() - 2.0 * PAD - 8.0) / 2.0;
    field(ui, Rect::from_min_size(pos2(x, row), vec2(w * 1.15, 28.0)), &mut f.date, "date", "2026-11-12");
    field(ui, Rect::from_min_size(pos2(x + w * 1.15 + 8.0, row), vec2(w * 0.85, 28.0)), &mut f.time, "time", "09:30");
    let when = reminders::parse_local(&f.date, &f.time);
    let note_line = match when {
        Some(t) if t > now => reminders::describe(t, now),
        Some(_) => "That time has passed".to_owned(),
        None => "Date as 2026-11-12, time as 09:30 or 21:30".to_owned(),
    };
    label(row + 34.0, &note_line);
    let by = row + 56.0;
    let tack = tack_color(dark);
    let ok = when.filter(|&t| t > now);
    let set = text_button(ui, Rect::from_min_size(pos2(x, by), vec2(64.0, 28.0)), tid.with("set"), "Set", Color32::WHITE, with_alpha(tack, if ok.is_some() { 1.0 } else { 0.4 }), tack);
    let cancel = text_button(ui, Rect::from_min_size(pos2(x + 72.0, by), vec2(72.0, 28.0)), tid.with("cancel"), "Cancel", look.ink, Color32::TRANSPARENT, look.hover);
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    if let Some(t) = ok
        && (set.clicked() || enter)
    {
        note.remind_at = Some(t);
        view.form = None;
    } else if cancel.clicked() {
        view.form = None;
    }
}

fn ringing(ui: &Ui, note: &mut Note, view: &mut View, banner: Rect, now: i64) {
    let tid = text_id(note);
    let p = ui.painter();
    p.rect_filled(banner, 0.0, TACK_LIGHT);
    icons::draw(p, Icon::Bell, pos2(banner.left() + PAD + 7.0, banner.center().y), 14.0, Color32::WHITE, true);
    p.text(pos2(banner.left() + PAD + 20.0, banner.center().y), Align2::LEFT_CENTER, "Reminder", FontId::new(12.0, FontFamily::Proportional), Color32::WHITE);
    let fill = Color32::from_white_alpha(0);
    let hover = Color32::from_white_alpha(40);
    let done = Rect::from_min_size(pos2(banner.right() - 6.0 - 52.0, banner.top() + 3.0), vec2(52.0, banner.height() - 6.0));
    let snooze = Rect::from_min_size(pos2(done.left() - 4.0 - 92.0, done.top()), vec2(92.0, done.height()));
    if text_button(ui, snooze, tid.with("snooze"), "Snooze 10 min", Color32::WHITE, fill, hover).clicked() {
        note.remind_at = Some(now + reminders::SNOOZE_MS);
        view.ringing = false;
    }
    if text_button(ui, done, tid.with("done"), "Done", Color32::WHITE, fill, hover).clicked() {
        view.ringing = false;
    }
}
