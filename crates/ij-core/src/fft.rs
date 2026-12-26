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
    pub fn inverse_float(&self) -> Result<ImageDocument, CoreError> {
        let mut pixels = self.data.clone();
        transform(&mut pixels, self.n, true);
        let w = self.width as usize;
        for y in 0..self.height as usize {
            pixels.copy_within(y * self.n..y * self.n + w, y * w);
        }
        pixels.truncate(w * self.height as usize);
        let mut doc = ImageDocument::new("", self.width, self.height, PixelPlane::Gray32(pixels))?;
        doc.calibration = self.calibration.clone();
        // On conversion to float, Calibration.setImage keeps the value unit.
        doc.density = self.spectrum_density.as_ref().map(|density| DensityCalibration {
            coefficients: Vec::new(),
            unit: density.unit.clone(),
            zero_clip: false,
        });
        Ok(doc)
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
