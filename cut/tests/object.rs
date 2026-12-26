//! With the real model (`./fetch-models.sh`): the thing at the point, and all
//! of it.

use image::{Rgb, RgbImage};
use splash_cut::ring::Ring;
use splash_cut::{Cut, Eye};
use std::path::Path;

#[test]
fn the_ball_and_not_the_table() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/cut");
    if !models.is_dir() {
        return eprintln!("no models: not tested");
    }
    // a ball with a shine on it, and a box, on a table before a wall
    let (w, h) = (1500u32, 1000u32);
    let ball = |x: f32, y: f32| (x - 500.0).hypot(y - 560.0);
    let square = |x: u32, y: u32| (950..1250).contains(&x) && (450..750).contains(&y);
    let p = RgbImage::from_fn(w, h, |x, y| {
        let r = ball(x as f32, y as f32);
        let shade = |c: [f32; 3], k: f32| Rgb(c.map(|c| (c * k).clamp(0.0, 255.0) as u8));
        if r < 180.0 {
            shade([210.0, 50.0, 40.0], 1.25 - (x as f32 - 430.0).hypot(y as f32 - 480.0) / 380.0)
        } else if square(x, y) {
            shade([40.0, 90.0, 190.0], if x < 1100 { 1.0 } else { 0.85 })
        } else if y > 520 {
            shade([150.0, 110.0, 70.0], 0.8 + y as f32 / 4000.0)
        } else {
            shade([215.0, 215.0, 205.0], 1.0)
        }
    });
    let eye = Eye::open(&models).unwrap();
    let seen = eye.look(&p).unwrap();
    // 1: it is just that
    let same = |cut: &Cut, inside: &dyn Fn(u32, u32) -> bool| {
        let (mut both, mut any) = (0, 0);
        for v in 0..h {
            for u in 0..w {
                let (i, j) = (u.wrapping_sub(cut.area.x), v.wrapping_sub(cut.area.y));
                let it = i < cut.area.w && j < cut.area.h && cut.alpha[(j * cut.area.w + i) as usize] > 127;
                both += u32::from(it && inside(u, v));
                any += u32::from(it || inside(u, v));
            }
        }
        both as f32 / any as f32
    };
    let on: [(f32, f32, &dyn Fn(u32, u32) -> bool); 2] = [(480.0, 600.0, &|x, y| ball(x as f32, y as f32) < 180.0), (1050.0, 600.0, &square)];
    for (x, y, inside) in on {
        let first = eye.object(&p, &seen, (x, y)).unwrap().expect("an object");
        let cut = eye.closer(&p, &first).unwrap().unwrap_or(first).cut;
        let r = same(&cut, inside);
        assert!(r > 0.97, "{r} at {x}");
    }
    // the wall is no object
    assert!(eye.object(&p, &seen, (700.0, 100.0)).unwrap().is_none());

    // a line around each of them
    let around = |x: f32, y: f32, a: f32, b: f32| Ring::new((0..60).map(|i| (i as f32 / 60.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (x + a * c, y + b * s)).collect(), (w, h)).unwrap();
    for (ring, inside) in [(around(510.0, 550.0, 240.0, 230.0), on[0].2), (around(1090.0, 610.0, 260.0, 250.0), on[1].2)] {
        let first = eye.ringed(&p, &seen, &ring).unwrap();
        let r = same(&eye.ringed_closer(&p, first.as_ref(), &ring).unwrap(), inside);
        assert!(r > 0.96, "{r} in {ring:?}");
    }
    // a piece of the wall, about as it was drawn
    let ring = around(750.0, 200.0, 120.0, 90.0);
    let first = eye.ringed(&p, &seen, &ring).unwrap();
    let r = same(&eye.ringed_closer(&p, first.as_ref(), &ring).unwrap(), &|x, y| ((x as f32 - 750.0) / 120.0).hypot((y as f32 - 200.0) / 90.0) < 1.0);
    assert!(r > 0.85, "{r} of the wall");
}
