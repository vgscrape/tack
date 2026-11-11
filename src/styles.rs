//! The sixteen note styles: each is a piece of real stationery with its own paper, ink, hand and
//! ruling. This file holds the numbers; `paint.rs` draws the parts that make each one itself.
use egui::Color32;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Style {
    Sticky,
    Index,
    Legal,
    Graph,
    Kraft,
    Receipt,
    Chalk,
    Blueprint,
    Terminal,
    Manila,
    Washi,
    Napkin,
    Phone,
    Carbon,
    Vellum,
    Aero,
}

pub const ALL: [Style; 16] = [
    Style::Sticky,
    Style::Index,
    Style::Legal,
    Style::Graph,
    Style::Kraft,
    Style::Receipt,
    Style::Chalk,
    Style::Blueprint,
    Style::Terminal,
    Style::Manila,
    Style::Washi,
    Style::Napkin,
    Style::Phone,
    Style::Carbon,
    Style::Vellum,
    Style::Aero,
];

pub struct Tint {
    pub id: &'static str,
    pub name: &'static str,
    pub paper: Color32,
}

/// Six pastels, then the dark pad of each (black sticky notes are written on in white gel pen).
/// The picker lays them out in two rows, so each dark one sits under its light one.
const STICKY_TINTS: [Tint; 12] = [
    Tint { id: "yellow", name: "Yellow", paper: Color32::from_rgb(0xff, 0xf1, 0x85) },
    Tint { id: "mint", name: "Mint", paper: Color32::from_rgb(0xc9, 0xf2, 0xc7) },
    Tint { id: "sky", name: "Sky", paper: Color32::from_rgb(0xbf, 0xe3, 0xf7) },
    Tint { id: "rose", name: "Rose", paper: Color32::from_rgb(0xff, 0xc9, 0xde) },
    Tint { id: "orange", name: "Orange", paper: Color32::from_rgb(0xff, 0xcf, 0x8a) },
    Tint { id: "lilac", name: "Lilac", paper: Color32::from_rgb(0xdc, 0xcc, 0xf7) },
    Tint { id: "black", name: "Black", paper: Color32::from_rgb(0x25, 0x26, 0x2a) },
    Tint { id: "forest", name: "Forest", paper: Color32::from_rgb(0x23, 0x46, 0x3a) },
    Tint { id: "navy", name: "Navy", paper: Color32::from_rgb(0x1f, 0x35, 0x57) },
    Tint { id: "wine", name: "Wine", paper: Color32::from_rgb(0x5c, 0x21, 0x31) },
    Tint { id: "rust", name: "Rust", paper: Color32::from_rgb(0x7a, 0x35, 0x18) },
    Tint { id: "plum", name: "Plum", paper: Color32::from_rgb(0x45, 0x28, 0x4f) },
];

/// Sticky ink: graphite on light paper, white gel pen on dark.
const INK_DARK: Color32 = Color32::from_rgb(0x2b, 0x2a, 0x26);
const INK_LIGHT: Color32 = Color32::from_rgb(0xef, 0xec, 0xe3);

/// Aero glass comes in the six panels of the user's reference picture; `paint.rs` gives each its
/// own motif (wave, lime, orange, horizon, grapes, leaf).
const AERO_TINTS: [Tint; 6] = [
    Tint { id: "aqua", name: "Aqua", paper: Color32::from_rgb(0x8f, 0xd0, 0xf5) },
    Tint { id: "lime", name: "Lime", paper: Color32::from_rgb(0xa8, 0xe0, 0x7a) },
    Tint { id: "orange", name: "Orange", paper: Color32::from_rgb(0xff, 0xcc, 0x4d) },
    Tint { id: "sky", name: "Sky", paper: Color32::from_rgb(0x5f, 0xb2, 0xef) },
    Tint { id: "grape", name: "Grape", paper: Color32::from_rgb(0xc0, 0xb2, 0xf2) },
    Tint { id: "leaf", name: "Leaf", paper: Color32::from_rgb(0x9f, 0xdc, 0xb8) },
];

/// How a style shows **bold**. Variable faces get a heavier weight; faces with a bold file use it.
/// Handwriting faces have no bold at all, so bold there is what you'd do by hand: a highlighter
/// pass behind the words, or on a blackboard, a stick of coloured chalk.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bold {
    Weight(f32),
    Face(&'static str),
    Marker(Color32),
    Ink(Color32),
}

