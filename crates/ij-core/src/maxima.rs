use crate::{CoreError, ImageDocument, PixelPlane};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MaximaOptions {
    pub prominence: f64,
    pub strict: bool,
    pub exclude_edges: bool,
    pub above_threshold: bool,
    pub light_background: bool,
}
impl Default for MaximaOptions {
    fn default() -> Self {
        Self {
            prominence: 10.,
            strict: false,
            exclude_edges: false,
            above_threshold: false,
            light_background: false,
        }
    }
}

pub const MAXIMUM: u8 = 1;
const LISTED: u8 = 2;
pub const PROCESSED: u8 = 4;
pub const MAX_AREA: u8 = 8;
pub const EQUAL: u8 = 16;
pub const MAX_POINT: u8 = 32;

#[derive(Debug)]
pub struct MaximaAnalysis {
    pub points: Vec<(i32, i32)>,
    pub types: Vec<u8>,
    /// Ascending by quantized height, then linear offset.
    pub candidates: Vec<usize>,
    pub values: Vec<f32>,
    pub global_min: f32,
    pub global_max: f32,
    pub threshold: Option<f64>,
}

fn neighbors(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ]
    .into_iter()
    .filter_map(move |(dx, dy)| {
        let x = x.checked_add_signed(dx)?;
        let y = y.checked_add_signed(dy)?;
        (x < w && y < h).then(|| y * w + x)
    })
}

