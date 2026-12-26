use crate::{Calibration, CoreError, DensityCalibration, ImageDocument, Lut256, PixelPlane};

#[derive(Clone, Debug, PartialEq)]
pub struct Fht {
    n: usize,
    width: u32,
    height: u32,
    depth: u8,
    calibration: Calibration,
    spectrum_density: Option<DensityCalibration>,
    lut: Option<Lut256>,
    rgb: Option<Vec<u32>>,
    data: Vec<f32>,
}

impl Fht {
    pub fn coefficients(&self) -> &[f32] {
        &self.data
    }
    pub fn depth(&self) -> u8 {
        self.depth
    }
    pub fn forward(src: &ImageDocument) -> Result<Self, CoreError> {
        let crop = src.duplicate(String::new(), false, None)?;
        let (width, height) = (crop.width, crop.height);
        let n = (width.max(height).max(2) as usize).next_power_of_two();
        if n >= 65536 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        let depth = src.plane().bit_depth();
        let mut lut = src.display_lut.clone();
        let mut rgb = None;
        let values: Vec<f32> = match crop.slices.into_iter().next().unwrap() {
            PixelPlane::Gray8(v) => v.into_iter().map(f32::from).collect(),
            PixelPlane::Color256 {
                pixels,
                lut: palette,
            } => {
                lut = Some(*palette);
                pixels.into_iter().map(f32::from).collect()
            }
            PixelPlane::Gray16(v) => v.into_iter().map(f32::from).collect(),
            PixelPlane::Gray32(v) => v,
            PixelPlane::ColorRgb(v) => {
                let brightness = v
                    .iter()
                    .map(|&p| ((p >> 16 & 255).max(p >> 8 & 255).max(p & 255)) as f32 / 255.)
                    .collect();
                rgb = Some(v);
                brightness
            }
        };
        let mut data = if values.len() == n * n {
            values
        } else {
            let mut count = 0;
            let mut sum = 0.;
            for &v in &values {
                if v.is_finite() {
                    sum += v as f64;
                    count += 1;
                }
            }
            let mean = sum / count as f64;
            let mut padded = vec![if depth <= 16 { mean.trunc() } else { mean } as f32; n * n];
            for (dst, row) in padded.chunks_mut(n).zip(values.chunks(width as usize)) {
                dst[..row.len()].copy_from_slice(row)
            }
            padded
        };
        transform(&mut data, n, false);
        Ok(Self {
            n,
            width,
            height,
            depth,
            calibration: src.calibration.clone(),
            // FFT.java 291 assigns the source calibration to an 8-bit
            // spectrum. Calibration.setImage drops it if depth changes.
            spectrum_density: if depth == 8 { src.density.clone() } else { None },
            lut,
            rgb,
            data,
        })
    }
    pub fn spectrum(&self) -> Result<ImageDocument, CoreError> {
        let n = self.n;
        let power: Vec<_> = self
            .data
            .iter()
            .enumerate()
            .map(|(i, &a)| {
                let b = self.data[mirror(i, n)];
                (a * a + b * b) / 2.
            })
            .collect();
        let mut lo = power.iter().copied().fold(f32::MAX, f32::min).ln();
        let hi = power.iter().copied().fold(f32::from_bits(1), f32::max).ln();
        if lo.is_nan() || hi - lo > 50. {
            lo = hi - 50.
        }
        let scale = (253.999 / (hi - lo) as f64) as f32;
        let ps = (0..power.len())
            .map(|i| (((power[shift(i, n)].ln() - lo) * scale).max(0.) + 1.) as u8)
            .collect();
        let mut doc = ImageDocument::new("", n as u32, n as u32, PixelPlane::Gray8(ps))?;
        doc.calibration = self.calibration.clone();
        doc.density = self.spectrum_density.clone();
        Ok(doc)
    }
    pub fn inverse_static(&self) -> Result<ImageDocument, CoreError> {
        let mut result = self.inverse(None, false)?;
        result.density =
            inverse_density(self.spectrum_density.as_ref(), 8, result.plane().bit_depth());
        Ok(result)
    }

