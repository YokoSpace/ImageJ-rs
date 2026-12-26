use crate::{CoreError, ImageDocument, PixelPlane, default_display_range, gray16_display_range};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackgroundOptions {
    pub radius: f64,
    pub light: bool,
    pub separate: bool,
    pub create: bool,
    pub sliding: bool,
    pub disable_smoothing: bool,
}
impl Default for BackgroundOptions {
    fn default() -> Self {
        Self {
            radius: 50.,
            light: false,
            separate: false,
            create: false,
            sliding: false,
            disable_smoothing: false,
        }
    }
}

struct Ball {
    factor: usize,
    side: usize,
    heights: Vec<f32>,
}
impl Ball {
    fn new(radius: f64, w: usize, h: usize) -> Result<Self, CoreError> {
        let (factor, trim) = if radius <= 10. {
            (1, 24)
        } else if radius <= 30. {
            (2, 24)
        } else if radius <= 100. {
            (4, 32)
        } else {
            (8, 40)
        };
        if factor > 1 && (w <= factor || h <= factor) {
            return Err(CoreError::InvalidOperation(
                "Rolling ball interpolation requires two samples per axis",
            ));
        }
        let r = (radius / factor as f64).max(1.);
        let half = (r - (r * trim as f64 / 100.).floor()).round() as usize;
        let side = half
            .checked_mul(2)
            .and_then(|x| x.checked_add(1))
            .filter(|&x| x <= 46340)
            .ok_or(CoreError::InvalidOperation(
                "Rolling ball exceeds Java array size",
            ))?;
        let heights = (0..side * side)
            .map(|i| {
                let x = (i % side).abs_diff(half) as f64;
                let y = (i / side).abs_diff(half) as f64;
                (r * r - x * x - y * y).max(0.).sqrt() as f32
            })
            .collect();
        Ok(Self {
            factor,
            side,
            heights,
        })
    }

    fn background(&self, p: &mut [f32], w: usize, h: usize) {
        let f = self.factor;
        let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
        let mut small = vec![f32::MAX; sw * sh];
        if f == 1 {
            small.copy_from_slice(p);
        } else {
            for (i, &v) in p.iter().enumerate() {
                let s = &mut small[i / w / f * sw + i % w / f];
                if v < *s {
                    *s = v;
                }
            }
        }
        let mut result = vec![-f32::MAX; small.len()];
        let side = self.side;
        // Shift the center coordinates by the patch radius, including centers outside the image.
        for cy in 0..sh + side - 1 {
            let rows = (cy + 1).saturating_sub(side)..sh.min(cy + 1);
            for cx in 0..sw + side - 1 {
                let cols = (cx + 1).saturating_sub(side)..sw.min(cx + 1);
                let mut z = f32::MAX;
                for y in rows.clone() {
                    let start = (y + side - 1 - cy) * side + side - 1 - cx.min(side - 1);
                    for (j, x) in cols.clone().enumerate() {
                        let d = small[y * sw + x] - self.heights[start + j];
                        if d < z {
                            z = d;
                        }
                    }
                }
                for y in rows.clone() {
                    let start = (y + side - 1 - cy) * side + side - 1 - cx.min(side - 1);
                    for (j, x) in cols.clone().enumerate() {
                        let v = z + self.heights[start + j];
                        let out = &mut result[y * sw + x];
                        if v > *out {
                            *out = v;
                        }
                    }
                }
            }
        }
        if f == 1 {
            p.copy_from_slice(&result);
            return;
        }
        // BackgroundSubtracter.makeInterpolationArrays extrapolates at the borders.
        let weight = |i: usize, n: usize| {
            let index = (i.saturating_sub(f / 2) / f).min(n - 2);
            (
                index,
                1. - ((i as f32 + 0.5) / f as f32 - (index as f32 + 0.5)),
            )
        };
        for (i, v) in p.iter_mut().enumerate() {
            let (x, a) = weight(i % w, sw);
            let (y, b) = weight(i / w, sh);
            let row = |j: usize| result[j * sw + x] * a + result[j * sw + x + 1] * (1. - a);
            *v = row(y) * b + row(y + 1) * (1. - b);
        }
    }
}

