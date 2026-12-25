//! What the lines say. There is a model for each kind of script; a few lines
//! tell which one fits the picture. Lines are read side by side.

use crate::find::{between, far};
use crate::{load, side_by_side, Line, Quad};
use image::RgbImage;
use rten::RunOptions;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::path::Path;

/// How high the models want a line, and the least and most they get along it.
const HEIGHT: usize = 48;
const SHORTEST: usize = 48;
const LONGEST: usize = 3200;
/// The lines that tell which script it is.
const TASTE: usize = 5;
/// Of those, the ones that tell whether a rarer script is worth more.
const FIRST_TASTE: usize = 2;
/// As sure as this, no other script is tried.
const CERTAIN: f32 = 0.93;
/// Latin with accents, and Chinese and Japanese (with plain Latin), are tried first.
const FIRST: [&str; 2] = ["latin", "east"];
const OTHERS: [&str; 6] = ["cyrillic", "korean", "arabic", "devanagari", "greek", "thai"];

pub struct Reader {
    model: rten::Model,
    /// by class; the first is "nothing"
    letters: Vec<String>,
    /// it writes from left to right what is read from the right
    from_right: bool,
}

impl Reader {
    pub fn new(models: &Path, name: &str) -> Result<Reader, String> {
        let path = models.join(name).with_extension("yml");
        let about = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut letters = vec![String::new()];
        letters.extend(alphabet(&about));
        letters.push(" ".into());
        Ok(Reader { model: load(models, name)?, letters, from_right: name == "arabic" })
    }

    pub fn read(&self, picture: &RgbImage, quad: &Quad, how: &RunOptions) -> Result<Line, String> {
        let input = strip(picture, quad);
        let out = self.model.run_one(input.view().into(), Some(how.clone())).map_err(|e| e.to_string())?;
        let out: NdTensor<f32, 3> = out.try_into().map_err(|_| "read: another kind of model".to_string())?;
        let out = out.slice(0);
        let [steps, classes] = out.shape();
        let best = (0..steps).map(|t| (0..classes).map(|c| (c, out[[t, c]])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0)));
        let (mut text, at, sure) = said(best, steps, |c| self.letters.get(c).map_or("", String::as_str));
        let mut at = at;
        if self.from_right {
            (text, at) = turned(&text, &at);
        }
        Ok(Line { quad: *quad, text, at, sure })
    }
}

/// `character_dict` of the model's description.
fn alphabet(about: &str) -> Vec<String> {
    let rest = about.split_once("character_dict:").map_or("", |r| r.1);
    rest.lines()
        .skip(1)
        .map_while(|l| l.strip_prefix("  - "))
        .map(|l| match l.strip_prefix('\'').and_then(|l| l.strip_suffix('\'')) {
            Some(quoted) => quoted.replace("''", "'"),
            None => l.to_string(),
        })
        .collect()
}

/// The line, cut out of the picture and made straight.
fn strip(picture: &RgbImage, q: &Quad) -> NdTensor<f32, 4> {
    let (along, down) = (far(q[0], q[1]).max(1.0), far(q[1], q[2]).max(1.0));
    let width = ((HEIGHT as f32 * along / down).ceil() as usize).clamp(SHORTEST, LONGEST);
    // more than one pixel goes into one: take a few of them
    let few = |from: f32, to: usize| ((from / to as f32).ceil() as usize).clamp(1, 4);
    let (nx, ny) = (few(along, width), few(down, HEIGHT));
    let (w, h) = (picture.width() as f32 - 1.0, picture.height() as f32 - 1.0);
    let pixel = |x: f32, y: f32| -> [f32; 3] {
        let (x, y) = ((x - 0.5).clamp(0.0, w), (y - 0.5).clamp(0.0, h));
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |x: f32, y: f32| picture.get_pixel(x.min(w) as u32, y.min(h) as u32).0;
        let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        [0, 1, 2].map(|i| (a[i] as f32 * (1.0 - fx) + b[i] as f32 * fx) * (1.0 - fy) + (c[i] as f32 * (1.0 - fx) + d[i] as f32 * fx) * fy)
    };
    let mut out = NdTensor::zeros([1, 3, HEIGHT, width]);
    for y in 0..HEIGHT {
        for x in 0..width {
            let mut sum = [0.0; 3];
            for j in 0..ny {
                for i in 0..nx {
                    let [px, py] = between(q, (x as f32 + (i as f32 + 0.5) / nx as f32) / width as f32, (y as f32 + (j as f32 + 0.5) / ny as f32) / HEIGHT as f32);
                    let p = pixel(px, py);
                    (0..3).for_each(|k| sum[k] += p[k]);
                }
            }
            for c in 0..3 {
                out[[0, c, y, x]] = sum[2 - c] / (nx * ny) as f32 / 127.5 - 1.0;
            }
        }
    }
    out
}

