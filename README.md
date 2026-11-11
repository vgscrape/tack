# Tack

Sticky notes for Windows, in Rust and egui. Each note is its own frameless window on one of
sixteen papers: Sticky, Index card, Legal pad, Engineering pad, Kraft tag, Receipt, Chalkboard,
Blueprint, Terminal, File folder, Washi tape, Napkin, Phone message, Carbon copy, Tracing paper
and Aero glass. Notes have checklists, bullets, bold/italic/underline/strike, reminders, snapping,
a searchable list with a 30-day trash, a tray icon and global shortcuts (Ctrl+Alt+N new note,
Ctrl+Alt+S bring notes forward).

## Build

Needs the `x86_64-pc-windows-gnullvm` target and its MinGW component; `.cargo/config.toml` builds
for it with `rust-lld`, so no Visual Studio or MinGW install is needed.

```
rustup target add x86_64-pc-windows-gnullvm
rustup component add rust-mingw --target x86_64-pc-windows-gnullvm
cargo run
cargo test
```

## Install

```
powershell -ExecutionPolicy Bypass -File install.ps1
```

Builds a release, copies it to `%LOCALAPPDATA%\Programs\Tack` and adds Desktop and Start menu
shortcuts. `-Uninstall` takes it all away again; notes stay in `%APPDATA%\Tack`.

## Flags

- `tack --snap <folder>` renders every paper and the notes list to PNGs, offscreen, and exits 1
  listing any paper that isn't there or paints past its window's edge. With `cargo test`, this is
  the headless check.
- `tack --icon <file.ico>` writes the app icon.
- `TACK_DATA=<folder>` keeps notes somewhere other than `%APPDATA%\Tack` (for testing).
- `TACK_TRACE=1` logs window events to stderr.