fn filter3(p: &mut [f32], w: usize, h: usize, maximum: bool) -> f32 {
    let mut sum = 0f64;
    let mut count = 0f64;
    for (lines, len, step, stride) in [(h, w, 1, w), (w, h, w, 1)] {
        for line in 0..lines {
            let mut left = p[line * stride];
            for i in 0..len {
                let j = line * stride + i * step;
                let mid = p[j];
                let right = if i + 1 < len { p[j + step] } else { mid };
                if maximum {
                    let max = left.max(right).max(mid);
                    let shift = max - mid;
                    if !shift.is_nan() {
                        sum += shift as f64;
                        count += 1.;
                    }
                    p[j] = max;
                } else {
                    let mean = (left + mid + right) * (1f32 / 3.);
                    if !mean.is_nan() {
                        p[j] = mean;
                    }
                }
                left = mid;
            }
        }
    }
    (sum / count) as f32
}

impl ImageDocument {
    pub fn subtract_background(
        &mut self,
        options: BackgroundOptions,
        whole_stack: bool,
    ) -> Result<(), CoreError> {
        if !options.radius.is_finite() || options.radius <= 0.0001 {
            return Err(CoreError::InvalidOperation(
                "Rolling ball radius must exceed 0.0001",
            ));
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let ball = if options.sliding {
            None
        } else {
            Some(Ball::new(options.radius, w, h)?)
        };
        let invert = self.current_lut_is_inverted() ^ options.light;
        let integer = |v: f32, b: f32, max: f32| {
            if options.create {
                b + 0.5
            } else {
                v - b + if invert { max + 0.5 } else { 0.5 }
            }
        };
        let estimate = |bg: &mut [f32]| {
            if invert {
                for x in bg.iter_mut() {
                    *x = -*x;
                }
            }
            let mut shift = 0.;
            if !options.disable_smoothing {
                if options.sliding {
                    shift = filter3(bg, w, h, true);
                }
                filter3(bg, w, h, false);
            }
            if let Some(ball) = &ball {
                ball.background(bg, w, h);
            } else {
                slide(bg, w, h, options.radius as f32);
            }
            for x in bg {
                *x -= 2. * shift;
                if invert {
                    *x = -*x;
                }
            }
        };
        let current = self.current_slice_index();
        if whole_stack && self.stack_size() > 1 {
            self.clear_snapshot();
        } else {
            self.save_snapshot();
        }
        for (i, plane) in self.slices.iter_mut().enumerate() {
            if !whole_stack && i != current {
                continue;
            }
            let mut bg: Vec<f32> = match plane {
                PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. } => {
                    v.iter().map(|&x| x as f32).collect()
                }
                PixelPlane::Gray16(v) => v.iter().map(|&x| x as f32).collect(),
                PixelPlane::Gray32(v) => v.clone(),
                PixelPlane::ColorRgb(pixels) => {
                    if options.separate {
                        for shift in [16, 8, 0] {
                            let channel = |v: u32| ((v >> shift) & 255u32) as f32;
                            let mut bg: Vec<_> = pixels.iter().copied().map(channel).collect();
                            estimate(&mut bg);
                            for (x, b) in pixels.iter_mut().zip(bg) {
                                let value = integer(channel(*x), b, 255.) as u8;
                                *x = (*x & !(255u32 << shift)) | (u32::from(value) << shift);
                            }
                        }
                    } else {
                        let colors: Vec<_> = pixels.iter().copied().map(hsb).collect();
                        let mut bg: Vec<_> = colors.iter().map(|v| v[2] as f32).collect();
                        estimate(&mut bg);
                        for ((x, [h, s, v]), b) in pixels.iter_mut().zip(colors).zip(bg) {
                            *x = rgb([h, s, integer(v as f32, b, 255.) as u8]);
                        }
                    }
                    continue;
                }
            };
            estimate(&mut bg);
            match plane {
                PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. } => {
                    for (x, b) in v.iter_mut().zip(bg) {
                        *x = integer(*x as f32, b, 255.) as u8;
                    }
                }
                PixelPlane::Gray16(v) => {
                    for (x, b) in v.iter_mut().zip(bg) {
                        *x = integer(*x as f32, b, 65535.) as u16;
                    }
                }
                PixelPlane::Gray32(v) => {
                    for (x, b) in v.iter_mut().zip(bg) {
                        *x = if options.create { b } else { *x - b };
                    }
                }
                PixelPlane::ColorRgb(_) => unreachable!(),
            }
        }
        self.display_range = match self.plane() {
            PixelPlane::Gray16(v) => gray16_display_range(v),
            p => default_display_range(p),
        };
        Ok(())
    }
}

