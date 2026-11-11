//! The notes list: every note with search, the trash, and the app's few settings. It speaks
//! Windows 11 (DESIGN.md's chrome tokens); the papers in the rows are the notes' real styles.
use egui::{Align2, Color32, CursorIcon, FontFamily, FontId, Id, Margin, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, pos2, vec2};

use crate::icons::{self, Icon};
use crate::markup;
use crate::model::{DAY_MS, Note, Store, TRASH_DAYS};
use crate::paint;
use crate::reminders;

#[derive(Default)]
pub struct Hub {
    pub query: String,
    pub trash: bool,
    /// The last thing an action reported, e.g. what a backup restore brought back.
    pub status: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HubAct {
    Open(String),
    New,
    Trash(String),
    Restore(String),
    Purge(String),
    EmptyTrash,
    Startup(bool),
    Export,
    RestoreBackup,
    LineUp,
}

pub struct Facts<'a> {
    pub store: &'a Store,
    pub startup: bool,
    pub problem: Option<&'a str>,
    pub dark: bool,
}

pub struct Tokens {
    pub bg: Color32,
    pub ink: Color32,
    pub mute: Color32,
    pub line: Color32,
    pub tack: Color32,
    pub raised: Color32,
}

pub fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            bg: Color32::from_rgb(0x1d, 0x1e, 0x21),
            ink: Color32::from_rgb(0xec, 0xeb, 0xe6),
            mute: Color32::from_rgb(0x9b, 0x9a, 0x95),
            line: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x17),
            tack: Color32::from_rgb(0xef, 0x6a, 0x52),
            raised: Color32::from_rgb(0x27, 0x28, 0x2c),
        }
    } else {
        Tokens {
            bg: Color32::from_rgb(0xf4, 0xf3, 0xef),
            ink: Color32::from_rgb(0x1c, 0x1c, 0x1a),
            mute: Color32::from_rgb(0x6d, 0x6b, 0x66),
            line: Color32::from_rgba_unmultiplied(0, 0, 0, 0x14),
            tack: Color32::from_rgb(0xc8, 0x41, 0x2c),
            raised: Color32::from_rgb(0xff, 0xff, 0xfd),
        }
    }
}

fn text_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

const PAD: f32 = 16.0;
const ROW: f32 = 54.0;
const FOOTER: f32 = 76.0;

fn matches(note: &Note, query: &str) -> bool {
    query.trim().is_empty() || markup::to_plain(&note.text).to_lowercase().contains(&query.trim().to_lowercase())
}

fn meta(note: &Note, now: i64, trash: bool) -> String {
    let mut parts = Vec::new();
    if let Some(d) = note.deleted_at.filter(|_| trash) {
        parts.push(format!("Deleted {}", reminders::describe(d, now)));
        let left = TRASH_DAYS - (now - d) / DAY_MS;
        parts.push(format!("gone in {left} day{}", if left == 1 { "" } else { "s" }));
        return parts.join(" · ");
    }
    parts.push(format!("Edited {}", reminders::describe(note.updated_at, now)));
    let (done, total) = markup::counts(&note.text);
    if total > 0 {
        parts.push(format!("{done} of {total} done"));
    }
    // A note with no text is already named for its images.
    if !markup::title(&note.text).is_empty() {
        match note.images.len() {
            0 => {}
            1 => parts.push("1 image".to_owned()),
            n => parts.push(format!("{n} images")),
        }
    }
    if let Some(at) = note.remind_at {
        parts.push(format!("Reminder {}", reminders::describe(at, now)));
    }
    if !note.open {
        parts.push("Closed".to_owned());
    }
    parts.join(" · ")
}

fn flat_button(ui: &Ui, rect: Rect, id: Id, label: &str, t: &Tokens, primary: bool) -> egui::Response {
    let r = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let (fill, color) = if primary {
        (if r.hovered() { t.tack.gamma_multiply(0.88) } else { t.tack }, Color32::WHITE)
    } else {
        (if r.hovered() { t.line } else { Color32::TRANSPARENT }, t.ink)
    };
    p.rect_filled(rect, 4.0, fill);
    p.text(rect.center(), Align2::CENTER_CENTER, label, text_font(13.0), color);
    r
}

fn icon_button(ui: &Ui, rect: Rect, id: Id, icon: Icon, tip: &str, t: &Tokens) -> bool {
    let r = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    if r.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.line);
    }
    icons::draw(ui.painter(), icon, rect.center(), 16.0, t.ink, false);
    r.clicked()
}

