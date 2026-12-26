//! Text in pictures, for apps: asks `splash-ocr` what a picture says, and
//! knows what is under the pointer, what is selected, and what that says.
//! The drawing is the app's own (they have different versions of GTK).

use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

mod cut;
mod over;
mod saved;
mod tongue;
pub use cut::{can_cut, Cut, Cutter};
pub use over::{flow, pieces, Block, Colour, Colours, Row, Slot};
pub use saved::{keep, kept, words, Moment};
pub use tongue::language;

const STOPPED: &str = "not wanted any longer";

pub type Point = [f64; 2];

/// Where the line starts at its top, ends at its top, and the same two at the
/// bottom, the end first.
pub type Quad = [Point; 4];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub quad: Quad,
    pub text: Vec<char>,
    /// for each character where it begins and ends along the line, 0 to 1
    cells: Vec<(f64, f64)>,
}

/// Before a character: which line, and which character of it.
pub type Spot = (usize, usize);

/// All the text in a picture, in the order it is read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub lines: Vec<Line>,
}

fn program() -> OsString {
    std::env::var_os("SPLASH_OCR").unwrap_or_else(|| "splash-ocr".into())
}

/// Whether this system can read pictures.
pub fn available() -> bool {
    runs(&program())
}

fn runs(p: &std::ffi::OsStr) -> bool {
    if std::path::Path::new(p).components().count() > 1 {
        return std::path::Path::new(p).is_file();
    }
    std::env::var_os("PATH").is_some_and(|all| std::env::split_paths(&all).any(|d| d.join(p).is_file()))
}

/// Pixels as a picture `read` takes: 4 bytes each, red first, no space between rows.
pub fn picture(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes();
    out.extend_from_slice(rgba);
    out
}

/// What the picture (a file's bytes, or [`picture`]) says. Takes a second or
/// so: not for the thread of the window.
pub fn read(picture: &[u8]) -> Result<Text, String> {
    read_while(picture, || true)
}

/// [`read`], but it stops (an error) once the picture is not `wanted` any
/// longer: another one is, and reading takes all processors.
pub fn read_while(picture: &[u8], wanted: impl Fn() -> bool + Sync) -> Result<Text, String> {
    read_as_told(picture, || if wanted() { Go::On } else { Go::Stop })
}

/// What a reader is to do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Go {
    On,
    /// Another picture goes first: it stands still, and goes on from there.
    Wait,
    Stop,
}

/// [`read`], for more pictures than one: `now` says all the time whether this
/// one is to go on.
pub fn read_as_told(picture: &[u8], now: impl Fn() -> Go + Sync) -> Result<Text, String> {
    read_in_steps(picture, false, now, None::<fn(Text, bool)>)
}

