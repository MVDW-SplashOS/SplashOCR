//! From a coarse mask to the edge in the picture: a guided filter (He, Sun and
//! Tang) moves the mask to where the picture changes.

use crate::mask::{Mask, SIDE};
use crate::{Area, Cut};
use image::{imageops, GrayImage, RgbImage};

/// The filter works on at most this many pixels along the longest side: at
/// first, and when there is time.
pub const QUICK: u32 = 500;
pub const FINE: u32 = 1400;
/// How much of a change is an edge.
const EDGE: f32 = 0.0008;

/// The object in the pixels of the picture; `of` is what the mask is of.
pub fn cut(picture: &RgbImage, mask: &Mask, of: Area, works: u32) -> Option<Cut> {
    let [l, t, r, b] = mask.bounds()?;
    let (kx, ky) = (of.w as f32 / SIDE as f32, of.h as f32 / SIDE as f32);
    // (some cells more: the edge may be further out)
    let low = |cell: usize, k: f32| (cell.saturating_sub(3) as f32 * k) as u32;
    let high = |cell: usize, k: f32, most: u32| (((cell + 3) as f32 * k).ceil() as u32).min(most);
    let (x, y) = (low(l, kx), low(t, ky));
    let area = Area { x: of.x + x, y: of.y + y, w: high(r, kx, of.w) - x, h: high(b, ky, of.h) - y };
    if area.w < 2 || area.h < 2 {
        return None;
    }
    let small = (works as f32 / area.w.max(area.h) as f32).min(1.0);
    let (w, h) = (((area.w as f32 * small) as u32).max(2), ((area.h as f32 * small) as u32).max(2));
    let part = imageops::crop_imm(picture, area.x, area.y, area.w, area.h);
    let part = if small < 1.0 { imageops::resize(&*part, w, h, imageops::FilterType::Triangle) } else { part.to_image() };
    let (w, h) = (w as usize, h as usize);

    // the mask in these pixels, soft for as wide as a cell is
    let step = (area.w as f32 / w as f32, area.h as f32 / h as f32);
    let rough: Vec<f32> = (0..w * h)
        .map(|i| {
            let (px, py) = (((i % w) as f32 + 0.5) * step.0 + x as f32, ((i / w) as f32 + 0.5) * step.1 + y as f32);
            1.0 / (1.0 + (-1.5 * mask.at(px / kx, py / ky)).exp())
        })
        .collect();
    let reach = ((kx / step.0).max(ky / step.1) * 1.5).round().max(2.0) as usize;
    let fine = guided(&part, &rough, w, h, reach);
    // (what the mask has no doubt of stays)
    let alpha: Vec<u8> = fine
        .iter()
        .zip(&rough)
        .map(|(f, r)| {
            let a = ((f - 0.5) * 1.9 + 0.5).clamp(0.0, 1.0);
            (if *r > 0.997 { 1.0 } else if *r < 0.003 { 0.0 } else { a } * 255.0).round() as u8
        })
        .collect();
    let alpha = GrayImage::from_raw(w as u32, h as u32, alpha)?;
    let alpha = if small < 1.0 { imageops::resize(&alpha, area.w, area.h, imageops::FilterType::Triangle) } else { alpha };
    trimmed(area, alpha.into_raw())
}

/// Without the empty rows and columns around it.
fn trimmed(a: Area, alpha: Vec<u8>) -> Option<Cut> {
    let w = a.w as usize;
    let seen = |i: usize| alpha[i] > 8;
    let ys = |y: &usize| (0..w).any(|x| seen(y * w + x));
    let xs = |x: &usize| (0..a.h as usize).any(|y| seen(y * w + x));
    let (t, b) = ((0..a.h as usize).find(ys)?, (0..a.h as usize).rev().find(ys)? + 1);
    let (l, r) = ((0..w).find(xs)?, (0..w).rev().find(xs)? + 1);
    let area = Area { x: a.x + l as u32, y: a.y + t as u32, w: (r - l) as u32, h: (b - t) as u32 };
    Some(Cut { area, alpha: (t..b).flat_map(|y| &alpha[y * w + l..y * w + r]).copied().collect() })
}

/// The mean around every pixel, `r` to each side.
fn mean(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let line = |v: &mut dyn FnMut(usize) -> f32, n: usize, put: &mut dyn FnMut(usize, f32)| {
        let mut sums = Vec::with_capacity(n + 1);
        sums.push(0f64);
        for i in 0..n {
            sums.push(sums[i] + v(i) as f64);
        }
        for i in 0..n {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
            put(i, ((sums[b] - sums[a]) / (b - a) as f64) as f32);
        }
    };
    let mut across = vec![0.0; v.len()];
    for y in 0..h {
        line(&mut |x| v[y * w + x], w, &mut |x, m| across[y * w + x] = m);
    }
    let mut out = vec![0.0; v.len()];
    for x in 0..w {
        line(&mut |y| across[y * w + x], h, &mut |y, m| out[y * w + x] = m);
    }
    out
}

