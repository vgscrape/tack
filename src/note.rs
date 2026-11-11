//! One note's window contents: header and controls, the editor, checklist boxes, the format bar,
//! the style picker and the reminder form. It changes the note directly; the window shell diffs
//! the note after each frame, and `Act`s carry what only the shell can do (move and resize the
//! window, native menus, new windows).
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align2, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Margin, Modifiers, Painter, PointerButton, Pos2, Rect, RichText, ScrollArea, Sense,
    Shape, Stroke, TextBuffer, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::markup::{self, Kind, Mark};
use crate::model::{self, Note};
use crate::paint::{self, Sheet};
use crate::reminders;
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
/// The style picker needs a 4×4 grid of real papers; a smaller note grows while it's open.
const PICKER_MIN: Vec2 = vec2(268.0, 262.0);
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Right,
    Bottom,
    Corner,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Drag,
    Resize(Edge),
    New,
    /// Open the note's menu at this point, in points from the window's top-left.
    Menu(Pos2),
    List,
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
        s = s.max(PICKER_MIN);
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
pub fn ui(ui: &mut Ui, note: &mut Note, view: &mut View, now: i64) -> Vec<Act> {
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
            editor(ui, note, view, body, paper_rect, &look);
        }
    }

    paint::over(&p, note.style, &sheet);
    header_left(&p, note, view, header, &look, rolled, show_controls, now);
    if show_controls {
        controls(ui, note, view, header, &mut acts);
    }
    grips(ui, note, paper_rect, rolled, hover, &look, id, &mut acts);

    if ui.input(|i| i.pointer.secondary_clicked())
        && let Some(at) = ui.input(|i| i.pointer.interact_pos())
        && paper_rect.contains(at)
    {
        acts.push(Act::Menu(at));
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
        acts.push(Act::Menu(pos2(header.right() - 4.0 - 2.0 * BUTTON.x, header.bottom())));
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
    }
}

fn editor(ui: &mut Ui, note: &mut Note, view: &mut View, body: Rect, paper: Rect, look: &Look) {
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
    if let Some(range) = sel {
        for cmd in cmds {
            let range = set.unwrap_or(range);
            if let Some((t, s)) = apply(&note.text, range, cmd) {
                note.text = t;
                set = Some(s);
            }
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
        // The editor puts its galley at the content's top-left plus its margin, so the ruling and
        // the glow can be drawn first, underneath, from the same origin.
        let origin = ui.max_rect().left_top() + vec2(PAD, 2.0);
        let under = Painter::new(ui.ctx().clone(), ui.layer_id(), Rect::from_x_y_ranges(wide.x_range(), clip.y_range()));
        paint::rules(&under, style, look, under.clip_rect(), origin.y, line, base, 1.0);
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
            .min_size(vec2(0.0, clip.height()))
            .layouter(&mut layouter)
            .hint_text(hint)
            .show(ui);
        let galley_pos = out.galley_pos;
        debug_assert!((galley_pos - origin).length() < 0.5, "galley at {galley_pos:?}, ruling drawn from {origin:?}");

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
    let tint_row = if tints.is_empty() { 0.0 } else { 26.0 };
    let grid = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - tint_row));
    let gap = 6.0;
    let cell = vec2((grid.width() - 3.0 * gap) / 4.0, (grid.height() - 3.0 * gap) / 4.0);
    view.hover_style = None;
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
    if !tints.is_empty() {
        let y = inner.bottom() - tint_row / 2.0;
        for (i, t) in tints.iter().enumerate() {
            let c = pos2(inner.left() + 11.0 + i as f32 * 26.0, y);
            let r = ui.interact(Rect::from_center_size(c, vec2(22.0, 22.0)), text_id(note).with(("tint", i)), Sense::click()).on_hover_text(t.name);
            let p = ui.painter();
            p.circle_filled(c, 8.5, t.paper);
            p.circle_stroke(c, 8.5, Stroke::new(1.0, with_alpha(ink, 0.2)));
            if note.tint.as_deref() == Some(t.id) {
                p.circle_stroke(c, 11.0, Stroke::new(1.6, tack_color(dark)));
            } else if r.hovered() {
                p.circle_stroke(c, 11.0, Stroke::new(1.0, with_alpha(ink, 0.4)));
            }
            if r.clicked() {
                note.tint = Some(t.id.to_owned());
                view.picker = false;
            }
        }
    }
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
