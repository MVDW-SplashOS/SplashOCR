//! Masks as the model gives them: 256 by 256, above zero is the object.

use crate::Area;

pub const SIDE: usize = 256;
/// Less certain than this is no object, and a good one.
const SURE: f32 = 0.55;
const GOOD: f32 = 0.8;
/// Less than this is not looked at again.
const DOUBT: f32 = 0.35;
/// A hole smaller than this many cells is none.
const HOLE: usize = 60;
/// A loose piece smaller than this part of all is none.
const CRUMB: usize = 30;
/// What there was no doubt of.
const OUT: f32 = -6.0;

#[derive(Clone, Debug)]
pub struct Mask(pub Vec<f32>);

/// A mask of which only the piece at the point is left.
#[derive(Clone, Debug)]
pub struct Piece {
    pub mask: Mask,
    /// how certain the model is of it, 0 to 1
    pub sure: f32,
    pub size: usize,
}

impl Piece {
    pub fn new(m: Mask, at: (usize, usize)) -> Option<Piece> {
        let (steady, before) = (m.steady(), m.size());
        let mask = m.cleaned(at)?;
        // (many loose bits: it was not sure what it is)
        let size = mask.size();
        let sure = steady * (size as f32 / before as f32).min(1.0);
        (size > 12 && !mask.background()).then_some(Piece { mask, sure, size })
    }

    /// Worth another look, with its place as a hint.
    pub fn doubtful(&self) -> bool {
        (DOUBT..GOOD).contains(&self.sure)
    }
}

/// The largest of them that is good: the car, not its wheel. The model's own
/// score often prefers the wheel.
pub fn whole(mut all: Vec<Piece>) -> Option<Piece> {
    all.retain(|p| p.sure > SURE);
    let best = all.iter().map(|p| p.sure).fold(0.0, f32::max);
    all.retain(|p| p.sure >= GOOD.min(best));
    all.into_iter().max_by_key(|p| p.size)
}

impl Mask {
    pub fn size(&self) -> usize {
        self.0.iter().filter(|l| **l > 0.0).count()
    }

    /// Does it stay the same when one is a little stricter? 0 to 1
    pub fn steady(&self) -> f32 {
        let above = |t: f32| self.0.iter().filter(|l| **l > t).count() as f32;
        above(1.0) / above(-1.0).max(1.0)
    }

    /// Only the piece at this place, without small holes.
    pub fn cleaned(mut self, (x, y): (usize, usize)) -> Option<Mask> {
        let near = |r: usize| {
            let (xs, ys) = (x.saturating_sub(r)..(x + r + 1).min(SIDE), y.saturating_sub(r)..(y + r + 1).min(SIDE));
            ys.flat_map(move |y| xs.clone().map(move |x| y * SIDE + x)).find(|i| self.0[*i] > 0.0)
        };
        let start = near(0).or_else(|| near(2)).or_else(|| near(5))?;
        let mut seen = vec![false; SIDE * SIDE];
        let piece = self.spread(start, true, &mut seen).0;
        let mut mine = vec![false; SIDE * SIDE];
        piece.iter().for_each(|i| mine[*i] = true);
        self.0.iter_mut().zip(&mine).filter(|(l, m)| **l > 0.0 && !**m).for_each(|(l, _)| *l = OUT);
        Some(self.filled())
    }

    fn filled(mut self) -> Mask {
        let mut seen = vec![false; SIDE * SIDE];
        for i in 0..SIDE * SIDE {
            if self.0[i] <= 0.0 && !seen[i] {
                let (hole, open) = self.spread(i, false, &mut seen);
                if !open && hole.len() < HOLE {
                    hole.into_iter().for_each(|i| self.0[i] = 1.0);
                }
            }
        }
        self
    }