// BackgroundSubtracter.lineSlideParabola: only points with sufficient curvature
// can touch the parabola. Keep the source heights while overwriting the line.
struct Slide {
    cache: Vec<f32>,
    next: Vec<usize>,
}
impl Slide {
    fn line(
        &mut self,
        p: &mut [f32],
        start: usize,
        step: isize,
        n: usize,
        c: f32,
        edges: bool,
    ) -> [f32; 2] {
        let at = |i: usize| (start as isize + i as isize * step) as usize;
        let v = &mut self.cache;
        let next = &mut self.next;
        let mut last = 0;
        let mut low = f32::MAX;
        for i in 0..n {
            v[i] = p[at(i)];
            low = low.min(v[i]);
            if i >= 2
                && (v[i - 1] + v[i - 1] - v[i - 2] - v[i] < 1.999 * c
                    || ((v[i - 2].is_nan() || v[i].is_nan()) && !v[i - 1].is_nan()))
            {
                next[last] = i - 1;
                last = i - 1;
            }
        }
        next[last] = if v[n - 1].is_nan() { n } else { n - 1 };
        next[n - 1] = n;
        let (mut first, mut end) = (n, 0);
        let mut a = if v[0].is_nan() { next[0] } else { 0 };
        while a < n - 1 {
            let mut slope = f32::MAX;
            let mut b = n - 1;
            let mut limit = n;
            let mut j = next[a];
            let mut recalc = 0;
            while j < limit {
                let dx = (j - a) as f32;
                let s = (v[j] - v[a]) / dx + c * dx;
                if s < slope {
                    slope = s;
                    b = j;
                    recalc = -3;
                }
                if recalc == 0 {
                    let u = (0.5 * slope / c) as f64;
                    let bound = a.saturating_add(
                        (u + (u * u + ((v[a] - low) / c) as f64).sqrt() + 1.) as usize,
                    );
                    if bound > 0 {
                        limit = limit.min(bound);
                    }
                }
                recalc += 1;
                j = next[j];
            }
            if first == n && a > 0 {
                first = a;
            }
            if b < n - 1 {
                end = b;
            }
            for i in a + 1..b {
                let dx = (i - a) as f32;
                p[at(i)] = v[a] + dx * (slope - dx * c);
            }
            a = b;
        }
        if !edges || first > end {
            return [f32::NAN; 2];
        }
        if 4 * first >= n && !v[0].is_nan() {
            first = 0;
        }
        if 4 * (n - 1 - end) >= n && !v[n - 1].is_nan() {
            end = n - 1;
        }
        if end - first <= n / 4 + 1 {
            return [f32::NAN; 2];
        }
        let span = (end - first) as f32;
        let slope = (v[end] - v[first]) / span;
        let base = v[first] - slope * first as f32;
        let mid = 0.5 * (end + first) as f32;
        let poly = |i: usize| {
            let d = (i as f32 - mid) * 2. / span;
            d * d * d * d * d * d - 1.
        };
        let mut k = 0.;
        for i in n.div_ceil(3)..=2 * n / 3 {
            let z = base + slope * i as f32;
            if v[i] < z + k * poly(i) {
                k = -(z - v[i]) / poly(i);
            }
        }
        let left = first as f32;
        let right = (n - 1 - end) as f32;
        [
            base + k * poly(first) + c * left * left,
            base + (n - 1) as f32 * slope + k * poly(end) + c * right * right,
        ]
    }
}

