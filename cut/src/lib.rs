//! Cuts the object at a point out of a picture.
//!
//! The model is Meta's Segment Anything 2.1, the tiny one with 8-bit weights
//! (see `models-cut.txt`), run by RTen on the processor. It looks at the whole
//! picture once ([`Eye::look`]) and answers for any point of it ([`Eye::object`]).
//! Its masks are 256 pixels wide: [`Eye::closer`] looks again at only the
//! object, and [`edge`] follows the edges of the picture itself.
//! Nothing leaves the computer.

pub mod edge;
pub mod mask;
pub mod ring;

use image::{imageops, RgbImage};
use mask::{Mask, Piece, SIDE};
use ring::Ring;
use rten::{Model, Value};
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::path::{Path, PathBuf};

/// What the model gets to see, whatever the shape of the picture.
const SEES: u32 = 1024;
/// Around the object, when it is looked at closer.
const AROUND: f32 = 0.12;
/// An object larger than this part of the picture is not looked at again.
const CLOSE: f32 = 0.75;
/// The same for a ring: the model takes what is around a thing for a part of it
/// when it sees little of that.
const BESIDE: f32 = 1.0;
const NEARER: f32 = 0.9;

pub fn models() -> PathBuf {
    std::env::var_os("SPLASH_CUT_MODELS").map_or("/usr/share/splash-cut".into(), PathBuf::from)
}

/// Left, top, width and height, in pixels of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// How much of each pixel of the area belongs to the object.
#[derive(Clone, Debug)]
pub struct Cut {
    pub area: Area,
    pub alpha: Vec<u8>,
}

pub struct Eye {
    see: Model,
    find: Model,
}

