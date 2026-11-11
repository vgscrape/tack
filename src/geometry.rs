//! Where notes go: snapping after a drag, placing new ones, lining them up. Rects are paper rects
//! in physical screen pixels, without the shadow margin the windows carry. Distances are passed in
//! already scaled for the monitor.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    fn right(&self) -> f64 {
        self.x + self.w
    }
    fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn center_in(&self, area: &Rect) -> bool {
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        cx >= area.x && cx <= area.right() && cy >= area.y && cy <= area.bottom()
    }
}

fn overlaps(a0: f64, a1: f64, b0: f64, b1: f64, slack: f64) -> bool {
    a0 < b1 + slack && a1 > b0 - slack
}

/// The smallest pull within reach, or 0.
fn nearest(candidates: &[f64], reach: f64) -> f64 {
    candidates.iter().copied().filter(|d| d.abs() <= reach).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0)
}

/// Pulls a dropped note's edges onto the work area's edges and onto its neighbours: beside them
/// with a gap, or lined up with their edges. Only neighbours sharing a row (or a column) count, so a
/// note across the screen doesn't tug at this one.
pub fn snap(rect: Rect, others: &[Rect], areas: &[Rect], reach: f64, gap: f64) -> (f64, f64) {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for a in areas {
        xs.extend([a.x - rect.x, a.right() - rect.right()]);
        ys.extend([a.y - rect.y, a.bottom() - rect.bottom()]);
    }
    for o in others {
        if overlaps(rect.y, rect.bottom(), o.y, o.bottom(), reach) {
            xs.extend([o.right() + gap - rect.x, o.x - gap - rect.right(), o.x - rect.x, o.right() - rect.right()]);
        }
        if overlaps(rect.x, rect.right(), o.x, o.right(), reach) {
            ys.extend([o.bottom() + gap - rect.y, o.y - gap - rect.bottom(), o.y - rect.y, o.bottom() - rect.bottom()]);
        }
    }
    (rect.x + nearest(&xs, reach), rect.y + nearest(&ys, reach))
}

/// Moves a rect fully inside an area when it fits, else pins its top-left inside.
pub fn clamp_into(rect: Rect, area: &Rect) -> Rect {
    let x = rect.x.min(area.right() - rect.w).max(area.x);
    let y = rect.y.min(area.bottom() - rect.h).max(area.y);
    Rect { x, y, ..rect }
}

/// A new note opens `step` down and right of `from`, stepping further while another note already
/// sits at that spot, so repeated new notes fan out instead of stacking exactly.
pub fn cascade(from: (f64, f64), size: (f64, f64), area: &Rect, taken: &[Rect], step: f64) -> Rect {
    let mut at = Rect::new(from.0 + step, from.1 + step, size.0, size.1);
    for i in 0..40 {
        at = clamp_into(at, area);
        if !taken.iter().any(|t| (t.x - at.x).abs() < 4.0 && (t.y - at.y).abs() < 4.0) {
            return at;
        }
        at.x += step;
        at.y += step;
        // Ran off the bottom-right: start the next fan from the area's top-left.
        if at.right() > area.right() || at.bottom() > area.bottom() {
            at.x = area.x + f64::from(i) * 6.0;
            at.y = area.y + f64::from(i) * 6.0;
        }
    }
    at
}

/// "Line up notes": columns down the right edge of the area, in the order given, wrapping left.
pub fn line_up(sizes: &[(f64, f64)], area: &Rect, gap: f64, margin: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut col_right = area.right() - margin;
    let mut y = area.y + margin;
    let mut col_width: f64 = 0.0;
    for &(w, h) in sizes {
        if y > area.y + margin && y + h > area.bottom() - margin {
            col_right -= col_width + gap;
            y = area.y + margin;
            col_width = 0.0;
        }
        out.push((col_right - w, y));
        y += h + gap;
        col_width = col_width.max(w);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0 };

    #[test]
    fn near_the_screen_edge_sticks_to_it() {
        assert_eq!(snap(Rect::new(6.0, 500.0, 200.0, 200.0), &[], &[AREA], 10.0, 8.0), (0.0, 500.0));
        assert_eq!(snap(Rect::new(1714.0, 835.0, 200.0, 200.0), &[], &[AREA], 10.0, 8.0), (1720.0, 840.0));
    }

    #[test]
    fn far_from_everything_stays_put() {
        let other = Rect::new(1200.0, 100.0, 200.0, 200.0);
        assert_eq!(snap(Rect::new(500.0, 400.0, 200.0, 200.0), &[other], &[AREA], 10.0, 8.0), (500.0, 400.0));
    }

    #[test]
    fn beside_another_keeps_a_gap_and_lines_up_the_top() {
        let other = Rect::new(300.0, 300.0, 200.0, 200.0);
        assert_eq!(snap(Rect::new(503.0, 306.0, 200.0, 200.0), &[other], &[AREA], 10.0, 8.0), (508.0, 300.0));
    }

    #[test]
    fn a_different_row_does_not_pull_sideways() {
        let other = Rect::new(300.0, 300.0, 200.0, 200.0);
        assert_eq!(snap(Rect::new(505.0, 700.0, 200.0, 200.0), &[other], &[AREA], 10.0, 8.0).0, 505.0);
    }

    #[test]
    fn clamp_keeps_a_note_on_screen() {
        assert_eq!(clamp_into(Rect::new(1900.0, -50.0, 200.0, 100.0), &AREA), Rect::new(1720.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn new_notes_fan_out() {
        let first = cascade((100.0, 100.0), (200.0, 200.0), &AREA, &[], 28.0);
        assert_eq!((first.x, first.y), (128.0, 128.0));
        let second = cascade((100.0, 100.0), (200.0, 200.0), &AREA, &[first], 28.0);
        assert_eq!((second.x, second.y), (156.0, 156.0));
    }

    #[test]
    fn line_up_fills_a_column_then_wraps_left() {
        let area = Rect::new(0.0, 0.0, 1000.0, 500.0);
        let spots = line_up(&[(200.0, 200.0), (200.0, 200.0), (150.0, 200.0)], &area, 8.0, 16.0);
        assert_eq!(spots, vec![(784.0, 16.0), (784.0, 224.0), (784.0 - 8.0 - 150.0, 16.0)]);
    }
}
