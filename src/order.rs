//! The order the lines are read in: columns one after the other, and what is
//! beside each other from the left. By cutting at the widest gaps.

use crate::Line;

/// A gap between columns, in heights of a line.
const GUTTER: f32 = 1.2;

struct Placed {
    line: Line,
    /// left, top, right, bottom
    around: [f32; 4],
}

pub fn sort(lines: &mut Vec<Line>) {
    let mut all: Vec<Placed> = lines
        .drain(..)
        .map(|line| {
            let of = |k: usize, f: fn(f32, f32) -> f32| line.quad.iter().map(|p| p[k]).reduce(f).unwrap_or(0.0);
            Placed { around: [of(0, f32::min), of(1, f32::min), of(0, f32::max), of(1, f32::max)], line }
        })
        .collect();
    let mut heights: Vec<f32> = all.iter().map(|p| (p.around[3] - p.around[1]).min(p.around[2] - p.around[0])).collect();
    heights.sort_by(f32::total_cmp);
    let height = heights.get(heights.len() / 2).copied().unwrap_or(1.0).max(1.0);
    // scripts from the right, and lines that go down, start at the right
    let right = all.iter().filter(|p| p.line.text.chars().any(|c| ('\u{590}'..'\u{900}').contains(&c)) || p.around[3] - p.around[1] > 1.5 * (p.around[2] - p.around[0]) && p.line.text.chars().count() > 1).count() * 2 > all.len();
    let mut out = Vec::new();
    cut(&mut all, height, right, &mut out);
    *lines = out;
}

/// The gaps across `axis`, the widest first: how wide, and where.
fn gaps(all: &[Placed], axis: usize) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = all.iter().map(|p| (p.around[axis], p.around[axis + 2])).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = spans.first().map_or(0.0, |s| s.1);
    let mut found = Vec::new();
    for (from, to) in spans {
        if from > end {
            found.push((from - end, (from + end) / 2.0));
        }
        end = end.max(to);
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found
}

/// What is right of `at` belongs to what is left of it, line by line: short
/// ones at the same height, as in a list of prices.
fn table(all: &[Placed], at: f32, height: f32) -> bool {
    let middle = |p: &Placed| (p.around[1] + p.around[3]) / 2.0;
    let short = |p: &Placed| p.around[2] - p.around[0] < 8.0 * height;
    all.iter().filter(|p| p.around[0] >= at).all(|p| {
        let beside = all.iter().filter(|q| q.around[2] <= at && (middle(q) - middle(p)).abs() < 0.4 * height).max_by(|a, b| a.around[2].total_cmp(&b.around[2]));
        short(p) && beside.is_some_and(short)
    })
}

fn cut(all: &mut Vec<Placed>, height: f32, right: bool, out: &mut Vec<Line>) {
    if all.len() < 2 {
        return out.extend(all.drain(..).map(|p| p.line));
    }
    // columns need more than one line each: else it is one row
    let beside = gaps(all, 0).into_iter().find(|g| {
        let left = all.iter().filter(|p| p.around[0] < g.1).count();
        g.0 >= GUTTER * height && left > 1 && all.len() - left > 1 && !table(all, g.1, height)
    });
    let below = gaps(all, 1).first().copied();
    let (axis, at) = match (beside, below) {
        (Some(b), Some(u)) if u.0 > b.0 => (1, u.1),
        (Some(b), _) => (0, b.1),
        (None, Some(u)) => (1, u.1),
        (None, None) => {
            // slanted, or in each other: rows by their middles
            all.sort_by(|a, b| (a.around[1] + a.around[3]).total_cmp(&(b.around[1] + b.around[3])));
            let mut rows: Vec<Vec<Placed>> = Vec::new();
            for p in all.drain(..) {
                let middle = (p.around[1] + p.around[3]) / 2.0;
                match rows.last_mut() {
                    Some(r) if middle < r[0].around[3] - 0.25 * (r[0].around[3] - r[0].around[1]) => r.push(p),
                    _ => rows.push(vec![p]),
                }
            }
            for mut r in rows {
                r.sort_by(|a, b| if right { b.around[2].total_cmp(&a.around[2]) } else { a.around[0].total_cmp(&b.around[0]) });
                out.extend(r.into_iter().map(|p| p.line));
            }
            return;
        }
    };
    let (mut first, mut second): (Vec<Placed>, Vec<Placed>) = all.drain(..).partition(|p| p.around[axis] < at);
    if axis == 0 && right {
        std::mem::swap(&mut first, &mut second);
    }
    cut(&mut first, height, right, out);
    cut(&mut second, height, right, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(lines: &[(&str, f32, f32, f32, f32)]) -> String {
        let mut all: Vec<Line> = lines.iter().map(|(t, x, y, w, h)| Line { quad: [[*x, *y], [x + w, *y], [x + w, y + h], [*x, y + h]], text: t.to_string(), at: vec![], sure: 1.0 }).collect();
        sort(&mut all);
        all.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn as_people_read() {
        // a heading over two columns, of which the lines are not at the same height
        assert_eq!(sorted(&[("d", 200.0, 53.0, 150.0, 10.0), ("b", 0.0, 50.0, 150.0, 10.0), ("e", 200.0, 68.0, 150.0, 10.0), ("title", 0.0, 0.0, 350.0, 20.0), ("c", 0.0, 65.0, 150.0, 10.0)]), "title b c d e");
        // a row: what is beside each other
        assert_eq!(sorted(&[("price", 300.0, 1.0, 40.0, 10.0), ("name", 0.0, 0.0, 60.0, 10.0)]), "name price");
        // beside a column: names and prices
        assert_eq!(sorted(&[("a", 0.0, 0.0, 150.0, 10.0), ("b", 0.0, 12.0, 150.0, 10.0), ("bread", 200.0, 0.0, 40.0, 10.0), ("milk", 200.0, 12.0, 40.0, 10.0), ("2.10", 400.0, 0.0, 20.0, 10.0), ("1.35", 400.0, 12.0, 20.0, 10.0)]), "a b bread 2.10 milk 1.35");
        // slanted
        assert_eq!(sorted(&[("2", 100.0, 5.0, 90.0, 14.0), ("1", 0.0, 0.0, 95.0, 14.0), ("3", 0.0, 13.0, 95.0, 14.0)]), "1 2 3");
        assert_eq!(sorted(&[]), "");
    }
}