/// From the best class of every step: one letter for the same class again and
/// again, none for class 0. With the middle of each letter, and how sure it is.
fn said<'a>(best: impl Iterator<Item = (usize, f32)>, steps: usize, letter: impl Fn(usize) -> &'a str) -> (String, Vec<f32>, f32) {
    // class, first and last step, sure
    let mut runs: Vec<(usize, usize, usize, f32)> = Vec::new();
    for (t, (class, p)) in best.enumerate() {
        match runs.last_mut() {
            Some(r) if r.0 == class && r.2 + 1 == t => {
                r.2 = t;
                r.3 = r.3.max(p);
            }
            _ => runs.push((class, t, t, p)),
        }
    }
    let (mut text, mut at, mut sum, mut n) = (String::new(), vec![], 0.0, 0.0f32);
    for (class, from, to, p) in runs.into_iter().filter(|r| r.0 != 0) {
        for c in letter(class).chars() {
            text.push(c);
            at.push((from + to + 1) as f32 / 2.0 / steps as f32);
        }
        sum += p;
        n += 1.0;
    }
    (text, at, sum / n.max(1.0))
}

/// Arabic comes in the order of the picture; numbers and Latin words in it are
/// already right.
fn turned(text: &str, at: &[f32]) -> (String, Vec<f32>) {
    let all: Vec<(char, f32)> = text.chars().zip(at.iter().copied()).collect();
    let forward = |c: char| c.is_ascii_alphanumeric() || " :*./%+-".contains(c);
    let mut parts: Vec<Vec<(char, f32)>> = Vec::new();
    let mut was = false;
    for c in all {
        let is = forward(c.0) && (c.0 != ' ' || was);
        match parts.last_mut() {
            Some(p) if is && was => p.push(c),
            _ => parts.push(vec![c]),
        }
        was = is;
    }
    let mut out = Vec::new();
    for mut p in parts.into_iter().rev() {
        // the space behind such a word goes before it
        let spaces = p.iter().rev().take_while(|c| c.0 == ' ').count();
        if spaces < p.len() {
            p.rotate_right(spaces);
        }
        out.extend(p);
    }
    out.into_iter().unzip()
}

/// A line that can hardly be read may be upside down.
fn either_way(reader: &Reader, picture: &RgbImage, q: &Quad, how: &RunOptions) -> Result<Line, String> {
    let line = reader.read(picture, q, how)?;
    if line.sure >= CERTAIN {
        return Ok(line);
    }
    let other = reader.read(picture, &[q[2], q[3], q[0], q[1]], how)?;
    Ok(if other.sure > line.sure + 0.05 { other } else { line })
}