    /// Only what is on in `there` too, without the crumbs.
    pub fn within(mut self, there: &Mask) -> Option<Mask> {
        self.0.iter_mut().zip(&there.0).filter(|(_, t)| **t <= 0.0).for_each(|(l, _)| *l = l.min(OUT));
        let least = (self.size() / CRUMB).max(4);
        let mut seen = vec![false; SIDE * SIDE];
        for i in 0..SIDE * SIDE {
            if self.0[i] > 0.0 && !seen[i] {
                let (piece, _) = self.spread(i, true, &mut seen);
                if piece.len() < least {
                    piece.into_iter().for_each(|i| self.0[i] = OUT);
                }
            }
        }
        (self.size() > 0).then(|| self.filled())
    }

    /// `by` cells more on all sides.
    pub fn wider(&self, by: usize) -> Mask {
        let mut out = Mask(vec![-1.0; SIDE * SIDE]);
        for i in (0..SIDE * SIDE).filter(|i| self.0[*i] > 0.0) {
            let (x, y) = (i % SIDE, i / SIDE);
            for v in y.saturating_sub(by)..(y + by + 1).min(SIDE) {
                out.0[v * SIDE + x.saturating_sub(by)..v * SIDE + (x + by + 1).min(SIDE)].fill(1.0);
            }
        }
        out
    }

    /// The cells that hang together with this one, and whether they reach the
    /// side.
    fn spread(&self, start: usize, inside: bool, seen: &mut [bool]) -> (Vec<usize>, bool) {
        let (mut all, mut next, mut open) = (vec![start], 0, false);
        seen[start] = true;
        while next < all.len() {
            let i = all[next];
            next += 1;
            let (x, y) = (i % SIDE, i / SIDE);
            open |= x == 0 || y == 0 || x == SIDE - 1 || y == SIDE - 1;
            let beside = [(x > 0).then(|| i - 1), (x + 1 < SIDE).then(|| i + 1), (y > 0).then(|| i - SIDE), (y + 1 < SIDE).then(|| i + SIDE)];
            for j in beside.into_iter().flatten() {
                if !seen[j] && (self.0[j] > 0.0) == inside {
                    seen[j] = true;
                    all.push(j);
                }
            }
        }
        (all, open)
    }

    /// Sky, snow, a wall: it goes on behind most of the picture.
    fn background(&self) -> bool {
        let on = |i: usize| self.0[i] > 0.0;
        let part = |all: &mut dyn Iterator<Item = usize>| all.filter(|i| on(*i)).count() as f32 / SIDE as f32;
        let sides = [part(&mut (0..SIDE)), part(&mut (0..SIDE).map(|x| (SIDE - 1) * SIDE + x)), part(&mut (0..SIDE).map(|y| y * SIDE)), part(&mut (0..SIDE).map(|y| y * SIDE + SIDE - 1))];
        let (all, long) = (self.size() as f32 / (SIDE * SIDE) as f32, sides.iter().filter(|s| **s > 0.5).count());
        // a road, the sea: all along one side, and not far from it
        let [l, t, r, b] = self.bounds().unwrap_or_default();
        let strip = sides.iter().any(|s| *s > 0.85) && (r - l).min(b - t) < SIDE * 45 / 100;
        all > 0.9 || long >= 3 || (long == 2 && all > 0.4) || strip
    }