/// [`read_as_told`], which says first where there is text: `places` gets it as
/// a [`Text`] whose characters are only guessed places (all are spaces), so
/// that selecting can begin; and whether that is all of it, or more can be
/// found. `gentle`: nobody waits for it yet.
pub fn read_in_steps(picture: &[u8], gentle: bool, now: impl Fn() -> Go + Sync, mut places: Option<impl FnMut(Text, bool)>) -> Result<Text, String> {
    const OFTEN: Duration = Duration::from_millis(10);
    while now() == Go::Wait {
        std::thread::sleep(OFTEN);
    }
    let wanted = || now() != Go::Stop;
    if !wanted() {
        return Err(STOPPED.into());
    }
    let mut command = Command::new(program());
    if gentle {
        command.env("SPLASH_OCR_GENTLE", "1");
    }
    if places.is_some() {
        command.env("SPLASH_OCR_STEPS", "1");
    }
    let mut child = command
        .args(["--json", "-"])
        .env("SPLASH_OCR_PARENT", std::process::id().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "Reading text needs the package splash_ocr.".to_string(),
            _ => format!("splash-ocr: {e}"),
        })?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let done = AtomicBool::new(false);
    let (sent, said, why, status) = std::thread::scope(|s| {
        let all = |from: Option<&mut dyn Read>| {
            let mut out = Vec::new();
            from.map(|f| f.read_to_end(&mut out));
            out
        };
        // (each pipe by itself, or a full one would hold up the others)
        let sent = s.spawn(move || stdin.map(|mut i| i.write_all(picture)));
        let why = s.spawn(move || all({ stderr }.as_mut().map(|e| e as &mut dyn Read)));
        let status = s.spawn(|| {
            let mut still = false;
            while !done.load(Ordering::Relaxed) {
                let go = now();
                if go == Go::Stop {
                    let _ = child.kill();
                    break;
                }
                if still != (go == Go::Wait) {
                    still = !still;
                    // (it was not waited for yet, so the number is still its own)
                    unsafe { libc::kill(child.id() as i32, if still { libc::SIGSTOP } else { libc::SIGCONT }) };
                }
                std::thread::sleep(OFTEN);
            }
            child.wait()
        });
        let mut said = Vec::new();
        for line in stdout.map(|o| BufReader::new(o).split(b'\n')).into_iter().flatten().map_while(Result::ok) {
            match (line.strip_prefix(b"places "), &mut places) {
                (Some(l), Some(places)) => {
                    let quads = l.get(2..).and_then(|q| serde_json::from_slice::<Vec<Quad>>(q).ok());
                    quads.into_iter().for_each(|q| places(Text::places(&q), l[0] == b'1'));
                }
                _ => {
                    said.extend(line);
                    said.push(b'\n');
                }
            }
        }
        done.store(true, Ordering::Relaxed);
        (sent.join().ok().flatten(), said, why.join().unwrap_or_default(), status.join())
    });
    if !wanted() {
        return Err(STOPPED.into());
    }
    let status = status.map_err(|_| "splash-ocr was lost.".to_string())?.map_err(|e| format!("splash-ocr: {e}"))?;
    if !status.success() {
        let why = String::from_utf8_lossy(&why).trim().to_string();
        return Err(if why.is_empty() { "splash-ocr stopped.".into() } else { why });
    }
    if let Some(Err(e)) = sent {
        return Err(format!("splash-ocr: {e}"));
    }
    Text::parse(&String::from_utf8_lossy(&said)).ok_or_else(|| "splash-ocr gave another kind of answer.".into())
}

impl Text {
    /// Lines that are not read yet: as many spaces as there may be characters.
    fn places(quads: &[Quad]) -> Text {
        let line = |quad: &Quad| {
            let l = Line { quad: *quad, text: Vec::new(), cells: Vec::new() };
            let n = (l.length() / l.height() * 2.2).round().clamp(1.0, 400.0) as usize;
            let cell = |i: usize| (i as f64 / n as f64, (i + 1) as f64 / n as f64);
            Line { text: vec!['\u{a0}'; n], cells: (0..n).map(cell).collect(), ..l }
        };
        Text { lines: quads.iter().map(line).collect() }
    }