pub fn ui(ui: &mut Ui, hub: &mut Hub, f: &Facts, now: i64) -> Vec<HubAct> {
    let t = tokens(f.dark);
    let mut acts = Vec::new();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, t.bg);
    let id = Id::NULL.with("tack-hub");

    // Title and the one primary action.
    let top = full.top() + PAD;
    let title = egui::text::LayoutJob::simple_singleline(
        "Notes".into(),
        FontId::new(22.0, FontFamily::Name("segoe-var".into())),
        t.ink,
    );
    let mut title = title;
    title.sections[0].format.coords = egui::epaint::text::VariationCoords::new([(b"wght", 700.0), (b"opsz", 36.0)]);
    let g = ui.fonts_mut(|fo| fo.layout_job(title));
    ui.painter().galley(pos2(full.left() + PAD, top), g, t.ink);
    let new_rect = Rect::from_min_size(pos2(full.right() - PAD - 96.0, top - 2.0), vec2(96.0, 32.0));
    if flat_button(ui, new_rect, id.with("new"), "New note", &t, true).clicked() {
        acts.push(HubAct::New);
    }

    // Search.
    let search = Rect::from_min_size(pos2(full.left() + PAD, top + 44.0), vec2(full.width() - 2.0 * PAD, 34.0));
    ui.painter().rect_filled(search, 4.0, t.raised);
    ui.painter().rect_stroke(search, 4.0, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
    icons::draw(ui.painter(), Icon::Search, pos2(search.left() + 18.0, search.center().y), 16.0, t.mute, false);
    let field = Rect::from_min_max(pos2(search.left() + 32.0, search.top()), search.max);
    let mut child = ui.new_child(UiBuilder::new().max_rect(field));
    {
        let v = child.visuals_mut();
        v.extreme_bg_color = Color32::TRANSPARENT;
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.selection.stroke = Stroke::NONE;
        v.selection.bg_fill = t.tack.gamma_multiply(0.3);
        v.text_cursor.stroke = Stroke::new(2.0, t.ink);
    }
    child.add_sized(
        field.size(),
        TextEdit::singleline(&mut hub.query)
            .id(id.with("query"))
            .font(text_font(14.0))
            .text_color(t.ink)
            // The margin goes in the frame: given a custom frame, egui ignores `.margin()`.
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(4, 8)))
            .hint_text(RichText::new("Search notes").color(t.mute)),
    );

    // Tabs.
    let live: Vec<&Note> = f.store.notes.iter().filter(|n| n.deleted_at.is_none()).collect();
    let gone: Vec<&Note> = f.store.notes.iter().filter(|n| n.deleted_at.is_some()).collect();
    let tabs_y = search.bottom() + 12.0;
    let mut x = full.left() + PAD;
    for (label, count, is_trash) in [("Notes", live.len(), false), ("Trash", gone.len(), true)] {
        let text = format!("{label} {count}");
        let g = ui.painter().layout_no_wrap(text, text_font(13.0), if hub.trash == is_trash { t.ink } else { t.mute });
        let rect = Rect::from_min_size(pos2(x, tabs_y), vec2(g.size().x + 12.0, 28.0));
        let r = ui.interact(rect, id.with(("tab", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().galley(pos2(rect.left() + 6.0, rect.center().y - g.size().y / 2.0), g, t.ink);
        if hub.trash == is_trash {
            ui.painter().hline(rect.left() + 6.0..=rect.right() - 6.0, rect.bottom() - 1.0, Stroke::new(2.0, t.tack));
        }
        if r.clicked() {
            hub.trash = is_trash;
        }
        x = rect.right() + 8.0;
    }
    if hub.trash && !gone.is_empty() {
        let r = Rect::from_min_size(pos2(full.right() - PAD - 96.0, tabs_y), vec2(96.0, 28.0));
        if flat_button(ui, r, id.with("empty"), "Empty trash", &t, false).clicked() {
            acts.push(HubAct::EmptyTrash);
        }
    }
    let list_top = tabs_y + 36.0;
    ui.painter().hline(full.x_range(), list_top - 1.0, Stroke::new(1.0, t.line));

    // Rows, newest edit first.
    let mut rows: Vec<&Note> = if hub.trash { gone } else { live };
    rows.retain(|n| matches(n, &hub.query));
    rows.sort_by_key(|n| std::cmp::Reverse(if hub.trash { n.deleted_at.unwrap_or(0) } else { n.updated_at }));
    let list = Rect::from_min_max(pos2(full.left(), list_top), pos2(full.right(), full.bottom() - FOOTER));
    let mut list_ui = ui.new_child(UiBuilder::new().max_rect(list));
    list_ui.set_clip_rect(list);
    ScrollArea::vertical().id_salt(id.with("list")).auto_shrink(false).show(&mut list_ui, |ui| {
        if rows.is_empty() {
            let msg = if !hub.query.trim().is_empty() {
                format!("Nothing matches \u{201c}{}\u{201d}", hub.query.trim())
            } else if hub.trash {
                format!("Deleted notes wait here for {TRASH_DAYS} days.")
            } else {
                "No notes yet. Ctrl+Alt+N makes one from anywhere.".to_owned()
            };
            let r = ui.allocate_space(vec2(ui.available_width(), 80.0)).1;
            ui.painter().text(pos2(r.left() + PAD, r.top() + 24.0), Align2::LEFT_TOP, msg, text_font(13.0), t.mute);
            return;
        }
        for note in rows {
            let (_, row) = ui.allocate_space(vec2(ui.available_width(), ROW));
            let r = ui.interact(row, id.with(("row", &note.id)), Sense::click());
            let hovered = ui.rect_contains_pointer(row);
            if hovered {
                ui.painter().rect_filled(row.shrink2(vec2(6.0, 2.0)), 4.0, t.line);
            }
            let chip = Rect::from_min_size(pos2(row.left() + PAD, row.top() + 10.0), vec2(30.0, 34.0));
            paint::thumb(ui.painter(), note.style, note.tint.as_deref(), chip, paint::seed_of(&note.id), note.created_at);
            let text_left = chip.right() + 14.0;
            let buttons = if hovered { if hub.trash { 72.0 } else { 40.0 } } else { 0.0 };
            let clip = ui.painter().with_clip_rect(Rect::from_min_max(pos2(text_left, row.top()), pos2(row.right() - PAD - buttons, row.bottom())).intersect(ui.clip_rect()));
            let name = markup::title(&note.text);
            let (name, color) = match (name.is_empty(), note.images_label()) {
                (false, _) => (name, t.ink),
                (true, Some(label)) => (label, t.ink),
                (true, None) => ("Empty note".to_owned(), t.mute),
            };
            clip.text(pos2(text_left, row.top() + 10.0), Align2::LEFT_TOP, name, text_font(14.0), color);
            clip.text(pos2(text_left, row.top() + 31.0), Align2::LEFT_TOP, meta(note, now, hub.trash), text_font(11.0), t.mute);
            ui.painter().hline(row.left() + text_left - row.left()..=row.right(), row.bottom() - 0.5, Stroke::new(1.0, t.line));
            let mut acted = false;
            if hovered {
                let b = |i: f32| Rect::from_center_size(pos2(row.right() - PAD - 14.0 - i * 32.0, row.center().y), vec2(28.0, 28.0));
                if hub.trash {
                    if icon_button(ui, b(0.0), id.with(("purge", &note.id)), Icon::Close, "Delete forever", &t) {
                        acts.push(HubAct::Purge(note.id.clone()));
                        acted = true;
                    }
                    if icon_button(ui, b(1.0), id.with(("restore", &note.id)), Icon::Restore, "Restore", &t) {
                        acts.push(HubAct::Restore(note.id.clone()));
                        acted = true;
                    }
                } else if icon_button(ui, b(0.0), id.with(("trash", &note.id)), Icon::Trash, "Move to trash", &t) {
                    acts.push(HubAct::Trash(note.id.clone()));
                    acted = true;
                }
            }
            if r.clicked() && !acted {
                acts.push(if hub.trash { HubAct::Restore(note.id.clone()) } else { HubAct::Open(note.id.clone()) });
            }
        }
    });

    // Footer: settings and the rarer actions.
    let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER), full.max);
    ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, t.line));
    let check = Rect::from_min_size(pos2(foot.left() + PAD, foot.top() + 10.0), vec2(180.0, 26.0));
    let cr = ui.interact(check, id.with("startup"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let bx = Rect::from_center_size(pos2(check.left() + 9.0, check.center().y), vec2(18.0, 18.0));
    if f.startup {
        ui.painter().rect_filled(bx, 4.0, t.tack);
        icons::tick(ui.painter(), bx.min, 18.0, Color32::WHITE);
    } else {
        ui.painter().rect_stroke(bx, 4.0, Stroke::new(1.0, if cr.hovered() { t.ink } else { t.mute }), egui::StrokeKind::Inside);
    }
    ui.painter().text(pos2(bx.right() + 8.0, check.center().y), Align2::LEFT_CENTER, "Start with Windows", text_font(13.0), t.ink);
    if cr.clicked() {
        acts.push(HubAct::Startup(!f.startup));
    }
    let mut bx_right = foot.right() - PAD;
    for (label, act, w) in [("Restore backup…", HubAct::RestoreBackup, 116.0), ("Export…", HubAct::Export, 64.0), ("Line up", HubAct::LineUp, 64.0)] {
        let r = Rect::from_min_size(pos2(bx_right - w, foot.top() + 9.0), vec2(w, 28.0));
        bx_right = r.left() - 4.0;
        if r.left() < check.right() {
            continue;
        }
        if flat_button(ui, r, id.with(label), label, &t, false).clicked() {
            acts.push(act);
        }
    }
    let (status, color) = match (f.problem, hub.status.as_deref()) {
        (Some(p), _) => (p.to_owned(), t.tack),
        (None, Some(s)) => (s.to_owned(), t.mute),
        (None, None) => ("Ctrl+Alt+N new note · Ctrl+Alt+S bring notes forward".to_owned(), t.mute),
    };
    let clip = ui.painter().with_clip_rect(foot.shrink2(vec2(PAD, 0.0)));
    clip.text(pos2(foot.left() + PAD, foot.top() + 48.0), Align2::LEFT_TOP, status, text_font(11.0), color);
    acts
}
