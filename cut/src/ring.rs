//! A line drawn around something: what is inside it, and which of the masks
//! of the model is what was meant.

use crate::mask::{Mask, SIDE};
use crate::{Area, Cut};

/// Lines of a row that are looked at, for a smooth edge.
const FINE: usize = 4;
/// A hand is not exact: this part of the ring beyond it is still inside.
const SLACK: f32 = 0.04;
/// Less than this, and none of the masks is what was meant.
const MEANT: f32 = 0.4;

/// The corners, in pixels of the picture; the last one goes to the first.
#[derive(Clone, Debug)]
pub struct Ring(Vec<(f32, f32)>);

impl Ring {
    /// None when there is nothing in it.
    pub fn new(points: Vec<(f32, f32)>, (w, h): (u32, u32)) -> Option<Ring> {
        let ring = Ring(points.into_iter().map(|(x, y)| (x.clamp(0.0, w as f32), y.clamp(0.0, h as f32))).collect());
        let a = ring.area();
        (ring.0.iter().all(|p| p.0.is_finite() && p.1.is_finite()) && a.w >= 4 && a.h >= 4 && a.x + a.w <= w && a.y + a.h <= h).then_some(ring)
    }

    /// The pixels it is around.
    pub fn area(&self) -> Area {
        let least = |f: fn(&(f32, f32)) -> f32| self.0.iter().map(f).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
        let most = |f: fn(&(f32, f32)) -> f32| self.0.iter().map(f).fold(0.0, f32::max).ceil() as u32;
        let (x, y) = (least(|p| p.0), least(|p| p.1));
        Area { x, y, w: most(|p| p.0).saturating_sub(x), h: most(|p| p.1).saturating_sub(y) }
    }

    /// How much of each of `w` by `h` cells over `of` is inside, 0 to 1. What
    /// it goes around twice is inside too.
    fn inside(&self, of: Area, w: usize, h: usize) -> Vec<f32> {
        let (kx, ky) = (w as f32 / of.w as f32, h as f32 / of.h as f32);
        let p: Vec<(f32, f32)> = self.0.iter().map(|p| ((p.0 - of.x as f32) * kx, (p.1 - of.y as f32) * ky)).collect();
        let mut out = vec![0.0; w * h];
        let mut cross: Vec<(f32, i32)> = vec![];
        for line in 0..h * FINE {
            let y = (line as f32 + 0.5) / FINE as f32;
            cross.clear();
            for (i, a) in p.iter().enumerate() {
                let b = p[(i + 1) % p.len()];
                if (a.1 <= y) != (b.1 <= y) {
                    cross.push((a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0), if a.1 < b.1 { 1 } else { -1 }));
                }
            }
            cross.sort_by(|a, b| a.0.total_cmp(&b.0));
            let row = &mut out[line / FINE * w..][..w];
            let mut round = 0;
            for c in cross.windows(2) {
                round += c[0].1;
                let (l, r) = (c[0].0.clamp(0.0, w as f32), c[1].0.clamp(0.0, w as f32));
                if round != 0 && r > l {
                    for (x, o) in row.iter_mut().enumerate().take(r.ceil() as usize).skip(l as usize) {
                        *o += (r.min(x as f32 + 1.0) - l.max(x as f32)).max(0.0) / FINE as f32;
                    }
                }
            }
        }
        out
    }

    /// All that is inside, as it was drawn.
    pub fn cut(&self) -> Cut {
        let area = self.area();
        let alpha = self.inside(area, area.w as usize, area.h as usize).into_iter().map(|a| (a.min(1.0) * 255.0).round() as u8).collect();
        Cut { area, alpha }
    }

    /// The one of these masks of `of` that was meant: it is inside, and it
    /// reaches the ring on all sides. Nothing of it is outside any more.
    pub fn meant(&self, all: Vec<Mask>, of: Area) -> Option<(f32, Mask)> {
        let inside: Vec<bool> = self.inside(of, SIDE, SIDE).into_iter().map(|a| a > 0.5).collect();
        let ring = Mask(inside.iter().map(|i| if *i { 1.0 } else { -1.0 }).collect());
        let [l, t, r, b] = ring.bounds()?;
        let slack = (((r - l).max(b - t) as f32 * SLACK).round() as usize).max(1);
        let near = ring.wider(slack);
        let best = all.into_iter().filter_map(|m| {
            let (steady, before) = (m.steady(), m.size());
            let m = m.within(&near)?;
            let [ml, mt, mr, mb] = m.bounds()?;
            let reach = ((mr - ml) as f32 / (r - l) as f32).min(1.0) * ((mb - mt) as f32 / (b - t) as f32).min(1.0);
            // (one that goes on outside is of something else, or of more)
            let kept = (m.size() as f32 / before.max(1) as f32).min(1.0);
            Some((steady * kept.powi(3) * reach.sqrt(), m))
        });
        best.max_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 > MEANT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Area = Area { x: 0, y: 0, w: 512, h: 512 };

    fn round(x: f32, y: f32, r: f32, turns: f32) -> Ring {
        Ring::new((0..100).map(|i| (i as f32 / 100.0 * turns * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (x + r * c, y + r * s)).collect(), (512, 512)).unwrap()
    }

    fn square(x: usize, y: usize, n: usize) -> Mask {
        Mask((0..SIDE * SIDE).map(|i| if (x..x + n).contains(&(i % SIDE)) && (y..y + n).contains(&(i / SIDE)) { 5.0 } else { -5.0 }).collect())
    }

    #[test]
    fn what_is_inside() {
        // once around, and further than that
        for turns in [1.0, 1.3, 2.0] {
            let c = round(200.0, 150.0, 100.0, turns).cut();
            let sum = c.alpha.iter().map(|a| *a as f64 / 255.0).sum::<f64>();
            assert!((sum / (std::f64::consts::PI * 1e4) - 1.0).abs() < 0.02, "{turns}: {sum}");
            assert!(c.area.x.abs_diff(100) < 2 && c.area.h.abs_diff(200) < 3, "{:?}", c.area);
        }
        // beyond the picture: up to its edge
        let r = Ring::new(vec![(-50.0, -50.0), (100.0, -50.0), (100.0, 100.0), (-50.0, 100.0)], (512, 512)).unwrap();
        assert_eq!(r.area(), Area { x: 0, y: 0, w: 100, h: 100 });
        assert!(r.cut().alpha.iter().all(|a| *a == 255));
        // nothing in it
        assert!(Ring::new(vec![], (512, 512)).is_none());
        assert!(Ring::new(vec![(5.0, 5.0), (300.0, 6.0)], (512, 512)).is_none());
        assert!(Ring::new(vec![(f32::NAN, 5.0), (300.0, 6.0), (100.0, 200.0)], (512, 512)).is_none());
    }

    #[test]
    fn what_was_meant() {
        // around a square of 60 cells, which is 120 pixels
        let ring = round(260.0, 260.0, 95.0, 1.0);
        let (thing, part, table) = (square(100, 100, 60), square(120, 120, 15), square(0, 60, 196));
        let all = vec![part.clone(), thing.clone(), table.clone()];
        let (sure, m) = ring.meant(all, ALL).unwrap();
        assert!(sure > 0.5 && m.like(&thing) > 0.95, "{sure}");
        // neither a small part of it nor what it lies on
        assert!(ring.meant(vec![part, table], ALL).is_none());
        // two things beside each other
        let two = Mask(square(94, 118, 28).0.iter().zip(&square(136, 118, 28).0).map(|(a, b)| a.max(*b)).collect());
        assert_eq!(ring.meant(vec![two.clone()], ALL).unwrap().1.size(), two.size());
    }
}
