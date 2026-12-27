//! Process > Enhance Contrast (ij.plugin.ContrastEnhancer).
use crate::{
    filters::FilterRegion, rgb_to_byte, CoreError, DisplayLutSnapshot, DisplayRange, ImageDocument,
    PixelPlane,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnhanceOptions {
    pub saturated: f64,
    pub normalize: bool,
    pub update: bool,
    pub equalize: bool,
    pub classic: bool,
    pub process_all: bool,
    pub use_stack_histogram: bool,
}
impl Default for EnhanceOptions {
    fn default() -> Self {
        Self {
            saturated: 0.35,
            normalize: false,
            update: false,
            equalize: false,
            classic: false,
            process_all: false,
            use_stack_histogram: false,
        }
    }
}
impl EnhanceOptions {
    pub fn for_image(mut self, doc: &ImageDocument) -> Self {
        let composite = doc.composite_display.is_some();
        self.normalize &= !composite && !matches!(doc.plane(), PixelPlane::ColorRgb(_));
        self.update &= !composite && doc.roi.as_ref().is_some_and(|r| r.is_area());
        if composite || doc.stack_size() == 1 {
            self.process_all = false;
            self.use_stack_histogram = false;
        }
        self
    }
}

fn indices(region: &FilterRegion, width: u32) -> impl Iterator<Item = usize> + '_ {
    (region.y..region.y + region.height).flat_map(move |y| {
        (region.x..region.x + region.width).filter_map(move |x| {
            region
                .mask
                .as_ref()
                .is_none_or(|m| m.contains(x, y))
                .then_some((y * width + x) as usize)
        })
    })
}

struct Histogram {
    bins: Vec<u64>,
    origin: f64,
    step: f64,
}

impl Histogram {
    fn new(planes: &[PixelPlane], region: &FilterRegion, width: u32) -> Self {
        let values = || {
            planes
                .iter()
                .flat_map(|plane| {
                    indices(region, width).map(move |i| match plane {
                        PixelPlane::ColorRgb(p) => f64::from(rgb_to_byte(p[i])),
                        _ => plane.sample_f64(i),
                    })
                })
                .filter(|v| v.is_finite())
        };
        let mut bins = vec![
            0;
            if matches!(planes[0], PixelPlane::Gray16(_)) {
                65536
            } else {
                256
            }
        ];
        let (origin, step, scale) = if matches!(planes[0], PixelPlane::Gray32(_)) {
            let (lo, hi) = values().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
            (lo, (hi - lo) / 256., 256. / (hi - lo))
        } else {
            (0., 1., 1.)
        };
        for v in values() {
            let i = (((v - origin) * scale) as usize).min(bins.len() - 1);
            bins[i] += 1;
        }
        Self { bins, origin, step }
    }

    fn equalization_table(&self, classic: bool) -> Vec<u16> {
        let max = self.bins.len() - 1;
        let weight = |i: usize| {
            let count = self.bins[i];
            if classic || count < 2 {
                count as f64
            } else {
                (count as f64).sqrt()
            }
        };
        let mut sum = weight(0);
        for i in 1..max {
            sum += 2. * weight(i);
        }
        sum += weight(max);
        let scale = max as f64 / sum;
        let mut table = vec![0; max + 1];
        sum = weight(0);
        for (i, value) in table.iter_mut().enumerate().take(max).skip(1) {
            let delta = weight(i);
            sum += delta;
            *value = crate::java_round_to_i32(sum * scale) as u16;
            sum += delta;
        }
        table[max] = max as u16;
        table
    }

    fn limits(&self, saturated: f64) -> Option<DisplayRange> {
        // ContrastEnhancer.java 176-205 clips two independent tails.
        let threshold =
            (self.bins.iter().sum::<u64>() as f64 * saturated.clamp(0., 100.) / 200.) as u64;
        let mut total = 0;
        let lo = self.bins.iter().position(|n| {
            total += n;
            total > threshold
        })?;
        total = 0;
        let hi = self.bins.iter().rposition(|n| {
            total += n;
            total > threshold
        })?;
        (hi > lo).then_some(DisplayRange {
            min: self.origin + lo as f64 * self.step,
            max: self.origin + hi as f64 * self.step,
        })
    }
}

fn apply_table(plane: &mut PixelPlane, table: &[u16], pixels: impl Iterator<Item = usize>) -> bool {
    let mut changed = false;
    match plane {
        PixelPlane::Gray8(p) | PixelPlane::Color256 { pixels: p, .. } => {
            for i in pixels {
                let next = table[p[i] as usize] as u8;
                changed |= p[i] != next;
                p[i] = next;
            }
        }
        PixelPlane::Gray16(p) => {
            for i in pixels {
                let next = table[p[i] as usize];
                changed |= p[i] != next;
                p[i] = next;
            }
        }
        PixelPlane::ColorRgb(p) => {
            for i in pixels {
                let c = p[i];
                let map = |shift: u32| u32::from(table[((c >> shift) & 255) as usize]);
                let next = 0xff000000 | (map(16) << 16) | (map(8) << 8) | map(0);
                changed |= p[i] != next;
                p[i] = next;
            }
        }
        PixelPlane::Gray32(_) => unreachable!("FloatProcessor.applyTable is a no-op"),
    }
    changed
}

