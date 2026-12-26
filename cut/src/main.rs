use image::{Rgba, RgbaImage, RgbImage};
use splash_cut::{Cut, Eye};
use std::io::{BufRead, Write};
use std::process::ExitCode;

const USAGE: &str = "usage: splash-cut PICTURE X Y OUT.png
       splash-cut -

Cuts the object at a point out of a picture. With - it reads a picture (PAM, 4
bytes a pixel) and then points, a line \"X Y\" for each, and answers each with
\"object LEFT TOP WIDTH HEIGHT more|last\" and a byte for every pixel of that area
(255: of the object), or \"nothing\". After \"more\" comes the same, sharper.";

/// Pictures larger than this are not looked at.
const PIXELS: usize = 200_000_000;

/// What can be seen through is on white.
fn flat(p: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(p.width(), p.height(), |x, y| {
        let [r, g, b, a] = p.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|c| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    })
}

fn pam(from: &mut impl BufRead) -> Result<RgbaImage, String> {
    let (mut w, mut h, mut depth) = (0usize, 0usize, 0usize);
    let mut line = String::new();
    loop {
        line.clear();
        if from.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("no picture".into());
        }
        let mut words = line.split_whitespace();
        let (name, value) = (words.next().unwrap_or_default(), words.next().and_then(|v| v.parse().ok()).unwrap_or(0));
        match name {
            "WIDTH" => w = value,
            "HEIGHT" => h = value,
            "DEPTH" => depth = value,
            "ENDHDR" => break,
            _ => {}
        }
    }
    let n = w.checked_mul(h).filter(|n| (1..=PIXELS).contains(n) && depth == 4).ok_or("the picture is of another kind, or too large")?;
    let mut data = vec![0; n * 4];
    from.read_exact(&mut data).map_err(|e| e.to_string())?;
    RgbaImage::from_raw(w as u32, h as u32, data).ok_or("the picture is damaged".into())
}

fn answer(out: &mut impl Write, cut: &Cut, more: bool) -> std::io::Result<()> {
    let a = cut.area;
    writeln!(out, "object {} {} {} {} {}", a.x, a.y, a.w, a.h, if more { "more" } else { "last" })?;
    out.write_all(&cut.alpha)?;
    out.flush()
}

fn point(x: Option<&str>, y: Option<&str>, p: &RgbImage) -> Option<(f32, f32)> {
    let (x, y): (f32, f32) = (x?.parse().ok()?, y?.parse().ok()?);
    ((0.0..p.width() as f32).contains(&x) && (0.0..p.height() as f32).contains(&y)).then_some((x, y))
}

fn serve() -> Result<(), String> {
    let (mut from, mut out) = (std::io::stdin().lock(), std::io::stdout().lock());
    let eye = Eye::open(&splash_cut::models())?;
    let p = flat(&pam(&mut from)?);
    let seen = eye.look(&p)?;
    for line in from.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let mut words = line.split_whitespace();
        let at = point(words.next(), words.next(), &p);
        let found = at.map(|at| eye.object(&p, &seen, at)).transpose()?.flatten();
        let sent = match found {
            None => writeln!(out, "nothing").and_then(|_| out.flush()),
            Some(f) => {
                answer(&mut out, &f.cut, true).map_err(|e| e.to_string())?;
                let sharper = eye.closer(&p, &f)?;
                answer(&mut out, &sharper.as_ref().unwrap_or(&f).cut, false)
            }
        };
        sent.map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn once(name: &str, x: &str, y: &str, to: &str) -> Result<(), String> {
    let whole = image::open(name).map_err(|e| format!("{name}: {e}"))?.into_rgba8();
    let p = flat(&whole);
    let at = point(Some(x), Some(y), &p).ok_or("the point is not in the picture")?;
    let eye = Eye::open(&splash_cut::models())?;
    let first = eye.object(&p, &eye.look(&p)?, at)?.ok_or("there is no object at this point")?;
    let cut = eye.closer(&p, &first)?.unwrap_or(first).cut;
    let a = cut.area;
    let out = RgbaImage::from_fn(a.w, a.h, |x, y| {
        let [r, g, b, k] = whole.get_pixel(a.x + x, a.y + y).0;
        Rgba([r, g, b, (k as u32 * cut.alpha[(y * a.w + x) as usize] as u32 / 255) as u8])
    });
    out.save(to).map_err(|e| format!("{to}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["-"] => serve(),
        [p, x, y, to] => once(p, x, y, to),
        _ => Err(USAGE.into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
