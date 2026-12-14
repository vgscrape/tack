//! Notes on disk: one JSON file in the data folder, written whole each time by writing a temporary
//! file and renaming it over the old one, so a crash mid-write can't leave half a file. The first
//! save of each day also copies the previous file into backups/.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::styles::Style;

pub const FILE: &str = "notes.json";
const BACKUP_DIR: &str = "backups";
const BACKUPS_KEPT: usize = 14;
pub const TRASH_DAYS: i64 = 30;
pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Smallest paper that still fits the style picker's 5×3 grid and the format bar, in points.
pub const PAPER_MIN: [f32; 2] = [200.0, 150.0];
pub const PAPER_MAX: f32 = 1600.0;
pub const PAPER_DEFAULT: [f32; 2] = [260.0, 260.0];
pub const SCALE_RANGE: [f32; 2] = [0.7, 2.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub text: String,
    pub style: Style,
    pub tint: Option<String>,
    /// Paper top-left in physical screen pixels, so a note comes back on the same monitor spot.
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// Paper size in points, so text keeps its size when the note moves between monitors.
    pub w: f32,
    pub h: f32,
    pub rolled: bool,
    pub on_top: bool,
    pub fade: bool,
    pub locked: bool,
    pub text_scale: f32,
    pub remind_at: Option<i64>,
    pub open: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
    /// Shown above the text, in this order.
    pub images: Vec<Pic>,
}

/// An image on a note: its file in the data folder's images/ and its size in pixels, so the note
/// can lay out before the file is decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub file: String,
    pub w: u32,
    pub h: u32,
}

impl Pic {
    /// A stored name is only ever Tack's own `<id>.<ext>`: no folders, so a hand-edited notes file
    /// can't point a note at a file outside images/.
    fn from_value(v: &Value) -> Option<Pic> {
        let file = v.get("file")?.as_str()?;
        let safe = !file.is_empty() && file.len() <= 64 && !file.starts_with('.') && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        let side = |k: &str| v.get(k)?.as_u64().filter(|&n| (1..=100_000).contains(&n)).map(|n| n as u32);
        safe.then(|| Some(Pic { file: file.to_owned(), w: side("w")?, h: side("h")? })).flatten()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub default_style: Style,
    pub default_tint: Option<String>,
    /// The notes list window's outer x, y, width, height in physical pixels.
    pub hub: Option<[i32; 4]>,
    pub spell_check: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_style: Style::Sticky, default_tint: Style::Sticky.tint_for(None), hub: None, spell_check: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub notes: Vec<Note>,
    pub settings: Settings,
}

#[derive(Debug, PartialEq)]
pub enum Recovered {
    /// notes.json didn't parse; the notes came from this backup.
    Backup(PathBuf),
    /// notes.json didn't parse and no backup did either.
    Nothing,
}

pub struct Loaded {
    pub store: Store,
    pub fresh: bool,
    pub recovered: Option<Recovered>,
}

pub fn new_id(now: i64) -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    format!("{now:x}-{:08x}", h.finish() as u32)
}

impl Note {
    pub fn blank(now: i64, style: Style, tint: Option<&str>) -> Note {
        Note {
            id: new_id(now),
            text: String::new(),
            style,
            tint: style.tint_for(tint),
            x: None,
            y: None,
            w: PAPER_DEFAULT[0],
            h: PAPER_DEFAULT[1],
            rolled: false,
            on_top: false,
            fade: false,
            locked: false,
            text_scale: 1.0,
            remind_at: None,
            open: true,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            images: Vec::new(),
        }
    }

