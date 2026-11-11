//! Images on notes, as files. A dropped or pasted image is copied into the data folder's
//! images/ (so the note doesn't depend on the original staying where it was), turned upright by
//! its EXIF orientation and shrunk to at most `MAX_SIDE`; a note keeps only the file's name.
use std::io::Cursor;
use std::path::Path;
use std::{fs, io};

use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::model::{self, Pic, Store};

pub const DIR: &str = "images";
/// Long side of a stored image: sharp on a note as wide as a 1080p screen, and a texture every
/// GPU takes.
pub const MAX_SIDE: u32 = 2048;
const JPEG_QUALITY: u8 = 88;
/// What's offered when files are dragged over a note; anything else gets "Images only".
const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "bmp", "webp"];

pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Copies an image file into `dir`/images. The format comes from the file's bytes, not its name.
pub fn import_file(dir: &Path, src: &Path, now: i64) -> Result<Pic, String> {
    let bytes = fs::read(src).map_err(|e| e.to_string())?;
    let reader = ImageReader::new(Cursor::new(&bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let format = reader.format().ok_or("not an image Tack can read")?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    // Photos stay JPEG; screenshots and anything with transparency are saved losslessly.
    let photo = format == ImageFormat::Jpeg;
    store(dir, img, photo, now).map_err(|e| e.to_string())
}

/// Stores a pasted image (straight RGBA, as the clipboard gives it).
pub fn import_rgba(dir: &Path, w: u32, h: u32, rgba: Vec<u8>, now: i64) -> io::Result<Pic> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| io::Error::other("clipboard image has the wrong size"))?;
    store(dir, DynamicImage::ImageRgba8(img), false, now)
}

fn store(dir: &Path, img: DynamicImage, photo: bool, now: i64) -> io::Result<Pic> {
    let img = if img.width().max(img.height()) > MAX_SIDE { img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::CatmullRom) } else { img };
    let folder = dir.join(DIR);
    fs::create_dir_all(&folder)?;
    let file = format!("{}.{}", model::new_id(now), if photo { "jpg" } else { "png" });
    let mut out = io::BufWriter::new(fs::File::create(folder.join(&file))?);
    if photo {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&img.to_rgb8()).map_err(io::Error::other)?;
    } else {
        img.to_rgba8().write_to(&mut out, ImageFormat::Png).map_err(io::Error::other)?;
    }
    Ok(Pic { file, w: img.width(), h: img.height() })
}

/// Decodes a stored image to straight RGBA for a texture.
pub fn load(dir: &Path, pic: &Pic) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::open(dir.join(DIR).join(&pic.file)).map_err(|e| e.to_string())?.to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

/// Deletes stored images that no note uses, in the notes or in any backup (a restore may bring a
/// note back). Returns how many went.
pub fn sweep(dir: &Path, store: &Store, now: i64) -> io::Result<usize> {
    let folder = dir.join(DIR);
    if !folder.exists() {
        return Ok(0);
    }
    let mut used: std::collections::HashSet<String> = store.notes.iter().flat_map(|n| n.images.iter().map(|p| p.file.clone())).collect();
    for backup in model::backups_in(dir)? {
        // An unreadable backup can't be restored either, so it keeps nothing alive.
        if let Ok(b) = fs::read_to_string(&backup).map_err(|e| e.to_string()).and_then(|t| model::parse(&t, now).map_err(|e| e.to_string())) {
            used.extend(b.notes.iter().flat_map(|n| n.images.iter().map(|p| p.file.clone())));
        }
    }
    let mut gone = 0;
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() && !used.contains(&name) {
            fs::remove_file(entry.path())?;
            gone += 1;
        }
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;
    use crate::styles::Style;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tack-pics-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: &Path, w: u32, h: u32, format: ImageFormat) {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        img.save_with_format(path, format).unwrap();
    }

    #[test]
    fn big_images_shrink_and_photos_stay_jpeg() {
        let d = temp("import");
        write(&d.join("wide.png"), 3000, 1000, ImageFormat::Png);
        write(&d.join("photo.JPG"), 800, 600, ImageFormat::Jpeg);
        let wide = import_file(&d, &d.join("wide.png"), 1).unwrap();
        assert_eq!((wide.w, wide.h), (2048, 683));
        assert!(wide.file.ends_with(".png"));
        let photo = import_file(&d, &d.join("photo.JPG"), 2).unwrap();
        assert_eq!((photo.w, photo.h), (800, 600));
        assert!(photo.file.ends_with(".jpg"));
        let (w, h, rgba) = load(&d, &photo).unwrap();
        assert_eq!((w, h, rgba.len()), (800, 600, 800 * 600 * 4));
        fs::write(d.join("fake.png"), "not an image").unwrap();
        assert!(import_file(&d, &d.join("fake.png"), 3).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn sweep_keeps_what_notes_or_backups_use() {
        let d = temp("sweep");
        let pasted = |n: i64| import_rgba(&d, 2, 2, vec![255; 16], n).unwrap();
        let (kept, backed_up, orphan) = (pasted(1), pasted(2), pasted(3));
        let mut old = Note::blank(10, Style::Sticky, None);
        old.images = vec![backed_up.clone()];
        model::save(&d, &Store { notes: vec![old], ..Default::default() }, 10).unwrap();
        // A second save on a later day moves the first file into backups/.
        let mut note = Note::blank(10, Style::Sticky, None);
        note.images = vec![kept.clone()];
        let store = Store { notes: vec![note], ..Default::default() };
        model::save(&d, &store, 10 + 2 * model::DAY_MS).unwrap();
        assert_eq!(sweep(&d, &store, 10 + 2 * model::DAY_MS).unwrap(), 1);
        let left = |p: &Pic| d.join(DIR).join(&p.file).exists();
        assert!(left(&kept) && left(&backed_up) && !left(&orphan));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn only_image_files_are_offered() {
        assert!(is_image(Path::new("a/Shot.PNG")));
        assert!(is_image(Path::new("b.webp")));
        assert!(!is_image(Path::new("notes.txt")));
        assert!(!is_image(Path::new("noext")));
    }
}
