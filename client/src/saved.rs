//! What was read in a file of the user, kept: so that it is there at once the
//! next time, and a search finds the words without reading anything.
//!
//! The words are with the file itself, in its extended attribute
//! `user.splashos.text`: any program can look there, and they go along when it
//! is moved. That is small (a few kB in all), so where every letter is goes to
//! `~/.cache/splash-ocr`. Both say which file they are of (its size and when
//! it was changed), and count no longer once it is another. The file's own
//! content and date stay as they are.

use crate::{Line, Text};
use serde_json::{json, Value};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::io::Write;

const NAME: &std::ffi::CStr = c"user.splashos.text";
/// ext4 has 4 kB for all attributes of a file.
const ROOM: usize = 3000;
/// Moments of a film, and files, that are kept.
const MOMENTS: usize = 300;
const FILES: usize = 4000;

/// Where in a film, in seconds; `None`: a picture.
pub type Moment = Option<f64>;

fn name(at: Moment) -> String {
    at.map_or(String::new(), |t| format!("{t:.3}"))
}

/// Which file it is, as far as its content goes.
fn of(file: &Path) -> Option<Value> {
    let m = file.metadata().ok().filter(|m| m.is_file())?;
    Some(json!([m.size(), m.mtime(), m.mtime_nsec()]))
}

fn place(file: &Path) -> Option<PathBuf> {
    let home = |v: &str| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
    let dir = home("XDG_CACHE_HOME").or_else(|| Some(home("HOME")?.join(".cache")))?.join("splash-ocr");
    let path = file.canonicalize().ok()?;
    // (FNV-1a; the file says which path it is of)
    let hash = path.as_os_str().as_bytes().iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3));
    Some(dir.join(format!("{hash:016x}.json")))
}

fn path_of(file: &Path) -> Value {
    file.canonicalize().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default().into()
}

/// All that is kept of this file, as it is now: moments and what they say.
fn all(file: &Path) -> Option<Vec<Value>> {
    let v: Value = serde_json::from_slice(&std::fs::read(place(file)?).ok()?).ok()?;
    (v["of"] == of(file)? && v["path"] == path_of(file)).then(|| v["read"].as_array().cloned())?
}

/// What was read there before; `Some` without lines when there was nothing.
pub fn kept(file: &Path, at: Moment) -> Option<Text> {
    let at = name(at);
    let one = all(file)?.into_iter().find(|r| r["at"] == at.as_str())?;
    Text::parse(&one.to_string())
}

/// Keeps what was read. A place where that does not work (read only, another
/// file system, no room) is no reason to tell anyone.
pub fn keep(file: &Path, at: Moment, text: &Text) {
    let Some(which) = of(file) else { return };
    let mut read = all(file).unwrap_or_default();
    let name = name(at);
    read.retain(|r| r["at"] != name.as_str());
    let round = |n: f64, by: f64| (n * by).round() / by;
    let line = |l: &Line| {
        let quad = l.quad.map(|p| p.map(|n| round(n, 10.0)));
        let cells: Vec<_> = l.cells.iter().map(|c| [round(c.0, 1e4), round(c.1, 1e4)]).collect();
        json!({"quad": quad, "text": l.text.iter().collect::<String>(), "cells": cells})
    };
    read.push(json!({"at": name, "lines": text.lines.iter().map(line).collect::<Vec<_>>()}));
    let many = read.len().saturating_sub(MOMENTS);
    read.drain(..many);
    write_words(file, &which, words_of(&read));
    if let Some(p) = place(file) {
        let _ = write(&p, &json!({"path": path_of(file), "of": which, "read": read}));
    }
}