    pub fn inverse_menu(&self, spectrum: &ImageDocument) -> Result<ImageDocument, CoreError> {
        let mask = match spectrum.plane() {
            PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. }
                if spectrum.width as usize == self.n && spectrum.height as usize == self.n =>
            {
                Some(v.as_slice())
            }
            _ => None,
        };
        let mut result = self.inverse(mask, true)?;
        result.title = format!(
            "Inverse FFT of {}",
            spectrum
                .title
                .strip_prefix("FFT of ")
                .unwrap_or(&spectrum.title)
        );
        result.calibration = spectrum.calibration.clone();
        result.density = inverse_density(
            spectrum.density.as_ref(),
            spectrum.plane().bit_depth(),
            result.plane().bit_depth(),
        );
        Ok(result)
    }

    fn inverse(&self, mask: Option<&[u8]>, menu: bool) -> Result<ImageDocument, CoreError> {
        let mut pixels = self.data.clone();
        if let Some(ps) = mask {
            apply_mask(&mut pixels, ps, self.n);
        }
        transform(&mut pixels, self.n, true);
        let w = self.width as usize;
        for y in 0..self.height as usize {
            pixels.copy_within(y * self.n..y * self.n + w, y * w);
        }
        pixels.truncate(w * self.height as usize);
        let plane = match (self.depth, menu, &self.rgb) {
            (8, true, _) => {
                PixelPlane::Gray8(pixels.into_iter().map(|v| (v + 0.5) as u8).collect())
            }
            (16, true, _) => PixelPlane::Gray16(
                pixels
                    .into_iter()
                    .map(|v| (v as f64 + 0.5) as u16)
                    .collect(),
            ),
            (24, _, Some(rgb)) => PixelPlane::ColorRgb(
                rgb.iter()
                    .zip(pixels)
                    .map(|(&p, v)| set_brightness(p, v))
                    .collect(),
            ),
            _ => PixelPlane::Gray32(pixels),
        };
        let mut doc = ImageDocument::new("", self.width, self.height, plane)?;
        doc.display_lut = self.lut.clone();
        doc.calibration = self.calibration.clone();
        Ok(doc)
    }
}

// FFT.java 240 copies the spectrum calibration after converting the plane.
// Calibration.setImage preserves a float output's unit and clears its curve.
fn inverse_density(
    density: Option<&DensityCalibration>,
    source_depth: u8,
    output_depth: u8,
) -> Option<DensityCalibration> {
    let density = density?;
    match output_depth {
        32 => Some(DensityCalibration {
            coefficients: Vec::new(),
            unit: density.unit.clone(),
            zero_clip: false,
        }),
        8 | 16 if source_depth == output_depth => Some(density.clone()),
        _ => None,
    }
}

fn mirror(i: usize, n: usize) -> usize {
    (n - i / n) % n * n + (n - i % n) % n
}
fn shift(i: usize, n: usize) -> usize {
    i ^ (n * n / 2 + n / 2)
}

