//! Where the lines of text are: the model says of every pixel how likely it is
//! in the middle of text, and the spots that makes are the lines (DBNet).

use crate::{cores, load, Point, Quad, FEW};
use image::{imageops, RgbImage};
use rten::{RunOptions, ThreadPool};
use rten_imageproc::{find_contours, RetrievalMode};
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::path::Path;
use std::sync::Arc;

/// A pixel of text, and a line of them.
const PIXEL: f32 = 0.3;
const LINE: f32 = 0.6;
/// The spots are smaller than the text.
const GROW: f32 = 1.5;
/// The longest side the model gets to see, and the most a small picture is
/// enlarged for that.
const LONGEST: f32 = 1600.0;
const ENLARGE: f32 = 2.0;
const MOST: usize = 1000;

/// The longest side for a first look.
const GLIMPSE: f32 = 480.0;

pub fn lines(picture: &RgbImage, models: &Path) -> Result<Vec<Quad>, String> {
    lines_at(picture, models, (LONGEST / longest(picture)).min(ENLARGE))
}

fn longest(picture: &RgbImage) -> f32 {
    picture.width().max(picture.height()).max(1) as f32
}

/// Most of the lines of a large picture, in a tenth of the time. None for a
/// small one: [`lines`] is as fast there.
pub fn glimpse(picture: &RgbImage, models: &Path) -> Result<Option<Vec<Quad>>, String> {
    let long = longest(picture);
    if long * ENLARGE < 2.0 * GLIMPSE {
        return Ok(None);
    }
    lines_at(picture, models, (GLIMPSE / long).min(1.0)).map(Some)
}

fn lines_at(picture: &RgbImage, models: &Path, scale: f32) -> Result<Vec<Quad>, String> {
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    if w < 4.0 || h < 4.0 {
        return Ok(vec![]);
    }
    let side = |n: f32| ((n * scale / 32.0).round() as u32).max(1) * 32;
    let (sw, sh) = (side(w), side(h));
    let small = imageops::resize(picture, sw, sh, imageops::FilterType::Triangle);

    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    // (blue first, as the model has learned it)
    let input = NdTensor::from_fn([1, 3, sh as usize, sw as usize], |[_, c, y, x]| (small.get_pixel(x as u32, y as u32)[2 - c] as f32 / 255.0 - MEAN[c]) / STD[c]);
    let threads = ThreadPool::with_num_threads(cores().min(FEW));
    let options = RunOptions::default().with_thread_pool(Some(Arc::new(threads)));
    let out = load(models, "find")?.run_one(input.view().into(), Some(options)).map_err(|e| e.to_string())?;
    let map: NdTensor<f32, 4> = out.try_into().map_err(|_| "find: another kind of model".to_string())?;
    let map = map.slice((0, 0));
    let mask = map.map(|p| *p > PIXEL);

    let (kx, ky) = (w / sw as f32, h / sh as f32);
    let mut quads = Vec::new();
    for spot in find_contours(mask.view(), RetrievalMode::External).iter().take(MOST) {
        let c = around(spot.iter().map(|p| [p.x as f32, p.y as f32]).collect());
        let (a, b) = (far(c[0], c[1]) + 1.0, far(c[1], c[2]) + 1.0);
        if a.min(b) < 3.0 || inside(&c, |x, y| map.get([y, x]).copied()) < LINE {
            continue;
        }
        let grow = a * b * GROW / (2.0 * (a + b));
        // (nobody writes that small)
        if a.min(b) * kx.min(ky) >= 3.0 {
            quads.push(upright(widen(c, grow)));
        }
    }
    let fit = |[x, y]: Point| [((x + 0.5) * kx).clamp(0.0, w), ((y + 0.5) * ky).clamp(0.0, h)];
    Ok(joined(quads).into_iter().map(|q| q.map(fit)).collect())
}