/// All lines, with the model that knows their script.
pub fn lines(picture: &RgbImage, quads: &[Quad], models: &Path) -> Result<Vec<Line>, String> {
    // the longest lines tell the most
    let mut by_length: Vec<usize> = (0..quads.len()).collect();
    let long = |i: usize| far(quads[i][0], quads[i][1]) / far(quads[i][1], quads[i][2]).max(1.0);
    by_length.sort_by(|a, b| long(*b).total_cmp(&long(*a)));
    let (taste, others) = by_length.split_at(TASTE.min(quads.len()));
    let how_well = |read: &[Line]| {
        let (mut sum, mut n) = (0.0, 0.0f32);
        for (l, i) in read.iter().zip(taste) {
            // what it passes over counts too: the least there can be in a
            // line this long, widely spaced
            let read = l.text.chars().filter(|c| !c.is_whitespace()).count() as f32;
            sum += l.sure * read;
            n += read.max(long(*i) * 0.6).max(1.0);
        }
        sum / n.max(1.0)
    };
    // these lines of the taste, by each of the readers
    let some = |readers: &[Reader], of: std::ops::Range<usize>| -> Result<Vec<Vec<Line>>, String> {
        let n = of.len();
        let mut read = side_by_side(readers.len() * n, |i, how| either_way(&readers[i / n], picture, &quads[taste[of.start + i % n]], how)).into_iter();
        readers.iter().map(|_| read.by_ref().take(n).collect()).collect()
    };
    let mut best: Option<(f32, Reader, Vec<Line>)> = None;
    for group in [&FIRST[..], &OTHERS[..]] {
        let mut readers = side_by_side(group.len(), |i, _| Reader::new(models, group[i])).into_iter().collect::<Result<Vec<_>, _>>()?;
        // letters that are hard to read are more often Latin than another
        // script: who does no better with the first lines gets no more of them
        let few = if best.is_some() { FIRST_TASTE.min(taste.len()) } else { taste.len() };
        let mut read = some(&readers, 0..few)?;
        if let Some(b) = best.as_ref().filter(|_| few < taste.len()) {
            let least = how_well(&b.2[..few]) - 0.1;
            let (r, l): (Vec<_>, Vec<_>) = readers.into_iter().zip(read).filter(|(_, l)| how_well(l) > least).unzip();
            (readers, read) = (r, l);
            for (l, more) in read.iter_mut().zip(some(&readers, few..taste.len())?) {
                l.extend(more);
            }
        }
        for (reader, read) in readers.into_iter().zip(read) {
            let well = how_well(&read);
            // the one before is kept when it is nearly as good
            if best.as_ref().is_none_or(|b| well > b.0 + 0.02) {
                best = Some((well, reader, read));
            }
        }
        if best.as_ref().is_some_and(|b| b.0 >= CERTAIN) {
            break;
        }
    }
    let Some((_, reader, mut read)) = best else { return Ok(vec![]) };
    for l in side_by_side(others.len(), |i, how| either_way(&reader, picture, &quads[others[i]], how)) {
        read.push(l?);
    }
    // back in the order they came in
    let mut all: Vec<(usize, Line)> = by_length.iter().copied().zip(read).collect();
    all.sort_by_key(|l| l.0);
    Ok(all.into_iter().map(|l| l.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        assert_eq!(alphabet("x:\n  character_dict:\n  - '0'\n  - ''''\n  - a\n  - \u{e9}\nmore: 1\n"), ["0", "'", "a", "\u{e9}"]);
        let steps = [0, 1, 1, 0, 1, 2, 2, 0, 3, 0];
        let (text, at, sure) = said(steps.iter().map(|c| (*c, 0.9)), 10, |c| ["", "l", "o", " "][c]);
        assert_eq!(text, "llo ");
        assert_eq!(at, [0.2, 0.45, 0.6, 0.85]);
        assert!((sure - 0.9).abs() < 1e-6);
    }

    #[test]
    fn from_the_right() {
        let (text, at) = turned("2026 ج ب", &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8]);
        assert_eq!(text, "ب ج 2026");
        assert_eq!(at[0], 0.8);
        assert_eq!(at[7], 0.4);
    }
}
