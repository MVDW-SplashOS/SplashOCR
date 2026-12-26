use image::{Rgba, RgbaImage, RgbImage};
use splash_cut::ring::Ring;
use splash_cut::{Cut, Eye, Seen};
use std::io::{BufRead, Write};
use std::process::ExitCode;

const USAGE: &str = "usage: splash-cut PICTURE X Y OUT.png
       splash-cut PICTURE around X,Y X,Y X,Y... OUT.png
       splash-cut -

Cuts the object at a point out of a picture, or the one that a line was drawn
around. With - it reads a picture (PAM, 4
bytes a pixel) and then lines \"X Y\" or \"around X,Y X,Y...\", and answers each with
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

fn ring<'a>(points: impl Iterator<Item = &'a str>, p: &RgbImage) -> Option<Ring> {
    let points = points.map(|t| t.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))).collect::<Option<_>>()?;
    Ring::new(points, p.dimensions())
}

/// `each` gets it, and whether a sharper one comes. False: there is nothing.
fn cut_at(eye: &Eye, p: &RgbImage, seen: &Seen, at: (f32, f32), mut each: impl FnMut(&Cut, bool) -> Result<(), String>) -> Result<bool, String> {
    let Some(first) = eye.object(p, seen, at)? else { return Ok(false) };
    each(&first.cut, true)?;
    let sharper = eye.closer(p, &first)?;
    each(&sharper.as_ref().unwrap_or(&first).cut, false).map(|_| true)
}

/// The same for a ring, in which there is always something.
fn cut_around(eye: &Eye, p: &RgbImage, seen: &Seen, ring: &Ring, mut each: impl FnMut(&Cut, bool) -> Result<(), String>) -> Result<bool, String> {
    let first = eye.ringed(p, seen, ring)?;
    if let Some(f) = &first {
        each(&f.cut, true)?;
    }
    each(&eye.ringed_closer(p, first.as_ref(), ring)?, false).map(|_| true)
}

fn serve() -> Result<(), String> {
    let (mut from, mut out) = (std::io::stdin().lock(), std::io::stdout().lock());
    let eye = Eye::open(&splash_cut::models())?;
    let p = flat(&pam(&mut from)?);
    let seen = eye.look(&p)?;
    for line in from.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let mut send = |c: &Cut, more: bool| answer(&mut out, c, more).map_err(|e| e.to_string());
        let mut words = line.split_whitespace();
        let some = match words.clone().next() {
            Some("around") => ring(words.skip(1), &p).map(|r| cut_around(&eye, &p, &seen, &r, &mut send)),
            _ => point(words.next(), words.next(), &p).map(|at| cut_at(&eye, &p, &seen, at, &mut send)),
        };
        if !some.transpose()?.unwrap_or(false) {
            writeln!(out, "nothing").and_then(|_| out.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn once(name: &str, what: &[&str], to: &str) -> Result<(), String> {
    let whole = image::open(name).map_err(|e| format!("{name}: {e}"))?.into_rgba8();
    let p = flat(&whole);
    let eye = Eye::open(&splash_cut::models())?;
    let mut cut = None;
    let keep = |c: &Cut, _| {
        cut = Some(c.clone());
        Ok(())
    };
    match what {
        ["around", points @ ..] => {
            let ring = ring(points.iter().copied(), &p).ok_or("there is nothing in this line")?;
            cut_around(&eye, &p, &eye.look(&p)?, &ring, keep)?
        }
        [x, y] => {
            let at = point(Some(x), Some(y), &p).ok_or("the point is not in the picture")?;
            cut_at(&eye, &p, &eye.look(&p)?, at, keep)?
        }
        _ => return Err(USAGE.into()),
    };
    let cut = cut.ok_or("there is no object at this point")?;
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
        [p, ref what @ .., to] => once(p, what, to),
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
