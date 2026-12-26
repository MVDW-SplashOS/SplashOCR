//! Cutting an object out of a picture: asks `splash-cut`, which looks at the
//! picture once and then answers for any point of it.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn program() -> OsString {
    std::env::var_os("SPLASH_CUT").unwrap_or_else(|| "splash-cut".into())
}

/// Whether this system can cut objects out.
pub fn can_cut() -> bool {
    crate::runs(&program())
}

/// The place of an object in the picture, and how much of each pixel there
/// belongs to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub alpha: Vec<u8>,
}

/// A picture that objects can be cut out of. Its program ends with it.
pub struct Cutter {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Drop for Cutter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Cutter {
    /// `picture`: as [`crate::picture`] makes it. It is looked at right away,
    /// which takes most of a second; this only waits until it is sent.
    pub fn new(picture: &[u8]) -> Result<Cutter, String> {
        let mut child = Command::new(program())
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("splash-cut: {e}"))?;
        let (to, from) = (child.stdin.take(), child.stdout.take().expect("a pipe"));
        let mut c = Cutter { child, to, from: BufReader::new(from) };
        c.send(picture)?;
        Ok(c)
    }

    fn send(&mut self, what: &[u8]) -> Result<(), String> {
        let to = self.to.as_mut().ok_or("splash-cut: no pipe")?;
        to.write_all(what).and_then(|_| to.flush()).map_err(|e| format!("splash-cut: {e}"))
    }

    /// The object at a pixel of the picture. `each` gets it as soon as it is
    /// known, and once more when its edge is sharper. False: there is none.
    pub fn object(&mut self, x: f64, y: f64, each: impl FnMut(Cut)) -> Result<bool, String> {
        self.ask(format!("{x:.1} {y:.1}\n"), each)
    }

    /// The same for what a line was drawn around, given as its corners. There
    /// is always something in it, unless it goes around nothing.
    pub fn around(&mut self, line: &[(f64, f64)], each: impl FnMut(Cut)) -> Result<bool, String> {
        let corners: String = line.iter().map(|(x, y)| format!(" {x:.1},{y:.1}")).collect();
        self.ask(format!("around{corners}\n"), each)
    }

    fn ask(&mut self, what: String, mut each: impl FnMut(Cut)) -> Result<bool, String> {
        self.send(what.as_bytes())?;
        loop {
            let mut line = String::new();
            self.from.read_line(&mut line).map_err(|e| format!("splash-cut: {e}"))?;
            let words: Vec<&str> = line.split_whitespace().collect();
            let (cut, more) = match words[..] {
                ["nothing"] => return Ok(false),
                ["object", x, y, w, h, more] => {
                    let n = |t: &str| t.parse::<usize>().ok().filter(|n| *n < 1 << 20);
                    let (Some(x), Some(y), Some(w), Some(h)) = (n(x), n(y), n(w), n(h)) else { return Err(format!("splash-cut: {line}")) };
                    (Cut { x, y, w, h, alpha: vec![] }, more == "more")
                }
                _ => return Err("splash-cut stopped".into()),
            };
            let mut alpha = vec![0; cut.w * cut.h];
            self.from.read_exact(&mut alpha).map_err(|e| format!("splash-cut: {e}"))?;
            each(Cut { alpha, ..cut });
            if !more {
                return Ok(true);
            }
        }
    }
}

impl Cut {
    /// The object by itself: 4 bytes a pixel, red first, of the picture it was
    /// cut out of (as wide as `width`). A pixel that is only partly of the
    /// object has something of the background in its colour; it gets the
    /// colour of the object beside it.
    pub fn out_of(&self, rgba: &[u8], width: usize) -> Vec<u8> {
        const REACH: isize = 4;
        let at = |x: usize, y: usize| ((self.y + y) * width + self.x + x) * 4;
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for y in 0..self.h {
            for x in 0..self.w {
                let (a, i) = (self.alpha[y * self.w + x], at(x, y));
                let Some(p) = rgba.get(i..i + 4).filter(|_| a > 0) else {
                    out.extend([0; 4]);
                    continue;
                };
                let mut c = [p[0], p[1], p[2]];
                if a < 250 {
                    let (mut sum, mut n) = ([0u32; 3], 0u32);
                    for v in (y as isize - REACH).max(0) as usize..(y + REACH as usize + 1).min(self.h) {
                        for u in (x as isize - REACH).max(0) as usize..(x + REACH as usize + 1).min(self.w) {
                            if self.alpha[v * self.w + u] >= 250 {
                                let q = &rgba[at(u, v)..][..3];
                                (0..3).for_each(|k| sum[k] += q[k] as u32);
                                n += 1;
                            }
                        }
                    }
                    if n > 0 {
                        let part = a as u32;
                        c = [0, 1, 2].map(|k| ((c[k] as u32 * part + sum[k] / n * (255 - part)) / 255) as u8);
                    }
                }
                out.extend([c[0], c[1], c[2], (a as u32 * p[3] as u32 / 255) as u8]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_and_cut_out() {
        let dir = std::env::temp_dir().join(format!("splash-cut-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("cut");
        // (a picture of 3 by 1; what it is asked is written down)
        let head = crate::picture(3, 1, &[]).len() + 12;
        std::fs::write(&f, format!("#!/bin/sh\nhead -c {head} > {0}/picture\nread a; echo \"$a\" > {0}/asked\nprintf 'object 1 0 2 1 more\\n\\377\\377object 1 0 2 1 last\\n\\377\\100'\nread a; echo \"$a\" >> {0}/asked; echo nothing\nread a\n", dir.display())).unwrap();
        std::fs::set_permissions(&f, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::env::set_var("SPLASH_CUT", &f);
        assert!(can_cut());
        let p = [9, 9, 9, 255, 200, 0, 0, 255, 0, 200, 0, 255];
        let mut c = Cutter::new(&crate::picture(3, 1, &p)).unwrap();
        let mut all = vec![];
        assert!(c.object(1.5, 0.5, |c| all.push(c)).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("asked")).unwrap(), "1.5 0.5\n");
        assert_eq!((all.len(), &all[1]), (2, &Cut { x: 1, y: 0, w: 2, h: 1, alpha: vec![255, 64] }));
        // the edge has more of the red of the object than of the green behind
        assert_eq!(all[1].out_of(&p, 3), [200, 0, 0, 255, 149, 50, 0, 64]);
        assert!(!c.around(&[(0.0, 0.0), (3.0, 0.25), (3.0, 1.0)], |_| panic!()).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("asked")).unwrap(), "1.5 0.5\naround 0.0,0.0 3.0,0.2 3.0,1.0\n");
        // it ends: an error, not for ever
        assert!(c.object(0.0, 0.0, |_| panic!()).is_err());
        std::env::set_var("SPLASH_CUT", dir.join("none"));
        assert!(!can_cut() && Cutter::new(&[]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