    /// Reads a note leniently: a field of the wrong type falls back to its default rather than
    /// losing the whole note.
    pub fn from_value(v: &Value, now: i64) -> Note {
        let str_of = |k: &str| v.get(k).and_then(Value::as_str);
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite());
        let int = |k: &str| num(k).map(|n| n.round() as i64);
        let flag = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
        let style = str_of("style").and_then(Style::from_id).unwrap_or(Style::Sticky);
        let created_at = int("createdAt").unwrap_or(now);
        let size = |k: &str, i: usize| (num(k).map(|n| n as f32).unwrap_or(PAPER_DEFAULT[i])).round().clamp(PAPER_MIN[i], PAPER_MAX);
        Note {
            id: str_of("id").filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| new_id(now)),
            text: str_of("text").unwrap_or_default().to_owned(),
            style,
            tint: style.tint_for(str_of("tint")),
            x: int("x").map(|n| n as i32),
            y: int("y").map(|n| n as i32),
            w: size("w", 0),
            h: size("h", 1),
            rolled: flag("rolled"),
            on_top: flag("onTop"),
            fade: flag("fade"),
            locked: flag("locked"),
            text_scale: clamp_scale(num("textScale").map(|n| n as f32).unwrap_or(1.0)),
            remind_at: int("remindAt"),
            open: v.get("open").and_then(Value::as_bool) != Some(false),
            created_at,
            updated_at: int("updatedAt").unwrap_or(created_at),
            deleted_at: int("deletedAt"),
            images: v.get("images").and_then(Value::as_array).map(|a| a.iter().filter_map(Pic::from_value).collect()).unwrap_or_default(),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id, "text": self.text, "style": self.style.id(), "tint": self.tint,
            "x": self.x, "y": self.y, "w": self.w, "h": self.h,
            "rolled": self.rolled, "onTop": self.on_top, "fade": self.fade, "locked": self.locked,
            "textScale": self.text_scale, "remindAt": self.remind_at, "open": self.open,
            "createdAt": self.created_at, "updatedAt": self.updated_at, "deletedAt": self.deleted_at,
            "images": self.images.iter().map(|p| json!({ "file": p.file, "w": p.w, "h": p.h })).collect::<Vec<_>>(),
        })
    }

    /// What to call a note that has images but no text.
    pub fn images_label(&self) -> Option<String> {
        match self.images.len() {
            0 => None,
            1 => Some("Image".to_owned()),
            n => Some(format!("{n} images")),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
            && crate::markup::to_plain(&self.text).chars().all(|c| c.is_whitespace() || c == '☐' || c == '☑')
    }

    pub fn set_style(&mut self, style: Style, tint: Option<&str>) {
        self.style = style;
        self.tint = style.tint_for(tint);
    }
}

/// Text size steps land on tenths so repeated Ctrl+= and Ctrl+- come back to exactly 100%.
pub fn clamp_scale(s: f32) -> f32 {
    ((s.clamp(SCALE_RANGE[0], SCALE_RANGE[1]) * 10.0).round()) / 10.0
}

impl Settings {
    fn from_value(v: Option<&Value>) -> Settings {
        let Some(v) = v else { return Settings::default() };
        let style = v.get("defaultStyle").and_then(Value::as_str).and_then(Style::from_id).unwrap_or(Style::Sticky);
        let hub = v.get("hub").and_then(Value::as_array).and_then(|a| {
            let n: Vec<i32> = a.iter().filter_map(Value::as_f64).map(|f| f as i32).collect();
            <[i32; 4]>::try_from(n).ok()
        });
        let spell_check = v.get("spellCheck").and_then(Value::as_bool) != Some(false);
        Settings { default_style: style, default_tint: style.tint_for(v.get("defaultTint").and_then(Value::as_str)), hub, spell_check }
    }

    fn to_value(&self) -> Value {
        json!({ "defaultStyle": self.default_style.id(), "defaultTint": self.default_tint, "hub": self.hub, "spellCheck": self.spell_check })
    }
}

/// Parses a notes file or a backup. Notes with the same id keep the first; trash older than
/// TRASH_DAYS is dropped.
pub fn parse(text: &str, now: i64) -> serde_json::Result<Store> {
    let data: Value = serde_json::from_str(text)?;
    let mut seen = std::collections::HashSet::new();
    let notes = data
        .get("notes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|n| n.is_object())
        .map(|n| Note::from_value(n, now))
        .filter(|n| seen.insert(n.id.clone()))
        .filter(|n| n.deleted_at.is_none_or(|d| now - d < TRASH_DAYS * DAY_MS))
        .collect();
    Ok(Store { notes, settings: Settings::from_value(data.get("settings")) })
}

pub fn to_json(store: &Store) -> String {
    let notes: Vec<Value> = store.notes.iter().map(Note::to_value).collect();
    serde_json::to_string_pretty(&json!({ "version": 1, "settings": store.settings.to_value(), "notes": notes }))
        .expect("notes are plain JSON values")
}

pub fn backups_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let backups = dir.join(BACKUP_DIR);
    if !backups.exists() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&backups)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_backup_name))
        .collect();
    files.sort();
    files.reverse();
    Ok(files)
}