impl ImageDocument {
    /// Returns whether any stored pixel changed, independent of display range.
    pub fn enhance_contrast(&mut self, options: EnhanceOptions) -> Result<bool, CoreError> {
        let options = options.for_image(self);
        let region = self.filter_region()?;
        // Undo.TRANSFORM only snapshots small single images and composites
        // in composite mode (Undo.java 60-64).
        let bytes = match self.plane().bit_depth() {
            8 => 1,
            16 => 2,
            _ => 4,
        };
        let undo = self.stack_size() == 1
            || self
                .composite_display
                .as_ref()
                .is_some_and(|d| d.mode == crate::CompositeDisplayMode::Composite);
        if undo && self.plane().len() * self.stack_size() * bytes < 209_715_200 {
            self.save_snapshot();
            self.snapshot_display_range = Some(self.display_range);
            self.snapshot_byte_lut_unscaled = Some(self.byte_lut_unscaled);
            self.snapshot_lut = Some(DisplayLutSnapshot {
                display_lut: self.display_lut.clone(),
                byte_lut_range: self.byte_lut_range,
            });
        } else {
            self.clear_snapshot();
        }
        let normalize = options.normalize || (options.process_all && !options.equalize);
        let changed = if options.equalize {
            self.equalize_histogram(options, &region)
        } else {
            self.stretch_histogram(options, &region, normalize)
        };
        if normalize {
            let max = match self.plane() {
                PixelPlane::Gray32(_) => 1.,
                PixelPlane::Gray16(_) => 65535.,
                _ => 255.,
            };
            self.set_display_range(DisplayRange { min: 0., max });
        }
        Ok(changed)
    }

    fn equalize_histogram(&mut self, options: EnhanceOptions, region: &FilterRegion) -> bool {
        let mut changed = false;
        if matches!(self.plane(), PixelPlane::Gray32(_)) {
            return false;
        }
        // Stack processors start with a full ROI. Without "use", the first
        // histogram is reused for every slice (ContrastEnhancer.java 262-275).
        let histogram = if options.use_stack_histogram {
            Histogram::new(&self.slices, region, self.width)
        } else if options.process_all {
            let full = FilterRegion {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
                mask: None,
            };
            Histogram::new(&self.slices[..1], &full, self.width)
        } else {
            Histogram::new(std::slice::from_ref(self.plane()), region, self.width)
        };
        let table = histogram.equalization_table(options.classic);
        let current = self.current_slice_index();
        let targets = if options.process_all {
            0..self.stack_size()
        } else {
            current..current + 1
        };
        for plane in &mut self.slices[targets] {
            let len = plane.len();
            changed |= apply_table(plane, &table, 0..len);
        }
        // Stack.getProcessor uses one-based indices (ContrastEnhancer.java 282).
        let index = if options.process_all {
            self.stack_size() / 2 - 1
        } else {
            current
        };
        match &self.slices[index] {
            PixelPlane::Gray16(p) => {
                let mut range = crate::gray16_display_range(p);
                if range.min == 0. && range.max == 0. {
                    if let PixelPlane::Gray16(p) = self.plane() {
                        range = crate::gray16_display_range(p);
                    }
                }
                self.set_display_range(range);
            }
            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } => {
                self.set_display_range(DisplayRange { min: 0., max: 255. })
            }
            _ => {}
        }
        changed
    }

    fn stretch_histogram(
        &mut self,
        options: EnhanceOptions,
        region: &FilterRegion,
        normalize: bool,
    ) -> bool {
        let mut changed = false;
        let rgb = matches!(self.plane(), PixelPlane::ColorRgb(_));
        // The ROI flag is read before Process all forces Normalize (lines 80-94).
        let selected = !options.update && (options.normalize || rgb);
        let stack = options
            .use_stack_histogram
            .then(|| Histogram::new(&self.slices, region, self.width));
        let current = self.current_slice_index();
        let targets = if options.process_all {
            0..self.stack_size()
        } else {
            current..current + 1
        };
        for index in targets {
            let local;
            let histogram = if let Some(h) = &stack {
                h
            } else {
                local = Histogram::new(&self.slices[index..=index], &region, self.width);
                &local
            };
            let Some(mut limits) = histogram.limits(options.saturated) else {
                continue;
            };
            let plane = &mut self.slices[index];
            if normalize {
                if let PixelPlane::Gray32(values) = plane {
                    // normalizeFloat always visits the entire processor.
                    let scale = 1. / (limits.max - limits.min);
                    for v in values {
                        let next = ((f64::from(*v) - limits.min) * scale).clamp(0., 1.) as f32;
                        changed |= v.to_bits() != next.to_bits();
                        *v = next;
                    }
                    continue;
                }
            }
            if normalize || rgb {
                let max = histogram.bins.len() - 1;
                let table: Vec<_> = (0..=max)
                    .map(|i| {
                        let v = (i as f64 - limits.min) / (limits.max - limits.min);
                        // ColorProcessor.setMinAndMax uses 256, Normalize uses 255.
                        let scale = if normalize { max as f64 } else { 256. };
                        (v * scale).clamp(0., max as f64) as u16
                    })
                    .collect();
                if selected {
                    changed |= apply_table(plane, &table, indices(region, self.width));
                } else {
                    let len = plane.len();
                    changed |= apply_table(plane, &table, 0..len);
                }
            }
            if !normalize {
                if matches!(plane, PixelPlane::Gray32(_)) {
                    limits.min = limits.min as f32 as f64;
                    limits.max = limits.max as f32 as f64;
                }
                self.set_display_range(limits);
            }
        }
        changed
    }
}