/// The mask as a straight function of the colour, around every pixel.
fn guided(picture: &RgbImage, mask: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let of = |a: &[f32], b: &[f32]| -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a * b).collect() };
    let mean = |v: &[f32]| mean(v, w, h, r);
    let c: [Vec<f32>; 3] = [0, 1, 2].map(|c| picture.pixels().map(|p| p[c] as f32 / 255.0).collect());
    let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
    let (mut mc, mut mcm, mut mcc, mut mm) = (vec![], vec![], vec![], vec![]);
    std::thread::scope(|s| {
        let a = s.spawn(|| c.iter().map(|c| mean(c)).collect::<Vec<_>>());
        let b = s.spawn(|| c.iter().map(|c| mean(&of(c, mask))).collect::<Vec<_>>());
        let d: Vec<_> = pairs.iter().map(|(i, j)| s.spawn(|| mean(&of(&c[*i], &c[*j])))).collect();
        mm = mean(mask);
        mc = a.join().unwrap();
        mcm = b.join().unwrap();
        mcc = d.into_iter().map(|d| d.join().unwrap()).collect();
    });
    let mut a = [vec![0.0; w * h], vec![0.0; w * h], vec![0.0; w * h]];
    let mut b = vec![0.0; w * h];
    for i in 0..w * h {
        let m = [mc[0][i], mc[1][i], mc[2][i]];
        let v = |k: usize| mcc[k][i] - m[pairs[k].0] * m[pairs[k].1];
        let (rr, rg, rb, gg, gb, bb) = (v(0) + EDGE, v(1), v(2), v(3) + EDGE, v(4), v(5) + EDGE);
        let with = [0, 1, 2].map(|k: usize| mcm[k][i] - m[k] * mm[i]);
        // the inverse of the 3 by 3 matrix, times `with`
        let (c0, c1, c2) = (gg * bb - gb * gb, gb * rb - rg * bb, rg * gb - gg * rb);
        let det = rr * c0 + rg * c1 + rb * c2;
        let (d0, d1, d2) = (rr * bb - rb * rb, rg * rb - rr * gb, rr * gg - rg * rg);
        let x = [(c0 * with[0] + c1 * with[1] + c2 * with[2]) / det, (c1 * with[0] + d0 * with[1] + d1 * with[2]) / det, (c2 * with[0] + d1 * with[1] + d2 * with[2]) / det];
        b[i] = mm[i] - x[0] * m[0] - x[1] * m[1] - x[2] * m[2];
        (0..3).for_each(|k| a[k][i] = x[k]);
    }
    std::thread::scope(|s| {
        let all: Vec<_> = a.iter().map(|a| s.spawn(|| mean(a))).collect();
        let b = mean(&b);
        let a: Vec<Vec<f32>> = all.into_iter().map(|a| a.join().unwrap()).collect();
        (0..w * h).map(|i| a[0][i] * c[0][i] + a[1][i] * c[1][i] + a[2][i] * c[2][i] + b[i]).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A red disc on green; the mask knows it only to a cell of 8 pixels.
    #[test]
    fn follows_the_picture() {
        let n = 2048u32;
        let inside = |x: f32, y: f32| (x - 1000.0).hypot(y - 1100.0) < 500.0;
        let p = RgbImage::from_fn(n, n, |x, y| if inside(x as f32, y as f32) { image::Rgb([200, 40, 30]) } else { image::Rgb([30, 120, 60]) });
        // moved by most of a cell
        let m = Mask((0..SIDE * SIDE).map(|i| if inside((i % SIDE) as f32 * 8.0 + 9.0, (i / SIDE) as f32 * 8.0 + 4.0) { 6.0 } else { -6.0 }).collect());
        let c = cut(&p, &m, Area { x: 0, y: 0, w: n, h: n }, FINE).unwrap();
        let wrong = (0..c.alpha.len()).filter(|i| {
            let (x, y) = (*i as u32 % c.area.w + c.area.x, *i as u32 / c.area.w + c.area.y);
            let away = ((x as f32 - 1000.0).hypot(y as f32 - 1100.0) - 500.0).abs();
            away > 4.0 && (c.alpha[*i] > 127) != inside(x as f32, y as f32)
        });
        let wrong = wrong.count();
        assert!(wrong < 1500, "{wrong} pixels");
        assert!(c.area.x.abs_diff(500) < 10 && (c.area.x + c.area.w).abs_diff(1500) < 10, "{:?}", c.area);
    }
}