fn is_backup_name(name: &str) -> bool {
    let b = name.as_bytes();
    name.len() == "notes-0000-00-00.json".len()
        && name.starts_with("notes-")
        && name.ends_with(".json")
        && b[6..16].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

pub fn load(dir: &Path, now: i64) -> io::Result<Loaded> {
    let file = dir.join(FILE);
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded { store: Store::default(), fresh: true, recovered: None }),
        Err(e) => return Err(e),
    };
    if let Ok(store) = parse(&text, now) {
        return Ok(Loaded { store, fresh: false, recovered: None });
    }
    // Set the unreadable file aside rather than overwrite it, then try the backups, newest first.
    fs::rename(&file, dir.join(format!("notes.unreadable-{now}.json")))?;
    for backup in backups_in(dir)? {
        if let Ok(store) = parse(&fs::read_to_string(&backup)?, now) {
            return Ok(Loaded { store, fresh: false, recovered: Some(Recovered::Backup(backup)) });
        }
    }
    Ok(Loaded { store: Store::default(), fresh: false, recovered: Some(Recovered::Nothing) })
}

pub fn local_day(ms: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local.timestamp_millis_opt(ms).single().expect("a valid local time").format("%Y-%m-%d").to_string()
}

pub fn save(dir: &Path, store: &Store, now: i64) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let file = dir.join(FILE);
    let backup = dir.join(BACKUP_DIR).join(format!("notes-{}.json", local_day(now)));
    if file.exists() && !backup.exists() {
        fs::create_dir_all(dir.join(BACKUP_DIR))?;
        fs::copy(&file, &backup)?;
        for old in backups_in(dir)?.into_iter().skip(BACKUPS_KEPT) {
            fs::remove_file(old)?;
        }
    }
    let tmp = dir.join(format!("{FILE}.tmp"));
    fs::write(&tmp, to_json(store))?;
    fs::rename(&tmp, &file)
}

