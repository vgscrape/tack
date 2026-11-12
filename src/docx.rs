//! "Save as document": one note as a Word file. A .docx is a zip of a few XML parts, so it's
//! written by hand rather than through a document library: images first, as on the note, then the
//! text with its bold, italic, underline, strikethrough, checkboxes, bullets and links, in the
//! paper's own font. Ink and paper colours stay behind, since a dark pad's light pen would vanish
//! on a white page.
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::markup::{self, Kind};
use crate::model::Note;
use crate::{fonts, pics};

/// Widest an image gets: 6 inches, inside the text column of both A4 and Letter at Word's
/// default 1 inch margins.
const MAX_WIDTH_EMU: u64 = 6 * 914_400;
/// Tallest an image gets: 4 inches, so a portrait shot and a landscape one share a page instead of
/// the first page holding one picture and white space.
const MAX_HEIGHT_EMU: u64 = 4 * 914_400;
/// Word measures images in EMUs; a screen pixel at 96 dpi is 9525 of them.
const EMU_PER_PX: u64 = 9525;
const LINK_BLUE: &str = "0563C1";

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const REL_LINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// Writes `note` to `path`. Images whose files have gone are left out; returns how many.
pub fn write(path: &Path, note: &Note, dir: &Path) -> io::Result<usize> {
    let look = note.style.look(note.tint.as_deref());
    let font = fonts::word_name(look.face);
    // Word sizes text in half-points; egui's points are pixels, three quarters of a point.
    let half_points = (look.size * 1.5).round() as u32;

    let mut body = String::new();
    let mut rels = Vec::new();
    let mut media = Vec::new();
    let mut missing = 0;
    for pic in &note.images {
        let ext = Path::new(&pic.file).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let bytes = match (ext.as_str(), fs::read(dir.join(pics::DIR).join(&pic.file))) {
            ("png" | "jpg" | "jpeg", Ok(b)) => b,
            (_, Err(e)) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {
                missing += 1;
                continue;
            }
        };
        let n = media.len() + 1;
        let id = format!("rIdImg{n}");
        let name = format!("media/image{n}.{ext}");
        let (w, h) = (u64::from(pic.w), u64::from(pic.h));
        let scale_px = (w * EMU_PER_PX).min(MAX_WIDTH_EMU).min(MAX_HEIGHT_EMU * w / h);
        let (cx, cy) = (scale_px, scale_px * h / w);
        let _ = write!(
            body,
            r#"<w:p><w:pPr><w:spacing w:after="160"/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="Image {n}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="image{n}.{ext}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        );
        rels.push(format!(r#"<Relationship Id="{id}" Type="{REL_IMAGE}" Target="{name}"/>"#));
        media.push((format!("word/{name}"), bytes));
    }

    let base = format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/><w:sz w:val="{half_points}"/>"#);
    let text = note.text.trim_end_matches('\n');
    for line in if text.is_empty() { Vec::new() } else { text.split('\n').collect() } {
        let kind = markup::kind_of(line);
        let content = &line[line.char_indices().nth(kind.prefix_chars()).map_or(line.len(), |(b, _)| b)..];
        // Tight like the note, with just enough air that a checklist reads as separate items.
        body.push_str(r#"<w:p><w:pPr><w:spacing w:after="60" w:line="264" w:lineRule="auto"/>"#);
        let lead = match kind {
            Kind::Check(false) => Some("☐ "),
            Kind::Check(true) => Some("☑ "),
            Kind::Bullet => Some("• "),
            Kind::Plain => None,
        };
        if lead.is_some() {
            // Hanging, so a wrapped item lines up under its words rather than under the box.
            body.push_str(r#"<w:ind w:left="340" w:hanging="340"/>"#);
        }
        body.push_str("</w:pPr>");
        if let Some(lead) = lead {
            run(&mut body, &base, "", lead);
        }
        for (a, b, f) in markup::spans(content) {
            if f.marker {
                continue;
            }
            let mut props = String::new();
            for (on, tag) in [(f.bold, "<w:b/>"), (f.italic, "<w:i/>"), (f.strike, "<w:strike/>")] {
                if on {
                    props.push_str(tag);
                }
            }
            if f.url {
                let id = format!("rIdLink{}", rels.len() + 1);
                rels.push(format!(r#"<Relationship Id="{id}" Type="{REL_LINK}" Target="{}" TargetMode="External"/>"#, escape(&content[a..b])));
                let _ = write!(body, r#"<w:hyperlink r:id="{id}">"#);
                run(&mut body, &base, &format!(r#"{props}<w:color w:val="{LINK_BLUE}"/><w:u w:val="single"/>"#), &content[a..b]);
                body.push_str("</w:hyperlink>");
            } else {
                if f.underline {
                    props.push_str(r#"<w:u w:val="single"/>"#);
                }
                run(&mut body, &base, &props, &content[a..b]);
            }
        }
        body.push_str("</w:p>");
    }

    let document = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W_NS}><w:body>{body}</w:body></w:document>"#);
    let document_rels = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{REL_NS}">{}</Relationships>"#, rels.concat());
    let types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpg" ContentType="image/jpeg"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let package_rels = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#);

    // Written beside the target and renamed over it, so a failed export never leaves half a file
    // where an earlier good one was.
    let tmp = path.with_extension("docx.part");
    let result = (|| -> zip::result::ZipResult<()> {
        let mut zip = ZipWriter::new(io::BufWriter::new(fs::File::create(&tmp)?));
        let xml = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        // PNG and JPEG are compressed already; deflating them again only costs time.
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, text) in [("[Content_Types].xml", types), ("_rels/.rels", &package_rels), ("word/document.xml", &document), ("word/_rels/document.xml.rels", &document_rels)] {
            zip.start_file(name, xml)?;
            zip.write_all(text.as_bytes())?;
        }
        for (name, bytes) in &media {
            zip.start_file(name.as_str(), stored)?;
            zip.write_all(bytes)?;
        }
        zip.finish()?.flush()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(io::Error::other(e));
    }
    fs::rename(&tmp, path)?;
    Ok(missing)
}

fn run(out: &mut String, base: &str, props: &str, text: &str) {
    let _ = write!(out, r#"<w:r><w:rPr>{base}{props}</w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#, escape(text));
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A name for the saved file from the note's title, without the characters Windows forbids.
pub fn file_name(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c) && !c.is_control()).take(60).collect();
    let clean = clean.trim().trim_end_matches('.');
    format!("{}.docx", if clean.is_empty() { "Tack note" } else { clean })
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;
    use crate::model::Pic;
    use crate::styles::Style;

    fn part(path: &Path, name: &str) -> Vec<u8> {
        let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        let mut out = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn a_note_with_an_image_becomes_a_word_file() {
        let d = std::env::temp_dir().join(format!("tack-docx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let wide = pics::import_rgba(&d, 1200, 600, vec![200; 1200 * 600 * 4], 1).unwrap();
        let mut note = Note::blank(1, Style::Sticky, None);
        note.text = "**Ridge & walk**\n[x] Tide <table>\n• See https://example.org/x.\nplain __under__".into();
        note.images = vec![wide.clone(), Pic { file: "gone.png".into(), w: 10, h: 10 }];
        let out = d.join("note.docx");
        assert_eq!(write(&out, &note, &d).unwrap(), 1, "the missing image is counted, not fatal");

        let doc = String::from_utf8(part(&out, "word/document.xml")).unwrap();
        assert!(doc.contains(r#"<w:b/></w:rPr><w:t xml:space="preserve">Ridge &amp; walk</w:t>"#));
        assert!(doc.contains("☑ ") && doc.contains("Tide &lt;table&gt;"));
        assert!(doc.contains(r#"<w:u w:val="single"/></w:rPr><w:t xml:space="preserve">under</w:t>"#));
        assert!(!doc.contains("**") && !doc.contains("__"), "markers stay out");
        assert!(doc.contains(r#"w:ascii="Segoe UI Variable Text""#), "the Sticky pad's face");
        // 1200px is wider than the page, so it's capped and keeps its 2:1 shape.
        assert!(doc.contains(&format!(r#"cx="{MAX_WIDTH_EMU}" cy="{}""#, MAX_WIDTH_EMU / 2)));
        assert_eq!(doc.matches("<w:drawing>").count(), 1);
        let tall = Pic { file: "tall.png".into(), w: 300, h: 900 };
        fs::copy(d.join(pics::DIR).join(&wide.file), d.join(pics::DIR).join("tall.png")).unwrap();
        note.images = vec![tall];
        write(&out, &note, &d).unwrap();
        let doc = String::from_utf8(part(&out, "word/document.xml")).unwrap();
        assert!(doc.contains(&format!(r#"cx="{}" cy="{MAX_HEIGHT_EMU}""#, MAX_HEIGHT_EMU / 3)), "a tall image is capped by height");
        let rels = String::from_utf8(part(&out, "word/_rels/document.xml.rels")).unwrap();
        assert!(rels.contains(r#"Target="https://example.org/x" TargetMode="External""#), "trailing full stop left out of the link");
        assert_eq!(part(&out, "word/media/image1.png"), fs::read(d.join(pics::DIR).join(&wide.file)).unwrap());
        assert!(!d.join("note.docx.part").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn file_names_come_from_the_title() {
        assert_eq!(file_name("Shopping: Sat/Sun?"), "Shopping SatSun.docx");
        assert_eq!(file_name("  ...  "), "Tack note.docx");
        assert_eq!(file_name(""), "Tack note.docx");
    }
}
