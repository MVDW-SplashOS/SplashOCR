//! Another text in the place of what a picture says, such as its translation:
//! what is below the old one, and how the new one goes over its lines.

use crate::{joined_with, Line, Point, Quad, Spot, Text};
use std::ops::Range;

pub type Colour = [u8; 3];

/// Of a line: what is behind it, from its beginning to its end, each time
/// above and below; and the letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Colours {
    pub paper: Vec<[Colour; 2]>,
    pub ink: Colour,
}

/// Part of a line that is covered.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub line: usize,
    /// where it begins and ends along the line, from 0 to 1
    pub from: f64,
    pub to: f64,
    pub quad: Quad,
}

/// A paragraph, or what is selected of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    pub slots: Vec<Slot>,
    /// where new text goes: the slots, but one for all on the same row, and
    /// straight when they nearly are
    pub rows: Vec<Quad>,
}

/// The reader is off by a degree at times.
fn straight(q: Quad) -> Quad {
    let (dx, dy) = (q[1][0] - q[0][0], q[1][1] - q[0][1]);
    if dy.abs() > 0.035 * dx.abs() {
        return q;
    }
    let half = |a: usize, b: usize, k: usize| (q[a][k] + q[b][k]) / 2.0;
    let (l, r, t, b) = (half(0, 3, 0), half(1, 2, 0), half(0, 1, 1), half(2, 3, 1));
    [[l, t], [r, t], [r, b], [l, b]]
}

fn rows(slots: &[Slot]) -> Vec<Quad> {
    let mut out: Vec<Quad> = Vec::new();
    for s in slots {
        let line = |quad: Quad| Line { quad, text: Vec::new(), cells: Vec::new() };
        let next = line(s.quad);
        match out.last_mut() {
            Some(q) if line(*q).goes_on_near(&next) => {
                q[1] = s.quad[1];
                q[2] = s.quad[2];
            }
            _ => out.push(s.quad),
        }
    }
    out.into_iter().map(straight).collect()
}

fn middle(mut all: Vec<Colour>) -> Option<Colour> {
    let half = all.len().checked_sub(1)? / 2;
    Some([0, 1, 2].map(|k| {
        all.sort_unstable_by_key(|c| c[k]);
        all[half][k]
    }))
}

fn away(a: Colour, b: Colour) -> i32 {
    (0..3).map(|k| (a[k] as i32 - b[k] as i32).pow(2)).sum()
}

/// How bright it is, from 0 to 1, as contrast is measured.
fn bright(c: Colour) -> f64 {
    let part = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2])
}