impl ImageDocument {
    pub fn find_maxima(&self, o: MaximaOptions) -> Result<MaximaAnalysis, CoreError> {
        let (w, h) = (self.width as usize, self.height as usize);
        let roi = self.roi.as_ref().filter(|r| r.is_area());
        let (x, y, rw, rh) = match roi {
            Some(r) => r.clipped_bounds(self.width, self.height)?,
            None => (0, 0, self.width, self.height),
        };
        let mask = roi
            .map(|r| r.raster_mask(self.width, self.height))
            .transpose()?
            .flatten();
        let inside = |i: usize| {
            let (a, b) = ((i % w) as u32, (i / w) as u32);
            a >= x && a < x + rw && b >= y && b < y + rh
        };
        let edge = |i: usize| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1;
        let invert = self.current_lut_is_inverted() ^ o.light_background;
        let values: Vec<f32> = (0..w * h)
            .map(|i| {
                let v = self.pixel_value((i % w) as i32, (i / w) as i32) as f32;
                if !invert {
                    return v;
                }
                if self.density.is_some() {
                    return -v;
                }
                match self.plane() {
                    PixelPlane::Gray32(_) => {
                        self.display_range.max as f32 - (v - self.display_range.min as f32)
                    }
                    PixelPlane::Gray16(_) => (self.display_range.max as f32
                        - (v - self.display_range.min as f32))
                        .clamp(0., 65535.),
                    _ => 255. - v,
                }
            })
            .collect();
        let (mut lo, mut hi) = (f32::MAX, -f32::MAX);
        for i in (0..values.len()).filter(|&i| inside(i)) {
            if values[i] < lo {
                lo = values[i]
            }
            if values[i] > hi {
                hi = values[i]
            }
        }
        let range = hi - lo;
        let threshold = self
            .threshold
            .filter(|_| o.above_threshold && !invert)
            .map(|t| {
                let lower = if self.density.is_some() && t.lower > 0. {
                    self.density_value(t.lower.trunc()) as f32 as f64
                } else {
                    t.lower
                };
                lower - range as f64 * 1e-6
            });
        let mut types = vec![0; w * h];
        let mut candidates = vec![];
        if hi > lo && (!o.strict || range as f64 > o.prominence) {
            for i in (0..values.len()).filter(|&i| inside(i)) {
                let v = values[i];
                if v == lo
                    || o.exclude_edges && edge(i)
                    || threshold.is_some_and(|t| (v as f64) < t)
                    || neighbors(i, w, h).any(|j| values[j] > v)
                {
                    continue;
                }
                types[i] = MAXIMUM;
                candidates.push(i);
            }
        }
        let factor = (2e9 / range as f64) as f32;
        candidates.sort_unstable_by_key(|&i| (((values[i] - lo) * factor) as i32, i));
        let error = if matches!(self.plane(), PixelPlane::Gray32(_)) {
            1.1 * (range / 2e9)
        } else {
            0.
        };
        let mut points = vec![];
        let mut queue = Vec::new();
        if candidates.is_empty() {
            types.fill(PROCESSED | MAX_AREA)
        }
        for &candidate in candidates.iter().rev() {
            if types[candidate] & PROCESSED != 0 {
                continue;
            }
            let mut seed = candidate;
            loop {
                let mut peak = values[seed];
                queue.clear();
                queue.push(seed);
                types[seed] |= LISTED | EQUAL;
                let mut valid = true;
                let mut retry = false;
                let mut k = 0;
                while k < queue.len() {
                    let i = queue[k];
                    k += 1;
                    for j in neighbors(i, w, h) {
                        if types[j] & LISTED != 0 {
                            continue;
                        }
                        let v = values[j];
                        if types[j] & PROCESSED != 0 || v > peak + error {
                            valid = false;
                            break;
                        }
                        if v >= peak - o.prominence as f32 {
                            if v > peak {
                                seed = j;
                                peak = v;
                                retry = true
                            }
                            queue.push(j);
                            types[j] |= LISTED;
                            if o.exclude_edges && edge(j) && (o.strict || v >= peak) {
                                valid = false;
                                break;
                            }
                            if v == peak {
                                types[j] |= EQUAL
                            }
                        }
                    }
                }
                // Quantization may put a slightly lower float peak first (MaximumFinder.java:725).
                if retry {
                    for &i in &queue {
                        types[i] = 0
                    }
                    continue;
                }
                let (mut sx, mut sy, mut n) = (0., 0., 0.);
                for &i in &queue {
                    types[i] = (types[i] & !LISTED) | PROCESSED;
                    if !valid {
                        types[i] &= !EQUAL;
                        continue;
                    }
                    types[i] |= MAX_AREA;
                    if types[i] & EQUAL != 0 {
                        sx += (i % w) as f64;
                        sy += (i / w) as f64;
                        n += 1.
                    }
                }
                if valid {
                    let mut best = seed;
                    let mut distance = f64::INFINITY;
                    for &i in &queue {
                        if types[i] & EQUAL == 0 {
                            continue;
                        }
                        let d =
                            (sx / n - (i % w) as f64).powi(2) + (sy / n - (i / w) as f64).powi(2);
                        if d < distance {
                            best = i;
                            distance = d
                        }
                    }
                    types[best] |= MAX_POINT;
                    let (a, b) = ((best % w) as u32, (best / w) as u32);
                    if inside(best) && mask.as_ref().is_none_or(|m| m.contains(a, b)) {
                        points.push((a as i32, b as i32))
                    }
                }
                break;
            }
        }
        Ok(MaximaAnalysis {
            points,
            types,
            candidates,
            values,
            global_min: lo,
            global_max: hi,
            threshold,
        })
    }
}

mod watershed;

impl MaximaAnalysis {
    pub fn binary_mask(&self, doc: &ImageDocument, within: bool) -> Result<Vec<u8>, CoreError> {
        let flag = if within { MAX_AREA } else { MAX_POINT };
        let roi = doc.roi.as_ref().filter(|r| r.is_area());
        let mask = roi
            .map(|r| r.raster_mask(doc.width, doc.height))
            .transpose()?
            .flatten();
        let (x, y, w, h) = match roi {
            Some(r) => r.clipped_bounds(doc.width, doc.height)?,
            None => (0, 0, doc.width, doc.height),
        };
        Ok(self
            .types
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let (a, b) = (
                    (i % doc.width as usize) as u32,
                    (i / doc.width as usize) as u32,
                );
                if t & flag != 0
                    && a >= x
                    && a < x + w
                    && b >= y
                    && b < y + h
                    && mask.as_ref().is_none_or(|m| m.contains(a, b))
                {
                    255
                } else {
                    0
                }
            })
            .collect())
    }
}