/// Everything about a style that isn't drawing code.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub paper: Color32,
    pub ink: Color32,
    pub rule: Option<Color32>,
    /// Font family name registered in `fonts.rs`.
    pub face: &'static str,
    pub size: f32,
    pub line: f32,
    /// `wght` and `wdth` for the variable faces; ignored by the others.
    pub weight: Option<f32>,
    pub width: Option<f32>,
    pub bold: Bold,
    pub tracking: f32,
    /// A second, soft pass of the text for chalk, phosphor and carbon ink.
    pub glow: Option<Color32>,
    pub radius: f32,
    /// Extra room at the body's left and right edges, for margins, frames and the tag's hole.
    pub inset_left: f32,
    pub inset_right: f32,
    /// Icons and controls, and their hover fill.
    pub chrome: Color32,
    pub hover: Color32,
    pub selection: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// A custom paper colour as stored in a note's tint: `#rrggbb`.
pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(rgb(v))
}

pub fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// WCAG relative luminance.
fn luminance(c: Color32) -> f32 {
    let lin = |u: u8| {
        let c = f32::from(u) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// Whichever of the two sticky inks reads better on `paper`, by WCAG contrast ratio, so any
/// colour picked by hand gets a legible pen.
pub fn ink_on(paper: Color32) -> Color32 {
    let contrast = |a: Color32, b: Color32| {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    };
    if contrast(paper, INK_DARK) >= contrast(paper, INK_LIGHT) { INK_DARK } else { INK_LIGHT }
}

impl Style {
    pub fn id(self) -> &'static str {
        match self {
            Style::Sticky => "sticky",
            Style::Index => "index",
            Style::Legal => "legal",
            Style::Graph => "graph",
            Style::Kraft => "kraft",
            Style::Receipt => "receipt",
            Style::Chalk => "chalk",
            Style::Blueprint => "blueprint",
            Style::Terminal => "terminal",
            Style::Manila => "manila",
            Style::Washi => "washi",
            Style::Napkin => "napkin",
            Style::Phone => "phone",
            Style::Carbon => "carbon",
            Style::Vellum => "vellum",
            Style::Aero => "aero",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Sticky => "Sticky",
            Style::Index => "Index card",
            Style::Legal => "Legal pad",
            Style::Graph => "Engineering pad",
            Style::Kraft => "Kraft tag",
            Style::Receipt => "Receipt",
            Style::Chalk => "Chalkboard",
            Style::Blueprint => "Blueprint",
            Style::Terminal => "Terminal",
            Style::Manila => "File folder",
            Style::Washi => "Washi tape",
            Style::Napkin => "Napkin",
            Style::Phone => "Phone message",
            Style::Carbon => "Carbon copy",
            Style::Vellum => "Tracing paper",
            Style::Aero => "Aero glass",
        }
    }

    pub fn from_id(id: &str) -> Option<Style> {
        ALL.into_iter().find(|s| s.id() == id)
    }

    pub fn tints(self) -> &'static [Tint] {
        match self {
            Style::Sticky => &STICKY_TINTS,
            Style::Aero => &AERO_TINTS,
            _ => &[],
        }
    }

    /// Whether the paper also takes any colour, stored as `#rrggbb`. Only Sticky: the other
    /// styles' colours are part of what the stationery is.
    pub fn mixes(self) -> bool {
        self == Style::Sticky
    }

    /// A known tint for this style (or a custom colour, where it mixes), else its first, else none.
    pub fn tint_for(self, tint: Option<&str>) -> Option<String> {
        let tints = self.tints();
        let first = tints.first()?;
        if self.mixes()
            && let Some(c) = tint.and_then(parse_hex)
        {
            return Some(hex(c));
        }
        Some(tints.iter().find(|t| Some(t.id) == tint).unwrap_or(first).id.to_owned())
    }

    /// The paper colour a tint gives this style.
    pub fn paper_of(self, tint: Option<&str>) -> Option<Color32> {
        let tints = self.tints();
        let custom = tint.filter(|_| self.mixes()).and_then(parse_hex);
        custom.or_else(|| tints.iter().find(|t| Some(t.id) == tint).or(tints.first()).map(|t| t.paper))
    }

    pub fn look(self, tint: Option<&str>) -> Look {
        let base = |paper: Color32, ink: Color32, face: &'static str, size: f32, line: f32, bold: Bold| Look {
            paper,
            ink,
            rule: None,
            face,
            size,
            line,
            weight: None,
            width: None,
            bold,
            tracking: 0.0,
            glow: None,
            radius: 2.0,
            inset_left: 0.0,
            inset_right: 0.0,
            chrome: with_alpha(ink, 0.72),
            hover: with_alpha(ink, 0.11),
            selection: with_alpha(ink, 0.2),
        };
        match self {
            Style::Sticky => {
                let paper = self.paper_of(tint).unwrap_or(STICKY_TINTS[0].paper);
                Look { weight: Some(400.0), radius: 1.0, ..base(paper, ink_on(paper), "segoe-var", 15.0, 22.0, Bold::Weight(700.0)) }
            }
            Style::Index => Look { rule: Some(rgb(0xa9c8e8)), ..base(rgb(0xfdfdfb), rgb(0x23262b), "ink-free", 17.0, 24.0, Bold::Marker(Color32::from_rgba_unmultiplied(255, 222, 51, 150))) },
            Style::Legal => Look {
                rule: Some(rgb(0x9dbccc)),
                inset_left: 30.0,
                ..base(rgb(0xfbf2a3), rgb(0x1f2a44), "segoe-print", 14.0, 24.0, Bold::Face("segoe-print-bold"))
            },
            Style::Graph => Look { weight: Some(400.0), ..base(rgb(0xeef3dd), rgb(0x2f3a2a), "bahnschrift", 14.5, 24.0, Bold::Weight(700.0)) },
            Style::Kraft => Look {
                weight: Some(500.0),
                width: Some(75.0),
                inset_left: 30.0,
                chrome: rgb(0x4a3220),
                ..base(rgb(0xc79f6c), rgb(0x3a2614), "bahnschrift", 16.0, 22.0, Bold::Weight(700.0))
            },
            Style::Receipt => Look { radius: 0.0, ..base(rgb(0xfbfbf7), rgb(0x3d3d3d), "consolas", 13.5, 20.0, Bold::Face("consolas-bold")) },
            Style::Chalk => Look {
                glow: Some(Color32::from_rgba_unmultiplied(238, 238, 228, 70)),
                radius: 3.0,
                inset_left: 4.0,
                inset_right: 4.0,
                selection: Color32::from_rgba_unmultiplied(238, 238, 228, 56),
                ..base(rgb(0x27352f), rgb(0xeeeee4), "ink-free", 17.0, 24.0, Bold::Ink(rgb(0xf2d76b)))
            },
            Style::Blueprint => Look {
                weight: Some(300.0),
                tracking: 0.45,
                radius: 0.0,
                selection: Color32::from_rgba_unmultiplied(234, 242, 255, 72),
                ..base(rgb(0x1f4f8f), rgb(0xeaf2ff), "bahnschrift", 14.5, 24.0, Bold::Weight(600.0))
            },
            Style::Terminal => Look {
                glow: Some(Color32::from_rgba_unmultiplied(125, 252, 155, 60)),
                radius: 10.0,
                selection: Color32::from_rgba_unmultiplied(125, 252, 155, 90),
                ..base(rgb(0x0b110c), rgb(0x7dfc9b), "consolas", 14.0, 20.0, Bold::Face("consolas-bold"))
            },
            // Courier New is a thin face; the glow pass thickens it into typewriter ink.
            Style::Manila => Look {
                glow: Some(Color32::from_rgba_unmultiplied(43, 38, 32, 120)),
                ..base(rgb(0xecd28f), rgb(0x2b2620), "courier", 14.5, 22.0, Bold::Face("courier-bold"))
            },
            Style::Washi => base(rgb(0xfffdf7), rgb(0x33302c), "segoe-print", 14.0, 24.0, Bold::Face("segoe-print-bold")),
            Style::Napkin => Look { inset_left: 4.0, inset_right: 4.0, ..base(rgb(0xfdfcf8), rgb(0x2142a8), "ink-free", 17.0, 23.0, Bold::Marker(Color32::from_rgba_unmultiplied(255, 120, 170, 110))) },
            Style::Phone => Look {
                rule: Some(Color32::from_rgba_unmultiplied(194, 58, 58, 76)),
                ..base(rgb(0xf8cdd3), rgb(0x26324f), "segoe-print", 14.0, 24.0, Bold::Face("segoe-print-bold"))
            },
            Style::Carbon => Look {
                weight: Some(400.0),
                glow: Some(Color32::from_rgba_unmultiplied(184, 196, 234, 40)),
                selection: Color32::from_rgba_unmultiplied(184, 196, 234, 64),
                ..base(rgb(0x1b2132), rgb(0xb8c4ea), "sitka", 15.0, 23.0, Bold::Weight(700.0))
            },
            Style::Vellum => Look {
                weight: Some(350.0),
                ..base(Color32::from_rgba_unmultiplied(246, 247, 244, 189), rgb(0x4a4d52), "segoe-var", 15.0, 22.0, Bold::Weight(650.0))
            },
            // Vista-era glass: dark ink with a white halo so it reads over gloss, bubbles and fruit.
            Style::Aero => {
                let t = AERO_TINTS.iter().find(|t| Some(t.id) == tint).unwrap_or(&AERO_TINTS[0]);
                Look {
                    weight: Some(450.0),
                    radius: 14.0,
                    glow: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 150)),
                    rule: (t.id == "aqua").then(|| Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
                    selection: Color32::from_rgba_unmultiplied(30, 111, 217, 72),
                    ..base(t.paper, rgb(0x12304a), "segoe-var", 15.0, 22.0, Bold::Weight(700.0))
                }
            }
        }
    }

    /// Height of the printed matter some papers carry between the header and the text.
    pub fn printed_height(self) -> f32 {
        match self {
            Style::Receipt => 24.0,
            Style::Phone => 46.0,
            _ => 0.0,
        }
    }

    /// The torn teeth along the receipt's bottom edge take this much of the paper.
    pub fn bottom_edge(self) -> f32 {
        match self {
            Style::Receipt => 7.0,
            Style::Chalk => 6.0,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_are_unique() {
        for s in ALL {
            assert_eq!(Style::from_id(s.id()), Some(s));
        }
        let mut ids: Vec<_> = ALL.iter().map(|s| s.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 16);
    }

    #[test]
    fn only_sticky_has_tints() {
        assert_eq!(Style::Sticky.tint_for(Some("mint")).as_deref(), Some("mint"));
        assert_eq!(Style::Sticky.tint_for(Some("plaid")).as_deref(), Some("yellow"));
        assert_eq!(Style::Receipt.tint_for(Some("mint")), None);
        assert_eq!(Style::Aero.tint_for(Some("grape")).as_deref(), Some("grape"));
        assert_eq!(Style::Aero.tint_for(Some("mint")).as_deref(), Some("aqua"));
    }

    #[test]
    fn sticky_takes_any_colour_and_others_do_not() {
        assert_eq!(Style::Sticky.tint_for(Some("#1F3557")).as_deref(), Some("#1f3557"));
        assert_eq!(Style::Sticky.tint_for(Some("#12345")).as_deref(), Some("yellow"));
        assert_eq!(Style::Sticky.tint_for(Some("#12345g")).as_deref(), Some("yellow"));
        assert_eq!(Style::Aero.tint_for(Some("#1f3557")).as_deref(), Some("aqua"));
        assert_eq!(Style::Sticky.look(Some("#1f3557")).paper, Color32::from_rgb(0x1f, 0x35, 0x57));
    }

    #[test]
    fn dark_papers_get_the_light_pen() {
        for t in &STICKY_TINTS[..6] {
            assert_eq!(Style::Sticky.look(Some(t.id)).ink, INK_DARK, "{}", t.name);
        }
        for t in &STICKY_TINTS[6..] {
            assert_eq!(Style::Sticky.look(Some(t.id)).ink, INK_LIGHT, "{}", t.name);
        }
        assert_eq!(ink_on(Color32::WHITE), INK_DARK);
        assert_eq!(ink_on(Color32::BLACK), INK_LIGHT);
    }
}
