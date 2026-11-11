//! Tack's icon: a yellow sticky note pinned by a red tack, rasterised here so the tray, the
//! windows and the desktop shortcut share it without bundled image files. The note says what the
//! app is at 16px; the tack alone read as a recording light in the tray.

/// The Sticky paper's yellow and the chrome's tack red (DESIGN.md).
const PAPER: [f32; 3] = [1.0, 0.945, 0.522];
const TACK: [f32; 3] = [0.784, 0.255, 0.173];

/// Colour at (x, y) in a unit square, top layer first; `px` is one pixel in those units.
fn sample(x: f32, y: f32, px: f32) -> Option<[f32; 3]> {
    let disc = |cx: f32, cy: f32, r: f32| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= r;
    let (l, t, r, b) = (0.1, 0.17, 0.9, 0.94);
    let on_paper = x >= l && x <= r && y >= t && y <= b;
    // At least a pixel wide, so the note keeps its outline on a light taskbar.
    let edge = (0.035f32).max(px);
    let (hx, hy, hr) = (0.5, 0.25, 0.17);
    if disc(hx - 0.05, hy - 0.05, 0.045) {
        return Some([1.0, 0.9, 0.86]);
    }
    if disc(hx, hy, hr) {
        let d = ((x - (hx - 0.06)).powi(2) + (y - (hy - 0.06)).powi(2)).sqrt();
        let k = 1.0 - 0.3 * (d / (hr * 1.6)).clamp(0.0, 1.0);
        return Some([TACK[0] * k + 0.08, TACK[1] * k, TACK[2] * k]);
    }
    if !on_paper {
        return None;
    }
    let shade = |c: [f32; 3], k: f32| [c[0] * k, c[1] * k, c[2] * k];
    if x < l + edge || x > r - edge || y < t + edge || y > b - edge {
        return Some([0.8, 0.66, 0.22]);
    }
    if disc(hx + 0.035, hy + 0.05, hr) {
        return Some(shade(PAPER, 0.82));
    }
    // The curl at the bottom catches less light.
    let curl = ((y - (b - 0.16)) / 0.16).clamp(0.0, 1.0);
    Some(shade(PAPER, 1.0 - 0.1 * curl))
}

/// Straight RGBA, `size` × `size`, 4×4 supersampled.
pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = (px as f32 + (sx as f32 + 0.5) / 4.0) / s;
                    let y = (py as f32 + (sy as f32 + 0.5) / 4.0) / s;
                    if let Some([r, g, b]) = sample(x, y, 1.0 / s) {
                        acc[0] += r;
                        acc[1] += g;
                        acc[2] += b;
                        acc[3] += 1.0;
                    }
                }
            }
            let a = acc[3] / 16.0;
            let ch = |v: f32| if acc[3] > 0.0 { (v / acc[3] * 255.0).round().min(255.0) as u8 } else { 0 };
            out.extend_from_slice(&[ch(acc[0]), ch(acc[1]), ch(acc[2]), (a * 255.0).round() as u8]);
        }
    }
    out
}

fn png_bytes(size: u32) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().map_err(std::io::Error::other)?.write_image_data(&rgba(size)).map_err(std::io::Error::other)?;
    Ok(bytes)
}

/// A .ico with PNG images inside (fine for Windows Vista and later), for the desktop shortcut.
pub fn write_ico(path: &std::path::Path) -> std::io::Result<()> {
    let sizes = [16u32, 24, 32, 48, 64, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| png_bytes(s)).collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, img) in sizes.iter().zip(&images) {
        // A width or height of 0 in the directory means 256.
        let edge = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[edge, edge, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        out.extend_from_slice(img);
    }
    std::fs::write(path, out)
}