fn write(to: &Path, v: &Value) -> std::io::Result<()> {
    let dir = to.parent().unwrap_or(to);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    if !to.exists() {
        // the ones that were used longest ago make room
        let mut all: Vec<_> = std::fs::read_dir(dir)?.flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
        if all.len() >= FILES {
            all.sort();
            all.iter().take(FILES / 10).for_each(|f| drop(std::fs::remove_file(&f.1)));
        }
    }
    let new = to.with_extension(format!("{}.part", std::process::id()));
    let done = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new).and_then(|mut f| f.write_all(v.to_string().as_bytes()));
    let done = done.and_then(|_| std::fs::rename(&new, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Moment and words, in the order of the film.
fn words_of(read: &[Value]) -> Vec<(String, String)> {
    let one = |r: &Value| {
        let lines: Vec<&str> = r["lines"].as_array().into_iter().flatten().filter_map(|l| l["text"].as_str()).collect();
        (r["at"].as_str().unwrap_or("").to_string(), lines.join("\n"))
    };
    let mut all: Vec<_> = read.iter().map(one).collect();
    all.sort_by(|a, b| a.0.parse().unwrap_or(0.0f64).total_cmp(&b.0.parse().unwrap_or(0.0)));
    all
}

fn write_words(file: &Path, which: &Value, mut words: Vec<(String, String)>) {
    // (moments that say the same as the one before: once)
    words.dedup_by(|b, a| a.1 == b.1);
    let mut most = ROOM;
    let v = loop {
        let v = json!({"of": which, "words": words}).to_string();
        if v.len() <= ROOM {
            break v;
        }
        // of each the beginning; when that says little, fewer of them
        most = most * 3 / 4;
        if most < 12 {
            words.pop();
        }
        words.iter_mut().filter(|w| w.1.len() > most).for_each(|w| w.1 = w.1.chars().take(most.max(12)).collect());
    };
    let Ok(path) = CString::new(file.as_os_str().as_bytes()) else { return };
    unsafe { libc::setxattr(path.as_ptr(), NAME.as_ptr(), v.as_ptr().cast(), v.len(), 0) };
}

/// For a search: the words that were read in this file, with their moment.
/// Empty when there are none; `None` when it was not read yet, or changed.
pub fn words(file: &Path) -> Option<Vec<(Moment, String)>> {
    let path = CString::new(file.as_os_str().as_bytes()).ok()?;
    let mut data = vec![0u8; 1 << 16];
    let n = unsafe { libc::getxattr(path.as_ptr(), NAME.as_ptr(), data.as_mut_ptr().cast(), data.len()) };
    data.truncate(usize::try_from(n).ok()?);
    let v: Value = serde_json::from_slice(&data).ok()?;
    if v["of"] != of(file)? {
        return None;
    }
    let one = |w: &Value| Some((w[0].as_str()?.parse().ok(), w[1].as_str()?.to_string()));
    Some(v["words"].as_array()?.iter().filter_map(one).filter(|w| !w.1.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_gone() {
        let dir = std::env::temp_dir().join(format!("splash-ocr-saved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("XDG_CACHE_HOME", dir.join("cache"));
        let f = dir.join("a film.mkv");
        std::fs::write(&f, "one").unwrap();
        let date = f.metadata().unwrap().modified().unwrap();
        let say = |t: &str| Text::parse(&json!({"lines": [{"quad": [[0, 0], [30, 0], [30, 9], [0, 9]], "text": t, "at": (0..t.chars().count()).map(|i| (i as f64 + 0.5) / t.chars().count() as f64).collect::<Vec<_>>()}]}).to_string()).unwrap();
        assert_eq!((kept(&f, None), words(&f)), (None, None));
        keep(&f, Some(12.5), &say("late"));
        keep(&f, Some(2.0), &say("été"));
        keep(&f, Some(3.0), &Text::default());
        let two = say("été");
        assert_eq!(kept(&f, Some(2.0)).unwrap().text((0, 0), (0, 3)), "été");
        assert_eq!(kept(&f, Some(2.0)).unwrap().marks((0, 0), (0, 3)), two.marks((0, 0), (0, 3)));
        assert_eq!((kept(&f, Some(3.0)), kept(&f, Some(4.0))), (Some(Text::default()), None));
        // a file system without attributes has only the other half
        let attributes = words(&f).is_some();
        if attributes {
            assert_eq!(words(&f).unwrap(), [(Some(2.0), "été".into()), (Some(12.5), "late".into())]);
            // moved: the words went along
            let g = dir.join("b.mkv");
            std::fs::rename(&f, &g).unwrap();
            assert_eq!((words(&g).unwrap().len(), kept(&g, Some(2.0))), (2, None));
            std::fs::rename(&g, &f).unwrap();
            // more than fits
            for i in 0..60 {
                keep(&f, Some(100.0 + i as f64), &say(&format!("{i} {}", "word ".repeat(200))));
            }
            let all = words(&f).unwrap();
            assert!(all.len() == 62 && all[1].1 == "late" && all[30].1.contains("word"), "{all:?}");
        }
        assert_eq!(f.metadata().unwrap().modified().unwrap(), date);
        // another film by that name
        std::fs::write(&f, "other").unwrap();
        assert_eq!((kept(&f, Some(2.0)), words(&f)), (None, None));
        // what is broken, or not there
        std::fs::write(place(&f).unwrap(), "{").unwrap();
        keep(&f, None, &say("new"));
        assert!(kept(&f, None).is_some());
        keep(&dir.join("none"), None, &two);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
