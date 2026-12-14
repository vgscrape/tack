// Release builds are a GUI app with no console; debug builds keep one for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod docx;
mod fonts;
mod geometry;
mod gfx;
mod hub;
mod icon;
mod icons;
mod markup;
mod model;
mod note;
mod paint;
mod pics;
mod reminders;
mod snap;
mod spell;
mod styles;
mod win;

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => app::run(),
        ["--snap", dir] => snap::run(Path::new(dir)),
        ["--icon", path] => icon::write_ico(Path::new(path)).map_err(Into::into),
        _ => Err("usage: tack [--snap <folder> | --icon <file.ico>]".into()),
    };
    if let Err(e) = result {
        eprintln!("tack: {e}");
        // A release build has no console, so for the app the dialog is the only place the error
        // shows. The flags are for scripts, which a modal dialog would hang.
        if args.is_empty() {
            rfd::MessageDialog::new().set_title("Tack").set_description(e.to_string()).set_level(rfd::MessageLevel::Error).show();
        }
        std::process::exit(1);
    }
}