fn contrast(a: Colour, b: Colour) -> f64 {
    let (a, b) = (bright(a), bright(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn colours(l: &Line, at: impl Fn(Point) -> Option<Colour>) -> Colours {
    let (long, high) = (l.length(), l.height());
    let n = (long / high / 2.0).round().clamp(1.0, 16.0) as usize;
    // just above and below the letters
    let side = |i: usize, from: f64| {
        let points = (0..12).flat_map(|k| [0.0, 0.06, 0.12].map(|v| l.place((i as f64 + (k as f64 + 0.5) / 12.0) / n as f64, from + v)));
        middle(points.filter_map(&at).collect())
    };
    let paper: Vec<[Option<Colour>; 2]> = (0..n).map(|i| [side(i, -0.12), side(i, 1.0)]).collect();
    let any = paper.iter().flatten().flatten().next().copied().unwrap_or([255; 3]);
    let paper: Vec<[Colour; 2]> = paper.into_iter().map(|[a, b]| [a.or(b).unwrap_or(any), b.or(a).unwrap_or(any)]).collect();
    // the letters: what differs most from that
    let across = (long / high * 24.0).clamp(24.0, 480.0) as usize;
    let mut inside: Vec<(i32, Colour)> = (0..across).flat_map(|i| (0..16).map(move |k| ((i as f64 + 0.5) / across as f64, 0.15 + 0.7 * k as f64 / 15.0))).filter_map(|(u, v)| {
        let c = at(l.place(u, v))?;
        // (or from what is beside it: it can change half way)
        let i = ((u * n as f64) as usize).min(n - 1);
        Some((paper[i.saturating_sub(1)..(i + 2).min(n)].iter().flatten().map(|p| away(c, *p)).min()?, c))
    }).collect();
    inside.sort_unstable_by_key(|c| std::cmp::Reverse(c.0));
    inside.truncate((inside.len() / 10).max(1));
    let below = middle(paper.iter().flatten().copied().collect()).unwrap_or(any);
    let ink = middle(inside.into_iter().map(|c| c.1).collect()).filter(|c| contrast(*c, below) >= 2.5);
    let plain = if contrast([0; 3], below) > contrast([255; 3], below) { [0; 3] } else { [255; 3] };
    Colours { paper, ink: ink.unwrap_or(plain) }
}

impl Text {
    /// The colours of each line, from the picture: 4 bytes a pixel, red first.
    pub fn colours(&self, width: usize, height: usize, rgba: &[u8]) -> Vec<Colours> {
        let at = |p: Point| {
            let (x, y) = (p[0].floor(), p[1].floor());
            if x < 0.0 || y < 0.0 || x >= width as f64 || y >= height as f64 {
                return None;
            }
            let i = (y as usize * width + x as usize) * 4;
            let p = rgba.get(i..i + 4)?;
            // (what is seen through is on white)
            let on = |v: u8| ((v as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8;
            Some([on(p[0]), on(p[1]), on(p[2])])
        };
        self.lines.iter().map(|l| colours(l, at)).collect()
    }

    /// The paragraphs between the two, and where they are.
    pub fn blocks(&self, a: Spot, b: Spot) -> Vec<Block> {
        let parts = self.parts(a, b).collect::<Vec<_>>();
        let slot = |(i, r): &(usize, Range<usize>)| {
            let l = &self.lines[*i];
            let (from, to) = l.cells[r.clone()].iter().fold((1.0f64, 0.0f64), |s, c| (s.0.min(c.0), s.1.max(c.1)));
            Slot { line: *i, from, to, quad: [l.place(from, 0.0), l.place(to, 0.0), l.place(to, 1.0), l.place(from, 1.0)] }
        };
        joined_with(self.said(&parts)).into_iter().map(|(text, of)| {
            let slots: Vec<Slot> = parts[of].iter().map(slot).collect();
            Block { text, rows: rows(&slots), slots }
        }).collect()
    }
}

/// What stays together when a text goes over several lines, and whether a
/// space comes after it.
pub fn pieces(text: &str) -> Vec<(String, bool)> {
    // (these are written without spaces)
    let dense = |c: char| matches!(c as u32, 0x3000..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef);
    let closing = |c: char| "、。，．！？：；）」』】》〉ー…".contains(c);
    let opening = |c: char| "（「『【《〈".contains(c);
    let mut out: Vec<(String, bool)> = Vec::new();
    for word in text.split_whitespace() {
        let mut last: Option<char> = None;
        for c in word.chars() {
            let cut = last.is_none_or(|l| (dense(c) || dense(l)) && !closing(c) && !opening(l));
            match out.last_mut().filter(|_| !cut) {
                Some(p) => p.0.push(c),
                None => out.push((c.into(), false)),
            }
            last = Some(c);
        }
        if let Some(p) = out.last_mut() {
            p.1 = true;
        }
    }
    out
}

/// A row of the new text.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub slot: usize,
    /// which one in its slot, and of how many
    pub at: (usize, usize),
    pub pieces: Range<usize>,
}

/// How large the letters are of the old text, in heights of its line.
const LARGE: f64 = 0.76;

/// Lets the pieces go over the slots (width, height): as large as the old text
/// was, or as fits. `widths`: of each piece, in letters of size 1, `space` of
/// a space. The size, and what comes where.
pub fn flow(pieces: &[(String, bool)], widths: &[f64], space: f64, slots: &[(f64, f64)]) -> (f64, Vec<Row>) {
    let low = slots.iter().map(|s| s.1).fold(f64::INFINITY, f64::min);
    let try_at = |size: f64| -> (bool, Vec<Row>) {
        let (mut out, mut next) = (Vec::new(), 0);
        for (slot, (w, h)) in slots.iter().enumerate() {
            let rows = ((h / size / 1.12) as usize).max(1);
            for row in 0..rows {
                let (from, mut x) = (next, 0.0);
                while next < pieces.len() && x + widths[next] * size <= *w {
                    x += (widths[next] + if pieces[next].1 { space } else { 0.0 }) * size;
                    next += 1;
                }
                if from < next {
                    out.push(Row { slot, at: (row, rows), pieces: from..next });
                }
            }
        }
        // (one row in a slot with room for more goes in the middle)
        for slot in 0..slots.len() {
            let used = out.iter().filter(|r| r.slot == slot).count();
            out.iter_mut().filter(|r| r.slot == slot).for_each(|r| r.at.1 = used);
        }
        (next == pieces.len(), out)
    };
    if !low.is_finite() || pieces.is_empty() {
        return (0.0, Vec::new());
    }
    let (mut small, mut large) = (low * 0.02, low * LARGE);
    let (fits, all) = try_at(large);
    if fits {
        return (large, all);
    }
    for _ in 0..16 {
        let size = (small + large) / 2.0;
        if try_at(size).0 { small = size } else { large = size }
    }
    (small, try_at(small).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> Text {
        // two lines of a paragraph, 100 × 20, and one far below
        let line = |t: &str, y: f64| {
            let n = t.chars().count() as f64;
            let at: Vec<f64> = (0..t.chars().count()).map(|i| (i as f64 + 0.5) / n).collect();
            serde_json::json!({"quad": [[10.0, y], [110.0, y], [110.0, y + 20.0], [10.0, y + 20.0]], "text": t, "at": at})
        };
        Text::parse(&serde_json::json!({"lines": [line("abcde-", 10.0), line("fghij ", 35.0), line("z", 100.0)]}).to_string()).unwrap()
    }

    #[test]
    fn paragraphs_and_places() {
        let b = text().blocks((0, 3), (2, 1));
        assert_eq!(b.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["defghij", "z"]);
        assert_eq!(b[0].slots.iter().map(|s| s.line).collect::<Vec<_>>(), [0, 1]);
        assert!((b[0].slots[0].from - 0.5).abs() < 1e-9 && b[0].slots[0].to == 1.0);
        assert!((b[0].slots[0].quad[0][0] - 60.0).abs() < 1e-9);
        assert_eq!(b[1].slots[0].quad[0], [10.0, 100.0]);
    }

    #[test]
    fn words_on_one_row() {
        let line = |t: &str, x: f64, y: f64, up: f64| serde_json::json!({"quad": [[x, y], [x + 40.0, y + up], [x + 40.0, y + 20.0 + up], [x, y + 20.0]], "text": t, "at": [0.25, 0.75]});
        let t = Text::parse(&serde_json::json!({"lines": [line("ab", 10.0, 10.0, 1.0), line("cd", 60.0, 12.0, 0.0), line("ef", 10.0, 36.0, 8.0), line("gh", 10.0, 100.0, 0.0), line("ij", 200.0, 100.0, 0.0), line("kl", 10.0, 125.0, 0.0)]}).to_string()).unwrap();
        let b = t.blocks((0, 0), (1, 2));
        assert_eq!((b.len(), b[0].slots.len(), b[0].rows.len()), (1, 2, 1));
        assert_eq!(b[0].rows[0], [[10.0, 11.0], [100.0, 11.0], [100.0, 31.0], [10.0, 31.0]]);
        // the next line is below the first of the two; a cell of a table is
        // for itself
        let all = t.blocks((0, 0), (5, 2));
        assert_eq!(all.iter().map(|b| (b.text.as_str(), b.rows.len())).collect::<Vec<_>>(), [("ab cd ef", 2), ("gh", 1), ("ij", 1), ("kl", 1)]);
        // slanted on purpose
        assert_eq!(t.blocks((2, 0), (2, 2))[0].rows[0], t.lines[2].quad);
    }

    #[test]
    fn a_line_that_was_found_lower() {
        let at: Vec<f64> = (0..10).map(|i| (i as f64 + 0.5) / 10.0).collect();
        let line = |t: &str, y: f64, w: f64, h: f64| serde_json::json!({"quad": [[80.0, y], [80.0 + w, y], [80.0 + w, y + h], [80.0, y + h]], "text": t, "at": at});
        let count = |w: f64| Text::parse(&serde_json::json!({"lines": [line("Das ist es", 255.0, 111.0, 23.0), line("gesperrt. ", 290.0, w, 33.0)]}).to_string()).unwrap().blocks((0, 0), (1, 10)).len();
        // letters as wide are of one paragraph, larger ones are not
        assert_eq!((count(115.0), count(160.0)), (1, 2));
    }

    #[test]
    fn colours_of_a_line() {
        // left dark, right light behind it; red letters in a third of it
        let (w, h) = (120, 130);
        let mut p = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let letters = (14..26).contains(&y) && x % 6 < 2;
                p.extend(if letters { [200, 0, 0, 255] } else if x < 60 { [20, 20, 40, 255] } else { [240, 240, 220, 255] });
            }
        }
        let c = &text().colours(w, h, &p)[0];
        assert_eq!((c.paper[0], *c.paper.last().unwrap()), ([[20, 20, 40]; 2], [[240, 240, 220]; 2]));
        assert_eq!(c.ink, [200, 0, 0]);
        // nothing to see there: something that can be read, also at the edge
        let c = &text().colours(20, 20, &[30, 30, 30, 255].repeat(400))[0];
        assert_eq!(c.ink, [255; 3]);
        assert_eq!(text().colours(0, 0, &[])[0].ink, [0; 3]);
    }

    #[test]
    fn over_the_lines() {
        let p = pieces("Hello  big world");
        assert_eq!(p, [("Hello".into(), true), ("big".into(), true), ("world".into(), true)]);
        let c: Vec<String> = pieces("「出口」は、A1番").into_iter().map(|p| p.0).collect();
        assert_eq!(c, ["「出", "口」", "は、", "A1", "番"]);
        let wide = |p: &[(String, bool)]| p.iter().map(|p| p.0.chars().count() as f64 * 0.5).collect::<Vec<_>>();
        // as large as the old one, over two lines
        let (size, rows) = flow(&p, &wide(&p), 0.25, &[(80.0, 20.0), (80.0, 20.0)]);
        assert_eq!(size, 20.0 * LARGE);
        assert_eq!(rows, [Row { slot: 0, at: (0, 1), pieces: 0..2 }, Row { slot: 1, at: (0, 1), pieces: 2..3 }]);
        // too long: smaller, and two rows in one line
        let (size, rows) = flow(&p, &wide(&p), 0.25, &[(36.0, 20.0)]);
        assert!(size < 10.0 && size > 6.0, "{size}");
        assert_eq!(rows.iter().map(|r| r.at).collect::<Vec<_>>(), [(0, 2), (1, 2)]);
        assert_eq!(rows.last().unwrap().pieces.end, 3);
        assert_eq!(flow(&[], &[], 0.2, &[(1.0, 1.0)]).1, []);
        assert_eq!(flow(&p, &wide(&p), 0.2, &[]).1, []);
    }
}