// Preserve the stage boundaries and float rounding of FHT.dfht3 and rc2DFHT.
fn transform(x: &mut [f32], n: usize, inverse: bool) {
    let mut theta = 0f64;
    let table: Vec<_> = (0..n / 4)
        .map(|_| {
            let pair = (theta.cos() as f32, theta.sin() as f32);
            theta += std::f64::consts::TAU / n as f64;
            pair
        })
        .collect();
    let rev: Vec<_> = (0..n)
        .map(|i| i.reverse_bits() >> (usize::BITS - n.ilog2()))
        .collect();
    for _ in 0..2 {
        for row in x.chunks_exact_mut(n) {
            for (i, &j) in rev.iter().enumerate() {
                if i < j {
                    row.swap(i, j)
                }
            }
            // At n=2 ImageJ skips all butterflies, even the first stage.
            for q in row.chunks_exact_mut(4) {
                let (a, b, c, d) = (q[0] + q[1], q[0] - q[1], q[2] + q[3], q[2] - q[3]);
                q.copy_from_slice(&[a + c, b + d, a - c, b - d]);
            }
            let mut m = 4;
            while m < n {
                for group in row.chunks_exact_mut(2 * m) {
                    let (a, b) = group.split_at_mut(m);
                    for i in [0, m / 2] {
                        (a[i], b[i]) = (a[i] + b[i], a[i] - b[i]);
                    }
                    for i in 1..m / 2 {
                        let j = m - i;
                        let (c, s) = table[i * (n / (2 * m))];
                        let u = b[i] * c + b[j] * s;
                        let v = b[j] * c - b[i] * s;
                        b[i] = a[i] - u;
                        a[i] += u;
                        b[j] = a[j] + v;
                        a[j] -= v;
                    }
                }
                m *= 2;
            }
            if inverse {
                for v in row {
                    *v /= n as f32;
                }
            }
        }
        for y in 0..n {
            for col in y + 1..n {
                x.swap(y * n + col, col * n + y);
            }
        }
    }
    for y in 0..=n / 2 {
        for col in 0..=n / 2 {
            let (r, c) = ((n - y) % n, (n - col) % n);
            let (i, j, k, l) = (y * n + col, r * n + col, y * n + c, r * n + c);
            let (a, b, d, e) = (x[i], x[j], x[k], x[l]);
            let correction = ((a + e) - (b + d)) / 2.;
            x[i] = a - correction;
            x[j] = b + correction;
            x[k] = d + correction;
            x[l] = e - correction;
        }
    }
}

// FFT.java 365-447: white pass points take precedence over black reject points.
fn apply_mask(data: &mut [f32], ps: &[u8], n: usize) {
    let mark = if ps.contains(&255) {
        255
    } else if ps.contains(&0) {
        0
    } else {
        return;
    };
    let mut mask: Vec<_> = (0..ps.len())
        .map(|i| {
            if ps[i] == mark || ps[mirror(i, n)] == mark {
                mark
            } else {
                255 - mark
            }
        })
        .collect();
    let mut tmp = mask.clone();
    for _ in 0..3 {
        for (i, out) in tmp.iter_mut().enumerate() {
            let (x, y) = (i % n, i / n);
            let mut sum = 0u16;
            for row in [(y + n - 1) % n, y, (y + 1) % n] {
                for col in [(x + n - 1) % n, x, (x + 1) % n] {
                    sum += mask[row * n + col] as u16;
                }
            }
            *out = ((sum + 4) / 9) as u8;
        }
        std::mem::swap(&mut mask, &mut tmp);
    }
    for (i, v) in data.iter_mut().enumerate() {
        *v = ((*v * mask[shift(i, n)] as f32) as f64 / 255.) as f32;
    }
}

// ColorProcessor.setBrightness delegates to java.awt.Color's HSB conversions.
fn set_brightness(p: u32, value: f32) -> u32 {
    let [r, g, b] = [16, 8, 0].map(|s| (p >> s & 255) as f32);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let v = value.clamp(0., 1.);
    let channels = if delta == 0. {
        [v; 3]
    } else {
        let sat = delta / max;
        let [rc, gc, bc] = [r, g, b].map(|x| (max - x) / delta);
        let mut hue = if r == max {
            bc - gc
        } else if g == max {
            2. + rc - bc
        } else {
            4. + gc - rc
        };
        hue /= 6.;
        if hue < 0. {
            hue += 1.;
        }
        let h = hue.fract() * 6.;
        let f = h.fract();
        let (p, q, t) = (
            v * (1. - sat),
            v * (1. - sat * f),
            v * (1. - sat * (1. - f)),
        );
        match h as i32 {
            0 => [v, t, p],
            1 => [q, v, p],
            2 => [p, v, t],
            3 => [p, q, v],
            4 => [t, p, v],
            _ => [v, p, q],
        }
    };
    channels
        .into_iter()
        .fold(255, |acc, c| acc << 8 | (c * 255. + 0.5) as u32)
}