/// A picture, or a part of one, that was looked at.
pub struct Seen {
    area: Area,
    features: Vec<Value>,
}

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Eye {
    pub fn open(models: &Path) -> Result<Eye, String> {
        let load = |name: &str| {
            let path = models.join(name);
            Model::load_file(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        Ok(Eye { see: load("vision_encoder_int8.onnx")?, find: load("prompt_encoder_mask_decoder.onnx")? })
    }

    pub fn look(&self, picture: &RgbImage) -> Result<Seen, String> {
        self.look_at(picture, Area { x: 0, y: 0, w: picture.width(), h: picture.height() })
    }

    fn look_at(&self, picture: &RgbImage, area: Area) -> Result<Seen, String> {
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let part = imageops::crop_imm(picture, area.x, area.y, area.w, area.h);
        let small = imageops::resize(&*part, SEES, SEES, imageops::FilterType::Triangle);
        let n = SEES as usize;
        let input = NdTensor::from_fn([1, 3, n, n], |[_, c, y, x]| (small.get_pixel(x as u32, y as u32)[c] as f32 / 255.0 - MEAN[c]) / STD[c]);
        let id = |name: &str| self.see.node_id(name).map_err(fail);
        let out = [id("image_embeddings.0")?, id("image_embeddings.1")?, id("image_embeddings.2")?];
        let features = self.see.run(vec![(id("pixel_values")?, input.into())], &out, None).map_err(fail)?;
        Ok(Seen { area, features })
    }

    /// The three masks for a point or a box of the picture, or both.
    fn masks(&self, seen: &Seen, at: Option<(f32, f32)>, around: Option<Area>) -> Result<Vec<Mask>, String> {
        let a = seen.area;
        let fit = |x: f32, y: f32| [(x - a.x as f32) / a.w as f32 * SEES as f32, (y - a.y as f32) / a.h as f32 * SEES as f32];
        let boxes: Vec<f32> = around.iter().flat_map(|b| [fit(b.x as f32, b.y as f32), fit((b.x + b.w) as f32, (b.y + b.h) as f32)].concat()).collect();
        // (it does not take none: one that is no point)
        let (point, kind) = at.map_or(([0.0; 2], -1i32), |(x, y)| (fit(x, y), 1));
        let id = |name: &str| self.find.node_id(name).map_err(fail);
        let mut ins: Vec<(rten::NodeId, rten::ValueOrView)> = vec![
            (id("input_points")?, NdTensor::from_data([1, 1, 1, 2], point.to_vec()).into()),
            (id("input_labels")?, NdTensor::from_data([1, 1, 1], vec![kind]).into()),
            (id("input_boxes")?, NdTensor::from_data([1, boxes.len() / 4, 4], boxes).into()),
        ];
        for (i, f) in seen.features.iter().enumerate() {
            ins.push((id(&format!("image_embeddings.{i}"))?, f.as_view().into()));
        }
        let out = self.find.run(ins, &[id("pred_masks")?], None).map_err(fail)?;
        let all: NdTensor<f32, 5> = out.into_iter().next().and_then(|v| v.try_into().ok()).ok_or("find: another kind of model")?;
        Ok(all.to_vec().chunks_exact(SIDE * SIDE).map(|m| Mask(m.to_vec())).collect())
    }

    /// The object at this point, quickly; nothing when there is only
    /// background.
    pub fn object(&self, picture: &RgbImage, seen: &Seen, at: (f32, f32)) -> Result<Option<Found>, String> {
        let a = seen.area;
        let cell = (((at.0 - a.x as f32) / a.w as f32 * SIDE as f32) as usize, ((at.1 - a.y as f32) / a.h as f32 * SIDE as f32) as usize);
        let mut all: Vec<Piece> = self.masks(seen, Some(at), None)?.into_iter().filter_map(|m| Piece::new(m, cell)).collect();
        let best = mask::whole(all.clone()).map_or(0, |p| p.size);
        // something larger that it is not sure of: asked again, about that
        if let Some(p) = all.iter().filter(|p| p.doubtful() && p.size > best).max_by(|a, b| a.sure.total_cmp(&b.sure)) {
            let [l, t, r, b] = p.mask.bounds().unwrap_or_default().map(|c| c as f32 / SIDE as f32);
            let (w, h) = (a.w as f32, a.h as f32);
            let there = Area { x: a.x + (l * w) as u32, y: a.y + (t * h) as u32, w: ((r - l) * w).ceil() as u32, h: ((b - t) * h).ceil() as u32 };
            let again = self.masks(seen, Some(at), Some(there))?.into_iter().filter_map(|m| Piece::new(m, cell)).filter(|n| n.mask.like(&p.mask) > 0.7);
            let again: Vec<Piece> = again.collect();
            all.extend(again);
        }
        Ok(mask::whole(all).and_then(|p| Found::new(picture, p.mask, a, at, edge::QUICK)))
    }

    /// The same object from closer by, or with a finer edge when that shows
    /// another one or is not closer. None: it is as good as it gets.
    pub fn closer(&self, picture: &RgbImage, found: &Found) -> Result<Option<Found>, String> {
        let (o, p) = (found.cut.area, (picture.width() as f32, picture.height() as f32));
        let part = grown(o, AROUND, picture);
        let finer = || (o.w.max(o.h) > edge::QUICK).then(|| Found::new(picture, found.mask.clone(), found.of, found.at, edge::FINE)).flatten();
        if (part.w as f32 / p.0).max(part.h as f32 / p.1) > CLOSE {
            return Ok(finer());
        }
        let seen = self.look_at(picture, part)?;
        let before = found.mask.part(found.of, part);
        let all = self.masks(&seen, Some(found.at), Some(o))?;
        let cell = (((found.at.0 - part.x as f32) / part.w as f32 * SIDE as f32) as usize, ((found.at.1 - part.y as f32) / part.h as f32 * SIDE as f32) as usize);
        let same = all.into_iter().filter_map(|m| m.cleaned(cell)).map(|m| (m.like(&before), m)).max_by(|a, b| a.0.total_cmp(&b.0));
        Ok(same.filter(|s| s.0 > 0.75).and_then(|(_, m)| Found::new(picture, m, part, found.at, edge::FINE)).or_else(finer))
    }

    /// What this ring was drawn around, in what was seen; with how sure that
    /// is.
    fn meant(&self, seen: &Seen, ring: &Ring) -> Result<Option<(f32, Mask)>, String> {
        let Some((sure, m)) = ring.meant(self.masks(seen, None, Some(ring.area()))?, seen.area) else { return Ok(None) };
        // (once more with its own place: the ring is not that exact)
        let (a, [l, t, r, b]) = (seen.area, m.bounds().unwrap_or_default().map(|c| c as f32 / SIDE as f32));
        let (w, h) = (a.w as f32, a.h as f32);
        let there = Area { x: a.x + (l * w) as u32, y: a.y + (t * h) as u32, w: ((r - l) * w).ceil() as u32, h: ((b - t) * h).ceil() as u32 };
        let again = ring.meant(self.masks(seen, None, Some(there))?, a);
        Ok(again.filter(|n| n.0 > sure).or(Some((sure, m))))
    }

    /// The object in the ring, quickly; nothing when that takes a closer look.
    pub fn ringed(&self, picture: &RgbImage, seen: &Seen, ring: &Ring) -> Result<Option<Around>, String> {
        let Some((sure, mask)) = self.meant(seen, ring)? else { return Ok(None) };
        Ok(edge::cut(picture, &mask, seen.area, edge::QUICK).map(|cut| Around { cut, sure, mask, of: seen.area }))
    }

    /// The same from closer by. What is no object to the model comes off as
    /// the ring was drawn: somebody wants it.
    pub fn ringed_closer(&self, picture: &RgbImage, first: Option<&Around>, ring: &Ring) -> Result<Cut, String> {
        let part = grown(ring.area(), BESIDE, picture);
        let nearer = (part.w as f32 / picture.width() as f32).max(part.h as f32 / picture.height() as f32) <= NEARER;
        let next = if nearer { self.meant(&self.look_at(picture, part)?, ring)? } else { None };
        // (from closer by it is right, unless it is much less sure of it)
        let next = next.filter(|n| first.is_none_or(|f| n.0 > f.sure - 0.15)).and_then(|(_, m)| edge::cut(picture, &m, part, edge::FINE));
        Ok(next.or_else(|| first.and_then(|f| edge::cut(picture, &f.mask, f.of, edge::FINE))).unwrap_or_else(|| ring.cut()))
    }
}

/// What is in a ring, and what is needed to make it sharper.
pub struct Around {
    pub cut: Cut,
    pub sure: f32,
    mask: Mask,
    of: Area,
}

/// An object, and what is needed to look at it again.
pub struct Found {
    pub cut: Cut,
    mask: Mask,
    /// what the mask is of
    of: Area,
    at: (f32, f32),
}

impl Found {
    fn new(picture: &RgbImage, mask: Mask, of: Area, at: (f32, f32), works: u32) -> Option<Found> {
        let cut = edge::cut(picture, &mask, of, works)?;
        Some(Found { cut, mask, of, at })
    }
}

fn grown(a: Area, by: f32, picture: &RgbImage) -> Area {
    let more = (a.w.max(a.h) as f32 * by).ceil() as u32 + 4;
    let (x, y) = (a.x.saturating_sub(more), a.y.saturating_sub(more));
    Area { x, y, w: (a.x + a.w + more).min(picture.width()) - x, h: (a.y + a.h + more).min(picture.height()) - y }
}