    pub fn parse(json: &str) -> Option<Text> {
        let v: Value = serde_json::from_str(json).ok()?;
        let line = |l: &Value| -> Option<Line> {
            let mut quad = Quad::default();
            for (i, p) in quad.iter_mut().enumerate() {
                *p = [l["quad"][i][0].as_f64()?, l["quad"][i][1].as_f64()?];
            }
            let text: Vec<char> = l["text"].as_str()?.chars().collect();
            // (`cells`: one that was kept)
            let cells = match l["cells"].as_array() {
                Some(all) => all.iter().map(|c| Some((c[0].as_f64()?, c[1].as_f64()?))).collect::<Option<Vec<_>>>()?,
                None => cells(&l["at"].as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?),
            };
            (cells.len() == text.len() && !text.is_empty()).then_some(Line { quad, text, cells })
        };
        Some(Text { lines: v["lines"].as_array()?.iter().map(line).collect::<Option<_>>()? })
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The line at this point of the picture.
    pub fn over(&self, p: Point) -> Option<usize> {
        self.lines.iter().position(|l| {
            let (u, v) = l.along(p);
            (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)
        })
    }

    /// The nearest place between two characters.
    pub fn near(&self, p: Point) -> Option<Spot> {
        let away = |l: &Line| {
            let (u, v) = l.along(p);
            let [x, y] = l.place(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
            (x - p[0]).hypot(y - p[1])
        };
        let (i, line) = self.lines.iter().enumerate().min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;
        Some((i, line.spot(line.along(p).0)))
    }

    /// The word at this point.
    pub fn word(&self, p: Point) -> Option<(Spot, Spot)> {
        let i = self.over(p)?;
        let line = &self.lines[i];
        let at = line.character(line.along(p).0);
        let k = kind(line.text[at]);
        let (mut from, mut to) = (at, at + 1);
        while k < 2 && from > 0 && kind(line.text[from - 1]) == k {
            from -= 1;
        }
        while k < 2 && to < line.text.len() && kind(line.text[to]) == k {
            to += 1;
        }
        Some(((i, from), (i, to)))
    }

    pub fn line(&self, p: Point) -> Option<(Spot, Spot)> {
        let i = self.over(p)?;
        Some(((i, 0), (i, self.lines[i].text.len())))
    }

    pub fn all(&self) -> Option<(Spot, Spot)> {
        let last = self.lines.len().checked_sub(1)?;
        Some(((0, 0), (last, self.lines[last].text.len())))
    }

    /// The parts of lines between the two, whichever comes first.
    fn parts(&self, a: Spot, b: Spot) -> impl Iterator<Item = (usize, std::ops::Range<usize>)> + '_ {
        let (a, b) = (a.min(b), a.max(b));
        self.lines.iter().enumerate().take(b.0 + 1).skip(a.0).filter_map(move |(i, l)| {
            let n = l.text.len();
            let from = if i == a.0 { a.1.min(n) } else { 0 };
            let to = if i == b.0 { b.1.min(n) } else { n };
            (from < to).then_some((i, from..to))
        })
    }

    /// What lies between them, a line for each; what is on one row stays on one.
    pub fn text(&self, a: Spot, b: Spot) -> String {
        let mut out = String::new();
        let mut before: Option<usize> = None;
        for (i, r) in self.parts(a, b) {
            if let Some(b) = before.replace(i) {
                out.push(if self.lines[b].goes_on_beside(&self.lines[i]) { ' ' } else { '\n' });
            }
            out.extend(&self.lines[i].text[r]);
        }
        out
    }

    /// The same, with the lines of a paragraph made one: for translating.
    pub fn paragraphs(&self, a: Spot, b: Spot) -> Vec<String> {
        joined(self.said(&self.parts(a, b).collect::<Vec<_>>()))
    }

    /// The words of these parts, and whether the next is of the same paragraph.
    fn said(&self, parts: &[(usize, std::ops::Range<usize>)]) -> Vec<(String, bool)> {
        let goes_on = |k: usize| parts.get(k + 1).is_some_and(|(next, _)| self.goes_on(parts[k].0, *next));
        parts.iter().enumerate().map(|(k, (i, r))| (self.lines[*i].text[r.clone()].iter().collect(), goes_on(k))).collect()
    }

    /// Line `next` belongs to the paragraph of line `i`.
    fn goes_on(&self, i: usize, next: usize) -> bool {
        let (line, after) = (&self.lines[i], &self.lines[next]);
        line.goes_on_near(after) || self.row(i).goes_on_below(&self.row(next))
    }

    /// The words that are read apart from each other on the row of line `i`,
    /// as one line.
    fn row(&self, i: usize) -> Line {
        let near = |k: &usize| self.lines[*k].goes_on_near(&self.lines[k + 1]);
        let from = (0..i).rev().take_while(near).last().unwrap_or(i);
        let to = (i..self.lines.len() - 1).take_while(near).last().map_or(i, |k| k + 1);
        let (a, b) = (self.lines[from].quad, self.lines[to].quad);
        Line { quad: [a[0], b[1], b[2], a[3]], text: self.lines[from..=to].iter().flat_map(|l| l.text.iter().copied()).collect(), cells: Vec::new() }
    }

    /// For a script that lets one select it, in a picture of this size: of
    /// each line its corners (`quad`), its characters, of each of those where
    /// it begins and ends along the line (`cells`) and its [`kind`], what
    /// comes `after` the line, and whether its paragraph `goes_on`.
    pub fn json(&self, width: u32, height: u32) -> Value {
        let line = |(i, l): (usize, &Line)| {
            let next = self.lines.get(i + 1);
            json!({
                "quad": l.quad,
                "text": l.text.iter().map(char::to_string).collect::<Vec<_>>(),
                "cells": l.cells,
                "kinds": l.text.iter().map(|c| kind(*c)).collect::<Vec<_>>(),
                "after": next.map_or("", |n| if l.goes_on_beside(n) { " " } else { "\n" }),
                "goes_on": next.is_some() && self.goes_on(i, i + 1),
            })
        };
        json!({"width": width, "height": height, "lines": self.lines.iter().enumerate().map(line).collect::<Vec<_>>()})
    }

    /// What to mark in the picture for it.
    pub fn marks(&self, a: Spot, b: Spot) -> Vec<Quad> {
        let mut out = Vec::new();
        for (i, r) in self.parts(a, b) {
            let l = &self.lines[i];
            let mut cells = l.cells[r].to_vec();
            cells.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut runs: Vec<(f64, f64)> = Vec::new();
            for c in cells {
                match runs.last_mut() {
                    Some(r) if c.0 <= r.1 + 1e-6 => r.1 = r.1.max(c.1),
                    _ => runs.push(c),
                }
            }
            out.extend(runs.into_iter().map(|(from, to)| [l.place(from, 0.0), l.place(to, 0.0), l.place(to, 1.0), l.place(from, 1.0)]));
        }
        out
    }
}

/// Letters and digits belong together (0), spaces too (1), a sign is alone (2).
fn kind(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' || c == '\'' || c == '\u{2019}' {
        0
    } else if c.is_whitespace() {
        1
    } else {
        2
    }
}

/// Parts of lines, and of each whether the next is of the same paragraph, as
/// paragraphs: a word that was split is one again.
pub fn joined(parts: impl IntoIterator<Item = (String, bool)>) -> Vec<String> {
    joined_with(parts).into_iter().map(|p| p.0).collect()
}

/// The same, each with the parts it was made of.
pub fn joined_with(parts: impl IntoIterator<Item = (String, bool)>) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    let mut more = false;
    for (i, (part, goes_on)) in parts.into_iter().enumerate() {
        let part = part.trim();
        match out.last_mut().filter(|_| more) {
            Some((p, of)) => {
                of.end = i + 1;
                let cjk = |c: Option<char>| c.is_some_and(|c| ('\u{2e80}'..'\u{a000}').contains(&c) || ('\u{f900}'..'\u{fb00}').contains(&c) || ('\u{ff00}'..'\u{fff0}').contains(&c));
                let small = part.chars().next().is_some_and(char::is_lowercase);
                let split = p.strip_suffix('-').filter(|w| small && w.chars().next_back().is_some_and(char::is_lowercase)).map(str::len);
                if let Some(at) = split {
                    p.truncate(at);
                } else if !(cjk(p.chars().next_back()) && cjk(part.chars().next())) {
                    p.push(' ');
                }
                p.push_str(part);
            }
            None => out.push((part.into(), i..i + 1)),
        }
        more = goes_on;
    }
    out.retain(|p| !p.0.is_empty());
    out
}

