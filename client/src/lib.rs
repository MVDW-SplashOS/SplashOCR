//! Text in pictures, for apps: asks `splash-ocr` what a picture says, and
//! knows what is under the pointer, what is selected, and what that says.
//! The drawing is the app's own (they have different versions of GTK).

use serde_json::Value;
use std::ffi::OsString;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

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
    let p = program();
    if std::path::Path::new(&p).components().count() > 1 {
        return std::path::Path::new(&p).is_file();
    }
    std::env::var_os("PATH").is_some_and(|all| std::env::split_paths(&all).any(|d| d.join(&p).is_file()))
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
    let mut child = Command::new(program())
        .args(["--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "Reading text needs the package splash_ocr.".to_string(),
            _ => format!("splash-ocr: {e}"),
        })?;
    // it reads everything before it says anything
    let sent = child.stdin.take().map(|mut i| i.write_all(picture));
    let out = child.wait_with_output().map_err(|e| format!("splash-ocr: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if why.is_empty() { "splash-ocr stopped.".into() } else { why });
    }
    if let Some(Err(e)) = sent {
        return Err(format!("splash-ocr: {e}"));
    }
    Text::parse(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| "splash-ocr gave another kind of answer.".into())
}

impl Text {
    pub fn parse(json: &str) -> Option<Text> {
        let v: Value = serde_json::from_str(json).ok()?;
        let line = |l: &Value| -> Option<Line> {
            let mut quad = Quad::default();
            for (i, p) in quad.iter_mut().enumerate() {
                *p = [l["quad"][i][0].as_f64()?, l["quad"][i][1].as_f64()?];
            }
            let text: Vec<char> = l["text"].as_str()?.chars().collect();
            let at: Vec<f64> = l["at"].as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
            (at.len() == text.len() && !text.is_empty()).then(|| Line { quad, text, cells: cells(&at) })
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
        // letters and digits belong together, spaces too, a sign is alone
        let kind = |c: char| if c.is_alphanumeric() || c == '_' || c == '\'' || c == '\u{2019}' { 0 } else if c.is_whitespace() { 1 } else { 2 };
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
        let mut out: Vec<String> = Vec::new();
        let mut before: Option<usize> = None;
        for (i, r) in self.parts(a, b) {
            let part: String = self.lines[i].text[r].iter().collect();
            let part = part.trim();
            let b = before.replace(i).map(|b| &self.lines[b]);
            match out.last_mut().filter(|_| b.is_some_and(|b| b.goes_on_beside(&self.lines[i]) || b.goes_on_below(&self.lines[i]))) {
                Some(p) => {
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
                None => out.push(part.into()),
            }
        }
        out.retain(|p| !p.is_empty());
        out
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

    /// `next` is the next line of the same paragraph: just below, about as
    /// high, and this one is not one that ends early.
    fn goes_on_below(&self, next: &Line) -> bool {
        let (from, top) = self.along(next.place(0.0, 0.5));
        let (to, _) = self.along(next.place(1.0, 0.5));
        let (h, n) = (self.height(), next.height());
        (0.8..2.0).contains(&top) && h.max(n) < 1.4 * h.min(n) && from.max(0.0) < to.min(1.0) && to - from.min(0.0) < 1.6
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
}
