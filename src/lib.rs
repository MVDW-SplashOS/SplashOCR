//! Reads the text in a picture: where the lines are ([`find`]), what they say
//! ([`read`]), and the order to read them in ([`order`]).
//!
//! The models are PaddleOCR's PP-OCRv5 (see `models.txt`), run by RTen on the
//! processor. Nothing leaves the computer.

pub mod find;
pub mod order;
pub mod read;

use image::RgbImage;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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
    let quads = find::lines(picture, models)?;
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

pub(crate) fn load(models: &Path, name: &str) -> Result<rten::Model, String> {
    let path = models.join(name).with_extension("onnx");
    rten::Model::load_file(&path).map_err(|e| format!("{}: {e}", path.display()))
}