/// Each character reaches half way to the ones beside it.
fn cells(at: &[f64]) -> Vec<(f64, f64)> {
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|a, b| at[*a].total_cmp(&at[*b]));
    let half = |a: usize, b: usize| (at[order[a]] + at[order[b]]) / 2.0;
    let mut out = vec![(0.0, 1.0); at.len()];
    let last = at.len().saturating_sub(1);
    for (k, i) in order.iter().enumerate() {
        out[*i] = (if k == 0 { 0.0 } else { half(k - 1, k) }, if k == last { 1.0 } else { half(k, k + 1) });
    }
    out
}

impl Line {
    fn length(&self) -> f64 {
        let [a, b, ..] = self.quad;
        (a[0] - b[0]).hypot(a[1] - b[1]).max(0.01)
    }

    fn height(&self) -> f64 {
        let [a, _, _, d] = self.quad;
        (a[0] - d[0]).hypot(a[1] - d[1]).max(0.01)
    }

    fn place(&self, u: f64, v: f64) -> Point {
        let [a, b, _, d] = self.quad;
        [0, 1].map(|k| a[k] + (b[k] - a[k]) * u + (d[k] - a[k]) * v)
    }

    /// How far along the line and down it a point is.
    fn along(&self, p: Point) -> (f64, f64) {
        let [a, b, _, d] = self.quad;
        let (u, v, r) = ([b[0] - a[0], b[1] - a[1]], [d[0] - a[0], d[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let area = u[0] * v[1] - u[1] * v[0];
        if area.abs() < 1e-9 {
            return (-1.0, -1.0);
        }
        ((r[0] * v[1] - r[1] * v[0]) / area, (u[0] * r[1] - u[1] * r[0]) / area)
    }

    fn character(&self, u: f64) -> usize {
        let off = |c: &(f64, f64)| (c.0 - u).max(u - c.1).max(0.0);
        (0..self.cells.len()).min_by(|a, b| off(&self.cells[*a]).total_cmp(&off(&self.cells[*b]))).unwrap_or(0)
    }

    fn spot(&self, u: f64) -> usize {
        let i = self.character(u);
        let c = self.cells[i];
        // written from the right: what follows is to the left
        let beside = |j: usize| self.cells[j].0 < c.0;
        let left = if i + 1 < self.cells.len() { beside(i + 1) } else { i > 0 && !beside(i - 1) };
        let second = u > (c.0 + c.1) / 2.0;
        i + usize::from(second != left)
    }

    /// `next` is on the same row.
    fn goes_on_beside(&self, next: &Line) -> bool {
        let (_, v) = self.along(next.place(0.5, 0.5));
        (0.2..0.8).contains(&v)
    }

    /// The same, and not in another column or cell.
    fn goes_on_near(&self, next: &Line) -> bool {
        let (from, _) = self.along(next.place(0.0, 0.5));
        self.goes_on_beside(next) && (0.5..1.0 + 1.5 * self.height() / self.length()).contains(&from)
    }

    /// `next` is the next line of the same paragraph: just below, about as
    /// high, and this one is not one that ends early.
    fn goes_on_below(&self, next: &Line) -> bool {
        let (from, top) = self.along(next.place(0.0, 0.5));
        let (to, _) = self.along(next.place(1.0, 0.5));
        let off = |a: f64, b: f64| a.max(b) / a.min(b);
        let wide = |l: &Line| l.length() / l.text.len().max(1) as f64;
        let high = off(self.height(), next.height());
        // (the letters are as wide: then how high the reader finds a line says
        // little, with only small letters it is lower)
        let same = high < 2.0 && self.text.len().min(next.text.len()) > 5 && off(wide(self), wide(next)) < 1.2;
        (0.8..if same { 2.5 } else { 2.0 }).contains(&top) && (high < 1.4 || same) && from.max(0.0) < to.min(1.0) && to - from.min(0.0) < 1.6
    }
}

/// Words as they go in an address.
pub fn quoted(words: &str) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    words.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The text as a page of its own, for a browser that translates pages.
pub fn page(paragraphs: &[String]) -> String {
    let safe = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let text: String = paragraphs.iter().map(|p| format!("<p dir=\"auto\">{}</p>\n", safe(p))).collect();
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Text in Picture</title>\n<meta name=\"viewport\" content=\"width=device-width\">\n<style>:root {{ color-scheme: light dark; }} body {{ max-width: 44rem; margin: 3rem auto; padding: 0 1.5rem; font: 1.15rem/1.6 system-ui, sans-serif; }}</style></head>\n<body>\n{text}</body></html>\n"
    )
}

fn pages() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join("splash-ocr")
}

/// For the browser: what a page of [`save_page`] says, if `uri` is one. It is
/// there to be translated.
pub fn saved_text(uri: &str) -> Option<String> {
    let path = PathBuf::from(uri.strip_prefix("file://")?);
    let name = path.file_name()?.to_str()?;
    if path.parent()? != pages() || !name.starts_with("text-") {
        return None;
    }
    let page = std::fs::read_to_string(&path).ok()?;
    let body = page.split_once("<body>")?.1;
    let text: String = body.split('<').map(|t| t.split_once('>').map_or(t, |t| t.1)).collect();
    Some(text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").trim().into())
}

/// The page as a file only the user can read, gone after signing out.
pub fn save_page(paragraphs: &[String]) -> std::io::Result<PathBuf> {
    let dir = pages();
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    // those of before were read long ago
    for f in std::fs::read_dir(&dir)?.flatten() {
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 3600);
        if old {
            let _ = std::fs::remove_file(f.path());
        }
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let path = dir.join(format!("text-{now:x}.html"));
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?.write_all(page(paragraphs).as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f64, y: f64, right: bool) -> Value {
        let n = text.chars().count() as f64;
        let at: Vec<f64> = (0..n as usize).map(|i| (if right { n - 1.0 - i as f64 } else { i as f64 } + 0.5) / n).collect();
        let w = n * 10.0;
        serde_json::json!({"quad": [[x, y], [x + w, y], [x + w, y + 20.0], [x, y + 20.0]], "text": text, "at": at, "sure": 1})
    }

    fn sample(lines: &[Value]) -> Text {
        Text::parse(&serde_json::json!({"width": 1, "height": 1, "lines": lines}).to_string()).unwrap()
    }

    #[test]
    fn selecting() {
        let t = sample(&[line("two words", 0.0, 0.0, false), line("below", 0.0, 24.0, false), line("beside", 200.0, 25.0, false)]);
        assert_eq!((t.over([5.0, 5.0]), t.over([5.0, 22.0]), t.over([205.0, 30.0])), (Some(0), None, Some(2)));
        // left and right half of a character, and beyond the ends
        assert_eq!((t.near([12.0, 5.0]), t.near([18.0, 5.0]), t.near([-50.0, 5.0]), t.near([120.0, 5.0])), (Some((0, 1)), Some((0, 2)), Some((0, 0)), Some((0, 9))));
        let w = t.word([55.0, 5.0]).unwrap();
        assert_eq!(t.text(w.0, w.1), "words");
        let (a, b) = t.line([5.0, 30.0]).unwrap();
        assert_eq!(t.text(a, b), "below");
        // backwards too
        assert_eq!(t.text((2, 6), (0, 4)), "words\nbelow beside");
        assert_eq!(t.marks((0, 4), (1, 2)), [[[40.0, 0.0], [90.0, 0.0], [90.0, 20.0], [40.0, 20.0]], [[0.0, 24.0], [20.0, 24.0], [20.0, 44.0], [0.0, 44.0]]]);
        assert!(t.marks((0, 4), (0, 4)).is_empty());
        let (a, b) = t.all().unwrap();
        assert_eq!(t.text(a, b), "two words\nbelow beside");
        assert_eq!((Text::default().all(), Text::default().near([0.0, 0.0])), (None, None));
    }

    #[test]
    fn for_a_script() {
        let t = sample(&[line("a b-", 0.0, 0.0, false), line("c", 0.0, 24.0, false), line("d", 0.0, 90.0, false)]);
        let v = t.json(100, 50);
        assert_eq!((&v["width"], &v["height"], &v["lines"][0]["quad"][1]), (&json!(100), &json!(50), &json!([40.0, 0.0])));
        assert_eq!((&v["lines"][0]["text"], &v["lines"][0]["kinds"]), (&json!(["a", " ", "b", "-"]), &json!([0, 1, 0, 2])));
        assert_eq!(v["lines"][0]["cells"][1], json!([0.25, 0.5]));
        let ends: Vec<_> = (0..3).map(|i| (v["lines"][i]["after"].as_str().unwrap(), v["lines"][i]["goes_on"].as_bool().unwrap())).collect();
        assert_eq!(ends, [("\n", true), ("\n", false), ("", false)]);
        assert_eq!(joined([("a b-".into(), true), ("c".into(), false), ("d".into(), false)]), ["a bc", "d"]);
    }

    #[test]
    fn from_the_right() {
        let t = sample(&[line("אבג", 0.0, 0.0, true)]);
        // the first letter is at the right
        assert_eq!((t.near([29.0, 5.0]), t.near([1.0, 5.0]), t.near([21.0, 5.0])), (Some((0, 0)), Some((0, 3)), Some((0, 1))));
        assert!((t.marks((0, 0), (0, 1))[0][0][0] - 20.0).abs() < 1e-9);
        // a slanted line, on its side
        let mut l = line("abcd", 0.0, 0.0, false);
        l["quad"] = serde_json::json!([[20, 0], [20, 40], [0, 40], [0, 0]]);
        let t = sample(&[l]);
        assert_eq!((t.near([10.0, 1.0]), t.near([10.0, 39.0])), (Some((0, 0)), Some((0, 4))));
    }

    #[test]
    fn paragraphs() {
        let t = sample(&[line("The first para-", 0.0, 0.0, false), line("graph goes on", 0.0, 24.0, false), line("and on.", 0.0, 48.0, false), line("Another <one>", 0.0, 110.0, false)]);
        let (a, b) = t.all().unwrap();
        let p = t.paragraphs(a, b);
        assert_eq!(p, ["The first paragraph goes on and on.", "Another <one>"]);
        let file = save_page(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), page(&p));
        let uri = format!("file://{}", file.display());
        assert_eq!(saved_text(&uri).unwrap(), "The first paragraph goes on and on.\nAnother <one>");
        assert_eq!((saved_text("https://a.example/text-1"), saved_text("file:///etc/passwd")), (None, None));
        std::fs::remove_file(file).unwrap();
        assert_eq!(saved_text(&uri), None);
        assert!(page(&p).contains("<p dir=\"auto\">Another &lt;one&gt;</p>"));
        let t = sample(&[line("東京都", 0.0, 0.0, false), line("新宿区", 0.0, 24.0, false)]);
        assert_eq!(t.paragraphs((0, 0), (1, 3)), ["東京都新宿区"]);
    }

    #[test]
    fn words_in_an_address() {
        assert_eq!(quoted(" café\n a&b "), "caf%C3%A9%20a%26b");
    }

    #[test]
    fn answers() {
        assert_eq!(Text::parse("{\"lines\": []}"), Some(Text::default()));
        assert_eq!(Text::parse("{\"lines\": [{\"quad\": [], \"text\": \"a\", \"at\": [0.5]}]}"), None);
        assert_eq!(Text::parse("no"), None);
        assert_eq!(&picture(1, 1, &[1, 2, 3, 4])[..3], b"P7\n");
    }

    #[test]
    fn asking() {
        use std::os::unix::fs::PermissionsExt;
        let f = std::env::temp_dir().join(format!("splash-ocr-client-{}", std::process::id()));
        let says = |what: &str| {
            std::fs::write(&f, format!("#!/bin/sh\n{what}\n")).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        std::env::set_var("SPLASH_OCR", &f);
        // (more than a pipe holds, both ways)
        let big = vec![7u8; 1 << 20];
        says("cat > /dev/null; head -c 300000 /dev/zero >&2; echo '{\"lines\": []}'");
        assert_eq!(read(&big), Ok(Text::default()));
        says("cat > /dev/null; echo it broke >&2; exit 1");
        assert_eq!(read(&big), Err("it broke".into()));
        // it stands still while another one goes first, and goes on after that
        let count = f.with_extension("count");
        says(&format!("cat > /dev/null; for i in 1 2 3 4 5 6 7 8; do echo $i >> {}; sleep 0.05; done; echo '{{\"lines\": []}}'", count.display()));
        let (start, at) = (std::time::Instant::now(), std::sync::Mutex::new(vec![]));
        let now = || {
            let ms = start.elapsed().as_millis();
            if (200..900).contains(&ms) {
                if ms > 300 {
                    at.lock().unwrap().push(std::fs::read(&count).unwrap_or_default().len());
                }
                return Go::Wait;
            }
            Go::On
        };
        assert_eq!(read_as_told(&big, now), Ok(Text::default()));
        assert!(start.elapsed().as_millis() >= 900);
        let at = at.into_inner().unwrap();
        assert!(at.len() > 10 && at.iter().all(|n| *n == at[0] && *n < 16), "{at:?}");
        assert_eq!(std::fs::read(&count).unwrap().len(), 16);
        std::fs::remove_file(count).unwrap();
        // one that stands still can be stopped
        says("exec sleep 20");
        let start = std::time::Instant::now();
        assert_eq!(read_as_told(&big, || if start.elapsed().as_millis() < 100 { Go::On } else if start.elapsed().as_millis() < 300 { Go::Wait } else { Go::Stop }), Err(STOPPED.into()));
        assert!(start.elapsed().as_secs() < 5);
        // where there is text comes before what it says; an app that does not
        // ask for that gets no such lines
        says("cat > /dev/null; [ $SPLASH_OCR_STEPS ] && echo 'places 0 [[[0,0],[100,0],[100,10],[0,10]]]' && echo 'places 1 []'; echo \"{\\\"lines\\\": []$SPLASH_OCR_GENTLE}\"");
        let mut steps = vec![];
        assert_eq!(read_in_steps(&big, false, || Go::On, Some(|t, all| steps.push((t, all)))), Ok(Text::default()));
        assert_eq!((steps.len(), steps[0].1, steps[1].1, steps[1].0.lines.len()), (2, false, true, 0));
        let l = &steps[0].0.lines[0];
        assert_eq!((l.text.len(), l.cells.len(), l.cells[21].1), (22, 22, 1.0));
        assert_eq!(read(&big), Ok(Text::default()));
        assert!(read_in_steps(&big, true, || Go::On, None::<fn(Text, bool)>).is_err(), "gentle is told");
        // another picture is wanted
        says("exec sleep 20");
        let start = std::time::Instant::now();
        assert_eq!(read_while(&big, || start.elapsed().as_millis() < 100), Err(STOPPED.into()));
        assert!(start.elapsed().as_secs() < 5);
        std::fs::remove_file(f).unwrap();
    }
}
