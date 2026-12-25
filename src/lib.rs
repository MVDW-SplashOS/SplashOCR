//! Reads the text in a picture: where the lines are ([`find`]), what they say
//! ([`read`]), and the order to read them in ([`order`]).
//!
//! The models are PaddleOCR's PP-OCRv5 (see `models.txt`), run by RTen on the
//! processor. Nothing leaves the computer.

pub mod find;
pub mod order;
pub mod read;

use image::RgbImage;
use rten::{RunOptions, ThreadPool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub type Point = [f32; 2];

/// Corners of a line, as it is read: where it starts at the top, where it ends
/// at the top, and the same two at the bottom (end first). A line that goes
/// down the page is a quad on its side.
pub type Quad = [Point; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub quad: Quad,
    pub text: String,
    /// for each character how far along the line its middle is, 0 to 1
    pub at: Vec<f32>,
    /// 0 to 1
    pub sure: f32,
}

/// Less sure than this is no text.
const SURE: f32 = 0.6;

pub fn models() -> PathBuf {
    std::env::var_os("SPLASH_OCR_MODELS").map_or("/usr/share/splash-ocr".into(), PathBuf::from)
}

pub fn text_in(picture: &RgbImage, models: &Path) -> Result<Vec<Line>, String> {
    text_in_steps(picture, models, None)
}

/// Where the lines are, before they are read, and whether that is all of them.
pub type Places<'a> = &'a dyn Fn(&[Line], bool);

/// [`text_in`], which tells first where there is text.
pub fn text_in_steps(picture: &RgbImage, models: &Path, places: Option<Places>) -> Result<Vec<Line>, String> {
    let tell = |quads: &[Quad], all: bool| {
        if let Some(places) = places {
            let mut lines: Vec<Line> = quads.iter().map(|q| Line { quad: *q, text: String::new(), at: vec![], sure: 0.0 }).collect();
            order::sort(&mut lines);
            places(&lines, all);
        }
    };
    if places.is_some() {
        if let Some(quads) = find::glimpse(picture, models)? {
            tell(&quads, false);
        }
    }
    let quads = find::lines(picture, models)?;
    tell(&quads, true);
    if quads.is_empty() {
        return Ok(vec![]);
    }
    let mut lines = read::lines(picture, &quads, models)?;
    lines.retain(|l| l.sure >= SURE && !l.text.trim().is_empty());
    order::sort(&mut lines);
    Ok(lines)
}

pub fn json(picture: &RgbImage, lines: &[Line]) -> Value {
    json!({
        "width": picture.width(),
        "height": picture.height(),
        "lines": lines.iter().map(|l| json!({"quad": l.quad, "text": l.text, "at": l.at, "sure": l.sure})).collect::<Vec<_>>(),
    })
}

/// Nobody waits for it yet: other things on this computer go first, and some
/// processors stay free.
pub fn gentle() -> bool {
    std::env::var_os("SPLASH_OCR_GENTLE").is_some()
}

/// The processors to use, and how many threads make one part of the work
/// faster: with more than a few they mostly wait for each other.
pub(crate) fn cores() -> usize {
    let all = std::thread::available_parallelism().map_or(1, |n| n.get()).min(24);
    if gentle() { all.div_ceil(2) } else { all }
}
pub(crate) const FEW: usize = 4;

/// `work` for 0 up to `jobs`, side by side: a line of text is too little work
/// to share between processors, so each line gets one of its own (a few, when
/// there are not many lines).
pub(crate) fn side_by_side<T: Send>(jobs: usize, work: impl Fn(usize, &RunOptions) -> T + Sync) -> Vec<T> {
    let each = (cores() / jobs.max(1)).clamp(1, FEW);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|s| {
        let worker = || {
            let options = RunOptions::default().with_thread_pool(Some(Arc::new(ThreadPool::with_num_threads(each))));
            let mine = || Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < jobs);
            std::iter::from_fn(mine).map(|i| (i, work(i, &options))).collect::<Vec<_>>()
        };
        let all: Vec<_> = (0..(cores() / each).clamp(1, jobs.max(1))).map(|_| s.spawn(worker)).collect();
        all.into_iter().flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

pub(crate) fn load(models: &Path, name: &str) -> Result<rten::Model, String> {
    let path = models.join(name).with_extension("onnx");
    rten::Model::load_file(&path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn all_and_in_order() {
        for jobs in [0, 1, 3, 200] {
            assert_eq!(super::side_by_side(jobs, |i, _| i * 2), (0..jobs).map(|i| i * 2).collect::<Vec<_>>());
        }
    }
}