/// Restoring a backup merges by note id: a note from the backup replaces yours only if it was
/// edited more recently, and notes you don't have are added. Returns (added, replaced) ids.
pub fn merge(current: &mut Vec<Note>, incoming: Vec<Note>) -> (Vec<String>, Vec<String>) {
    let mut added = Vec::new();
    let mut replaced = Vec::new();
    for note in incoming {
        match current.iter_mut().find(|n| n.id == note.id) {
            None => {
                added.push(note.id.clone());
                current.push(note);
            }
            Some(mine) if note.updated_at > mine.updated_at => {
                replaced.push(note.id.clone());
                *mine = note;
            }
            Some(_) => {}
        }
    }
    (added, replaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> i64 {
        use chrono::TimeZone as _;
        chrono::Local.with_ymd_and_hms(2026, 11, 11, 14, 30, 0).unwrap().timestamp_millis()
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tack-test-{name}-{}", new_id(now())));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn junk_fields_fall_back_without_losing_the_note() {
        let v = json!({ "id": "a", "text": "kept", "style": "no-such", "tint": "plaid", "w": 20, "h": "tall", "textScale": 9, "rolled": "yes", "remindAt": "soon" });
        let n = Note::from_value(&v, now());
        assert_eq!(n.text, "kept");
        assert_eq!(n.style, Style::Sticky);
        assert_eq!(n.tint.as_deref(), Some("yellow"));
        assert_eq!(n.w, PAPER_MIN[0]);
        assert_eq!(n.h, PAPER_DEFAULT[1]);
        assert_eq!(n.text_scale, 2.0);
        assert!(!n.rolled);
        assert_eq!(n.remind_at, None);
        assert!(n.open);
        assert_eq!(n.created_at, now());
    }

    #[test]
    fn images_keep_only_safe_names_and_sizes() {
        let v = json!({ "id": "a", "text": "", "images": [
            { "file": "1a2b-c3.png", "w": 640, "h": 480 },
            { "file": "..\\..\\secret.png", "w": 1, "h": 1 },
            { "file": "sub/x.png", "w": 1, "h": 1 },
            { "file": "ok.jpg", "w": 0, "h": 5 },
            "junk"
        ] });
        let n = Note::from_value(&v, now());
        assert_eq!(n.images, vec![Pic { file: "1a2b-c3.png".into(), w: 640, h: 480 }]);
        assert!(!n.is_empty(), "a note holding only an image isn't blank");
        assert_eq!(Note::from_value(&n.to_value(), now()), n);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = tmp_dir("roundtrip");
        let mut n = Note::blank(now(), Style::Chalk, None);
        n.text = "**hi**\n[ ] milk".into();
        n.x = Some(-1200);
        n.y = Some(40);
        n.remind_at = Some(now() + 60_000);
        let store = Store { notes: vec![n], settings: Settings { default_style: Style::Legal, default_tint: None, hub: Some([1, 2, 300, 400]), spell_check: false } };
        save(&dir, &store, now()).unwrap();
        let back = load(&dir, now()).unwrap();
        assert!(!back.fresh);
        assert_eq!(back.store, store);
        assert!(!dir.join("notes.json.tmp").exists());
    }

    #[test]
    fn missing_file_is_a_fresh_start() {
        let back = load(&tmp_dir("fresh"), now()).unwrap();
        assert!(back.fresh);
        assert!(back.store.notes.is_empty());
    }

    #[test]
    fn old_trash_is_dropped_on_load() {
        let dir = tmp_dir("trash");
        let mut old = Note::blank(now(), Style::Sticky, None);
        old.deleted_at = Some(now() - 31 * DAY_MS);
        let mut recent = Note::blank(now(), Style::Sticky, None);
        recent.deleted_at = Some(now() - 2 * DAY_MS);
        save(&dir, &Store { notes: vec![old, recent.clone()], settings: Settings::default() }, now()).unwrap();
        assert_eq!(load(&dir, now()).unwrap().store.notes, vec![recent]);
    }

    #[test]
    fn first_save_of_a_day_backs_up_the_previous_file() {
        let dir = tmp_dir("backup");
        let mut a = Note::blank(now(), Style::Sticky, None);
        a.text = "day one".into();
        save(&dir, &Store { notes: vec![a], settings: Settings::default() }, now()).unwrap();
        let tomorrow = now() + DAY_MS;
        save(&dir, &Store::default(), tomorrow).unwrap();
        let backup = dir.join(BACKUP_DIR).join(format!("notes-{}.json", local_day(tomorrow)));
        assert!(fs::read_to_string(&backup).unwrap().contains("day one"));
        save(&dir, &Store::default(), tomorrow + 1000).unwrap();
        assert!(fs::read_to_string(&backup).unwrap().contains("day one"));
    }

    #[test]
    fn unreadable_file_is_set_aside_and_the_newest_backup_loads() {
        let dir = tmp_dir("recover");
        let mut kept = Note::blank(now(), Style::Sticky, None);
        kept.text = "kept".into();
        save(&dir, &Store { notes: vec![kept], settings: Settings::default() }, now()).unwrap();
        save(&dir, &Store::default(), now() + DAY_MS).unwrap();
        fs::write(dir.join(FILE), "{\"notes\": [").unwrap();
        let back = load(&dir, now() + DAY_MS).unwrap();
        assert_eq!(back.store.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["kept"]);
        assert!(matches!(back.recovered, Some(Recovered::Backup(_))));
        let aside = fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("notes.unreadable-")).count();
        assert_eq!(aside, 1);
    }

    #[test]
    fn merge_keeps_the_newer_copy_and_adds_the_rest() {
        let mine = Note { text: "mine".into(), ..Note::blank(now(), Style::Sticky, None) };
        let older = Note { text: "theirs".into(), updated_at: now() - 1, ..mine.clone() };
        let extra = Note { text: "extra".into(), ..Note::blank(now(), Style::Sticky, None) };
        let mut current = vec![mine.clone()];
        let (added, replaced) = merge(&mut current, vec![older, extra.clone()]);
        assert_eq!(added, vec![extra.id.clone()]);
        assert!(replaced.is_empty());
        assert_eq!(current.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["mine", "extra"]);
        let newer = Note { text: "newer".into(), updated_at: now() + 1, ..mine };
        let (_, replaced) = merge(&mut current, vec![newer]);
        assert_eq!(replaced.len(), 1);
        assert_eq!(current[0].text, "newer");
    }
}
