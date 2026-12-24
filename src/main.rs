use image::{DynamicImage, ImageDecoder, ImageReader};
use std::io::{Cursor, Read};
use std::process::ExitCode;

const USAGE: &str = "usage: splash-ocr [--json] FILE|-

Prints the text in a picture. With --json also where it is:
{\"width\", \"height\", \"lines\": [{\"quad\": four corners, \"text\", \"at\": the middle of
each character along the line (0 to 1), \"sure\": 0 to 1}]}";

/// Pictures larger than this are not looked at.
const PIXELS: u64 = 200_000_000;

fn picture(name: &str) -> Result<DynamicImage, String> {
    let mut data = Vec::new();
    match name {
        "-" => std::io::stdin().read_to_end(&mut data).map(|_| ()),
        f => std::fs::read(f).map(|d| data = d),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    let text = |e: image::ImageError| format!("{name}: {e}");
    let mut d = ImageReader::new(Cursor::new(data)).with_guessed_format().map_err(|e| e.to_string())?.into_decoder().map_err(text)?;
    let (w, h) = d.dimensions();
    if u64::from(w) * u64::from(h) > PIXELS {
        return Err(format!("{name}: too large"));
    }
    let turn = d.orientation().map_err(text)?;
    let mut p = DynamicImage::from_decoder(d).map_err(text)?;
    p.apply_orientation(turn);
    Ok(p)
}

/// What can be seen through is on white.
fn flat(p: DynamicImage) -> image::RgbImage {
    if !p.color().has_alpha() {
        return p.into_rgb8();
    }
    let p = p.into_rgba8();
    image::RgbImage::from_fn(p.width(), p.height(), |x, y| {
        let [r, g, b, a] = p.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|c| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    })
}

fn run(args: &[String]) -> Result<(), String> {
    let (json, name) = match args {
        [n] if n == "-" || !n.starts_with("--") => (false, n),
        [j, n] if j == "--json" => (true, n),
        _ => return Err(USAGE.into()),
    };
    let p = flat(picture(name)?);
    let lines = splash_ocr::text_in(&p, &splash_ocr::models())?;
    if json {
        println!("{}", splash_ocr::json(&p, &lines));
    } else {
        lines.iter().for_each(|l| println!("{}", l.text));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