    /// The value at a place given in cells, between them as well.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = ((x - 0.5).clamp(0.0, SIDE as f32 - 1.001), (y - 0.5).clamp(0.0, SIDE as f32 - 1.001));
        let (i, j) = (x as usize, y as usize);
        let (a, b) = (x - i as f32, y - j as f32);
        let row = |j: usize| self.0[j * SIDE + i] * (1.0 - a) + self.0[j * SIDE + i + 1] * a;
        row(j) * (1.0 - b) + row(j + 1) * b
    }

    /// The part of it that is of `to`, when it is of `of` itself.
    pub fn part(&self, of: Area, to: Area) -> Mask {
        let place = |i: usize, start: u32, long: u32, of: u32, all: u32| (start as f32 + (i as f32 + 0.5) / SIDE as f32 * long as f32 - of as f32) / all as f32 * SIDE as f32;
        Mask((0..SIDE * SIDE).map(|i| self.at(place(i % SIDE, to.x, to.w, of.x, of.w), place(i / SIDE, to.y, to.h, of.y, of.h))).collect())
    }

    /// 1: the same object.
    pub fn like(&self, o: &Mask) -> f32 {
        let (mut both, mut any) = (0, 0);
        for (a, b) in self.0.iter().zip(&o.0) {
            both += usize::from(*a > 0.0 && *b > 0.0);
            any += usize::from(*a > 0.0 || *b > 0.0);
        }
        both as f32 / any.max(1) as f32
    }

    /// The cells it covers: left, top, right, bottom, the last two not in it.
    pub fn bounds(&self) -> Option<[usize; 4]> {
        let on: Vec<(usize, usize)> = (0..SIDE * SIDE).filter(|i| self.0[*i] > 0.0).map(|i| (i % SIDE, i / SIDE)).collect();
        Some([on.iter().map(|p| p.0).min()?, on.iter().map(|p| p.1).min()?, on.iter().map(|p| p.0).max()? + 1, on.iter().map(|p| p.1).max()? + 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(f: impl Fn(usize, usize) -> bool) -> Mask {
        Mask((0..SIDE * SIDE).map(|i| if f(i % SIDE, i / SIDE) { 5.0 } else { -5.0 }).collect())
    }

    fn square(x: usize, y: usize, a: usize, n: usize) -> bool {
        (a..a + n).contains(&x) && (a..a + n).contains(&y)
    }

    #[test]
    fn only_the_piece_at_the_point() {
        let m = drawn(|x, y| (square(x, y, 20, 50) && !square(x, y, 30, 4)) || square(x, y, 150, 40)).cleaned((25, 25)).unwrap();
        // the other one is gone, the small hole is filled
        assert_eq!((m.size(), m.bounds()), (2500, Some([20, 20, 70, 70])));
        // a ring stays one
        assert_eq!(drawn(|x, y| square(x, y, 20, 50) && !square(x, y, 30, 20)).cleaned((25, 25)).unwrap().size(), 2100);
        // just beside it is on it, further is not
        assert!(drawn(|x, y| square(x, y, 20, 50)).cleaned((17, 40)).is_some());
        assert!(drawn(|x, y| square(x, y, 20, 50)).cleaned((5, 40)).is_none());
    }

    #[test]
    fn the_whole_object() {
        let whole = |all: Vec<Mask>| whole(all.into_iter().filter_map(|m| Piece::new(m, (55, 55))).collect()).map(|p| p.size);
        let (wheel, car) = (drawn(|x, y| square(x, y, 50, 20)), drawn(|x, y| square(x, y, 40, 120)));
        assert_eq!(whole(vec![wheel.clone(), car.clone()]), Some(120 * 120));
        // one that is not sure of itself does not count
        let vague = Mask(car.0.iter().map(|l| l / 10.0).collect());
        assert_eq!(whole(vec![wheel.clone(), vague.clone()]), Some(400));
        assert_eq!(whole(vec![vague]), None);
        // nor does what is behind everything
        assert_eq!(whole(vec![wheel, drawn(|_, y| y > 20)]), Some(400));
        assert_eq!(whole(vec![drawn(|_, _| true)]), None);
        // or a road, but somebody close by is somebody
        assert_eq!(whole(vec![drawn(|_, y| y > 50 && y < 60), drawn(|_, y| y < 100)]), Some(9 * SIDE));
        assert!(whole(vec![drawn(|x, y| y > 200 || (y > 40 && (40..200).contains(&x)))]).is_some());
    }

    #[test]
    fn a_part_of_it() {
        let m = drawn(|x, y| square(x, y, 64, 128));
        let all = Area { x: 0, y: 0, w: 1000, h: 1000 };
        assert!(m.part(all, all).like(&m) > 0.99);
        let close = m.part(all, Area { x: 125, y: 125, w: 750, h: 750 });
        let [a, _, b, _] = close.bounds().unwrap();
        assert!(a.abs_diff(43) < 2 && b.abs_diff(213) < 2, "{a} {b}");
    }
}
