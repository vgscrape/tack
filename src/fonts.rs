//! Tack's faces are Windows 11's own fonts, read from the Fonts folder at start so nothing is
//! bundled. A face missing on an older Windows falls back to Segoe UI, which every Windows has.
use std::path::PathBuf;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// Family names used by `styles.rs`, and their files.
const FACES: [(&str, &str); 10] = [
    ("segoe-var", "SegUIVar.ttf"),
    ("ink-free", "Inkfree.ttf"),
    ("segoe-print", "segoepr.ttf"),
    ("segoe-print-bold", "segoeprb.ttf"),
    ("bahnschrift", "bahnschrift.ttf"),
    ("consolas", "consola.ttf"),
    ("consolas-bold", "consolab.ttf"),
    ("courier", "cour.ttf"),
    ("courier-bold", "courbd.ttf"),
    ("sitka", "SitkaVF.ttf"),
];
const FALLBACK: (&str, &str) = ("segoe-ui", "segoeui.ttf");

/// The installed font's own name for one of `FACES`, for documents opened in other programs.
pub fn word_name(face: &str) -> &'static str {
    match face {
        "segoe-var" => "Segoe UI Variable Text",
        "ink-free" => "Ink Free",
        "segoe-print" | "segoe-print-bold" => "Segoe Print",
        "bahnschrift" => "Bahnschrift",
        "consolas" | "consolas-bold" => "Consolas",
        "courier" | "courier-bold" => "Courier New",
        "sitka" => "Sitka Text",
        _ => "Segoe UI",
    }
}
/// Arrows, ballot boxes and the like that the text faces lack.
const SYMBOLS: (&str, &str) = ("symbols", "seguisym.ttf");

fn fonts_dir() -> PathBuf {
    let windows = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    windows.join("Fonts")
}

pub fn definitions() -> std::io::Result<FontDefinitions> {
    let dir = fonts_dir();
    let mut defs = FontDefinitions::empty();
    let have = |defs: &mut FontDefinitions, (name, file): (&str, &str)| -> std::io::Result<bool> {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                defs.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    };
    if !have(&mut defs, FALLBACK)? {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{} is missing from {}", FALLBACK.1, dir.display())));
    }
    let symbols = have(&mut defs, SYMBOLS)?;
    let tail = |list: &mut Vec<String>| {
        list.push(FALLBACK.0.to_owned());
        if symbols {
            list.push(SYMBOLS.0.to_owned());
        }
    };
    for face in FACES {
        let mut list = Vec::new();
        if have(&mut defs, face)? {
            list.push(face.0.to_owned());
        }
        tail(&mut list);
        defs.families.insert(FontFamily::Name(face.0.into()), list);
    }
    // Chrome speaks Windows 11: Segoe UI Variable for text, Consolas where egui wants monospace.
    let mut proportional = vec!["segoe-var".to_owned()];
    tail(&mut proportional);
    defs.families.insert(FontFamily::Proportional, proportional);
    let mut mono = vec!["consolas".to_owned()];
    tail(&mut mono);
    defs.families.insert(FontFamily::Monospace, mono);
    // A family pointing at a face that failed to load would panic in egui; drop those names.
    for list in defs.families.values_mut() {
        list.retain(|n| defs.font_data.contains_key(n));
    }
    Ok(defs)
}