fn slide(p: &mut [f32], w: usize, h: usize, r: f32) {
    let mut s = Slide {
        cache: vec![0.; w.max(h)],
        next: vec![0; w.max(h)],
    };
    let c = 0.5 / r;
    let stride = w as isize;
    let corners = [0, w - 1, w * (h - 1), w * h - 1];
    let mut sums = [0.; 4];
    let mut counts = [0.; 4];
    let mut add = |i: usize, v: f32| {
        if !v.is_nan() {
            sums[i] += v;
            counts[i] += 1.;
        }
    };
    for (a, b, step, n) in [
        (0, 1, 1, w),
        (2, 3, 1, w),
        (0, 2, stride, h),
        (1, 3, stride, h),
    ] {
        let pair = s.line(p, corners[a], step, n, c, true);
        add(a, pair[0]);
        add(b, pair[1]);
    }
    for (i, step) in [stride + 1, stride - 1, 1 - stride, -1 - stride]
        .into_iter()
        .enumerate()
    {
        add(i, s.line(p, corners[i], step, w.min(h), 2. * c, true)[0]);
    }
    for (i, j) in corners.into_iter().enumerate() {
        let mean = sums[i] / counts[i];
        if p[j] > mean || p[j].is_nan() {
            p[j] = mean;
        }
    }
    // The second diagonal family visits the top-right diagonal twice (Java lines 370-390).
    for pass in 0..3 {
        if pass == 1 {
            for x in 0..w {
                s.line(p, x, stride, h, c, false);
            }
        } else {
            for y in 0..h {
                s.line(p, y * w, 1, w, c, false);
            }
        }
    }
    for pass in 0..3 {
        if pass == 1 {
            for x in 2..w {
                s.line(p, x, stride - 1, h.min(x + 1), 1. / r, false);
            }
            for y in 0..h.saturating_sub(2) {
                s.line(p, y * w + w - 1, stride - 1, w.min(h - y), 1. / r, false);
            }
        } else {
            for x in 0..w.saturating_sub(2) {
                s.line(p, x, stride + 1, h.min(w - x), 1. / r, false);
            }
            for y in 1..h.saturating_sub(2) {
                s.line(p, y * w, stride + 1, w.min(h - y), 1. / r, false);
            }
        }
    }
}

// ColorProcessor.getHSB stores truncated bytes before processing brightness.
fn hsb(pixel: u32) -> [u8; 3] {
    let [_, r, g, b] = pixel.to_be_bytes();
    let max = r.max(g).max(b);
    let d = (max - r.min(g).min(b)) as f32;
    if d == 0. {
        return [0, 0, max];
    }
    let [rc, gc, bc] = [r, g, b].map(|v| (max - v) as f32 / d);
    let mut hue = if r == max {
        bc - gc
    } else if g == max {
        2. + rc - bc
    } else {
        4. + gc - rc
    } / 6.;
    if hue < 0. {
        hue += 1.;
    }
    [
        (hue as f64 * 255.) as u8,
        ((d / max as f32) as f64 * 255.) as u8,
        max,
    ]
}
fn rgb([h, s, b]: [u8; 3]) -> u32 {
    let hue = (h as f32 / 255.).fract() * 6.;
    let f = hue.fract();
    let s = s as f32 / 255.;
    let v = b as f32 / 255.;
    let [p, q, t] =
        [v * (1. - s), v * (1. - s * f), v * (1. - s * (1. - f))].map(|x| (x * 255. + 0.5) as u8);
    let [r, g, b] = match hue as u8 {
        0 => [b, t, p],
        1 => [q, b, p],
        2 => [p, b, t],
        3 => [p, q, b],
        4 => [t, p, b],
        _ => [b, p, q],
    };
    u32::from_be_bytes([255, r, g, b])
}