pub(crate) fn far(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The smallest box around the points; one of its sides lies along their hull.
/// (The one of rten-imageproc makes a line of some boxes.)
fn around(mut points: Vec<Point>) -> Quad {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    let left = |a: Point, b: Point, c: Point| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let half = |points: &mut dyn Iterator<Item = &Point>| {
        let mut hull: Vec<Point> = Vec::new();
        for p in points {
            while hull.len() > 1 && left(hull[hull.len() - 2], hull[hull.len() - 1], *p) <= 0.0 {
                hull.pop();
            }
            hull.push(*p);
        }
        hull
    };
    let mut hull = half(&mut points.iter());
    hull.extend(half(&mut points.iter().rev()));
    // a box that lies straight wins when it is about as small
    let box_along = |u: Point| {
        let (mut x, mut y) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        for p in &hull {
            let (a, b) = (p[0] * u[0] + p[1] * u[1], p[1] * u[0] - p[0] * u[1]);
            x = (x.0.min(a), x.1.max(a));
            y = (y.0.min(b), y.1.max(b));
        }
        let back = |a: f32, b: f32| [a * u[0] - b * u[1], a * u[1] + b * u[0]];
        ((x.1 - x.0 + 1.0) * (y.1 - y.0 + 1.0), [back(x.0, y.0), back(x.1, y.0), back(x.1, y.1), back(x.0, y.1)])
    };
    let mut best = box_along([1.0, 0.0]);
    best.0 *= 0.9;
    for e in hull.windows(2) {
        let d = far(e[0], e[1]);
        if d > 0.0 {
            let new = box_along([(e[1][0] - e[0][0]) / d, (e[1][1] - e[0][1]) / d]);
            if new.0 < best.0 {
                best = new;
            }
        }
    }
    best.1
}

/// Large letters come as words: those next to each other become one line.
fn joined(mut quads: Vec<Quad>) -> Vec<Quad> {
    quads.sort_by(|a, b| a[0][0].total_cmp(&b[0][0]));
    let mut i = 0;
    while i < quads.len() {
        let next = (0..quads.len()).find(|j| *j != i && follows(&quads[i], &quads[*j]));
        let Some(j) = next else {
            i += 1;
            continue;
        };
        let (a, b) = (quads[i], quads[j]);
        // along the first one, as wide as both
        let d = far(a[0], a[1]).max(0.01);
        let u = [(a[1][0] - a[0][0]) / d, (a[1][1] - a[0][1]) / d];
        let (mut top, mut low, mut end) = (0.0f32, far(a[1], a[2]), d);
        for p in b {
            let r = [p[0] - a[0][0], p[1] - a[0][1]];
            end = end.max(r[0] * u[0] + r[1] * u[1]);
            let v = r[1] * u[0] - r[0] * u[1];
            top = top.min(v);
            low = low.max(v);
        }
        let to = |along: f32, down: f32| [a[0][0] + along * u[0] - down * u[1], a[0][1] + along * u[1] + down * u[0]];
        quads[i] = [to(0.0, top), to(end, top), to(end, low), to(0.0, low)];
        quads.remove(j);
        i = 0;
    }
    quads
}

/// `b` goes on where `a` ends: the same height and slant, and no more than a
/// space between them.
fn follows(a: &Quad, b: &Quad) -> bool {
    let (la, lb) = (far(a[0], a[1]).max(0.01), far(b[0], b[1]).max(0.01));
    let (ha, hb) = (far(a[1], a[2]), far(b[1], b[2]));
    let (ua, ub) = ([(a[1][0] - a[0][0]) / la, (a[1][1] - a[0][1]) / la], [(b[1][0] - b[0][0]) / lb, (b[1][1] - b[0][1]) / lb]);
    let middle = |p: Point, q: Point| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
    let (end, start) = (middle(a[1], a[2]), middle(b[0], b[3]));
    let r = [start[0] - end[0], start[1] - end[1]];
    let (gap, off) = (r[0] * ua[0] + r[1] * ua[1], r[1] * ua[0] - r[0] * ua[1]);
    let h = ha.min(hb);
    ha.max(hb) < 1.6 * h && ua[0] * ub[0] + ua[1] * ub[1] > 0.99 && off.abs() < 0.25 * h && (-0.7 * h..0.35 * h).contains(&gap)
}

/// The mean of what is in the quad.
fn inside(c: &Quad, at: impl Fn(usize, usize) -> Option<f32>) -> f32 {
    let (nx, ny) = ((far(c[0], c[1]).ceil() as usize).max(1), (far(c[1], c[2]).ceil() as usize).max(1));
    let (mut sum, mut n) = (0.0, 0.0f32);
    for j in 0..=ny {
        for i in 0..=nx {
            let [x, y] = between(c, i as f32 / nx as f32, j as f32 / ny as f32);
            if let Some(p) = at(x.round().max(0.0) as usize, y.round().max(0.0) as usize) {
                sum += p;
                n += 1.0;
            }
        }
    }
    sum / n.max(1.0)
}

/// The place that is `u` along the top and `v` down.
pub(crate) fn between(c: &Quad, u: f32, v: f32) -> Point {
    [0, 1].map(|k| (c[0][k] * (1.0 - u) + c[1][k] * u) * (1.0 - v) + (c[3][k] * (1.0 - u) + c[2][k] * u) * v)
}

/// Every side `by` further out.
fn widen(c: Quad, by: f32) -> Quad {
    let unit = |a: Point, b: Point| {
        let d = far(a, b);
        if d > 0.0 { [(b[0] - a[0]) / d, (b[1] - a[1]) / d] } else { [0.0, 0.0] }
    };
    // (a spot one pixel wide has no direction there)
    let (mut u, mut v) = (unit(c[0], c[1]), unit(c[1], c[2]));
    if u == [0.0, 0.0] {
        u = [-v[1], v[0]];
    }
    if v == [0.0, 0.0] {
        v = [-u[1], u[0]];
    }
    let go = |p: Point, a: f32, b: f32| [p[0] + (a * u[0] + b * v[0]) * by, p[1] + (a * u[1] + b * v[1]) * by];
    [go(c[0], -1.0, -1.0), go(c[1], 1.0, -1.0), go(c[2], 1.0, 1.0), go(c[3], -1.0, 1.0)]
}

/// The corners in the order the line is read: from the left, or from the top
/// for one that goes down.
fn upright(c: Quad) -> Quad {
    let turned = |by: usize| [0, 1, 2, 3].map(|i| c[(i + by) % 4]);
    let mut all: Vec<Quad> = (0..4).map(turned).collect();
    // the other way round, for corners that go against the clock
    let area = (0..4).map(|i| c[i][0] * c[(i + 1) % 4][1] - c[(i + 1) % 4][0] * c[i][1]).sum::<f32>();
    if area < 0.0 {
        all = all.into_iter().map(|q| [q[0], q[3], q[2], q[1]]).collect();
    }
    // the top edge goes most to the right
    let q = *all.iter().max_by(|a, b| ((a[1][0] - a[0][0]) / far(a[0], a[1]).max(0.01)).total_cmp(&((b[1][0] - b[0][0]) / far(b[0], b[1]).max(0.01)))).unwrap();
    if far(q[1], q[2]) >= 1.5 * far(q[0], q[1]) {
        // on its side: it starts at the top, and the page is to its left
        return [q[1], q[2], q[3], q[0]];
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners() {
        let flat = [[10.0, 10.0], [90.0, 12.0], [90.0, 30.0], [10.0, 28.0]];
        for by in 0..4 {
            assert_eq!(upright([0, 1, 2, 3].map(|i| flat[(i + by) % 4])), flat);
            assert_eq!(upright([3, 2, 1, 0].map(|i| flat[(i + by) % 4])), flat, "against the clock");
        }
        let down = upright([[10.0, 10.0], [30.0, 10.0], [30.0, 200.0], [10.0, 200.0]]);
        assert_eq!((down[0], down[1]), ([30.0, 10.0], [30.0, 200.0]));
    }

    #[test]
    fn boxes() {
        // a flat spot with a dent, and one on its point
        assert_eq!(around(vec![[0.0, 0.0], [50.0, 1.0], [100.0, 0.0], [100.0, 20.0], [0.0, 20.0]]), [[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [0.0, 20.0]]);
        let slanted = around(vec![[0.0, 0.0], [80.0, 60.0], [68.0, 76.0], [-12.0, 16.0], [30.0, 40.0]]);
        let mut sides = [far(slanted[0], slanted[1]), far(slanted[1], slanted[2])];
        sides.sort_by(f32::total_cmp);
        assert!((sides[0] - 20.0).abs() < 0.01 && (sides[1] - 100.0).abs() < 0.01, "{slanted:?}");
        assert_eq!(around(vec![[3.0, 4.0]]), [[3.0, 4.0]; 4]);
    }

    #[test]
    fn words() {
        let word = |x: f32, y: f32, w: f32| [[x, y], [x + w, y], [x + w, y + 20.0], [x, y + 20.0]];
        assert_eq!(joined(vec![word(104.0, 1.0, 50.0), word(0.0, 0.0, 100.0), word(152.0, 0.0, 30.0)]), [[[0.0, 0.0], [182.0, 0.0], [182.0, 21.0], [0.0, 21.0]]]);
        // another column, and the next line
        assert_eq!(joined(vec![word(0.0, 0.0, 100.0), word(120.0, 0.0, 50.0), word(0.0, 24.0, 100.0)]).len(), 3);
    }

    #[test]
    fn wider() {
        assert_eq!(widen([[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [0.0, 5.0]], 2.0), [[-2.0, -2.0], [12.0, -2.0], [12.0, 7.0], [-2.0, 7.0]]);
        // one pixel high
        assert_eq!(widen([[0.0, 0.0], [10.0, 0.0], [10.0, 0.0], [0.0, 0.0]], 1.0)[2], [11.0, 1.0]);
    }
}
