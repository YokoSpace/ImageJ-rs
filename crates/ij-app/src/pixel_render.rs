use ij_core::{
    DisplayRange, Lut256, PixelPlane, ThresholdLevels, byte_display_rgb_table, java_round_to_i32,
    short_to_byte,
};

/// ImageCanvas.setDrawingColor samples the base LUT, independently of the
/// display's contrast and threshold color model (ImageCanvas.java 1052-1087).
pub fn drawing_color(doc: &ij_core::ImageDocument, index: usize) -> [u8; 3] {
    let lut_index = match doc.plane() {
        PixelPlane::Gray8(pixels) | PixelPlane::Color256 { pixels, .. } => {
            usize::from(pixels[index])
        }
        PixelPlane::Gray16(pixels) => {
            let min = f64::from(java_round_to_i32(doc.display_range.min));
            let max = f64::from(java_round_to_i32(doc.display_range.max));
            ((255.0 * ((f64::from(pixels[index]) - min) / (max - min))) as i32).clamp(0, 255)
                as usize
        }
        PixelPlane::Gray32(pixels) => {
            let min = f64::from(doc.display_range.min as f32);
            let max = f64::from(doc.display_range.max as f32);
            ((255.0 * ((f64::from(pixels[index]) - min) / (max - min))) as i32).clamp(0, 255)
                as usize
        }
        PixelPlane::ColorRgb(pixels) => {
            let rgb = pixels[index];
            return [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
        }
    };
    let lut = doc.current_display_lut().or_else(|| match doc.plane() {
        PixelPlane::Color256 { lut, .. } => Some(lut.as_ref()),
        _ => None,
    });
    match lut {
        Some(lut) => [lut.r[lut_index], lut.g[lut_index], lut.b[lut_index]],
        None => [lut_index as u8; 3],
    }
}

/// Converts an ImageJ PixelPlane into an RGBA8 buffer of size (width * height * 4).
/// Respects DisplayRange (brightness & contrast) and ThresholdLevels (red highlight).
pub fn plane_to_rgba(
    plane: &PixelPlane,
    width: u32,
    height: u32,
    range: DisplayRange,
    threshold: Option<ThresholdLevels>,
) -> Vec<u8> {
    plane_to_rgba_with_lut(plane, width, height, range, threshold, None)
}

/// LUT-aware variant used for document rendering. `display_lut` is the
/// document-level processor LUT for grayscale planes and overrides the
/// plane's LUT for indexed-color planes when present.
pub fn plane_to_rgba_with_lut(
    plane: &PixelPlane,
    width: u32,
    height: u32,
    range: DisplayRange,
    threshold: Option<ThresholdLevels>,
    display_lut: Option<&Lut256>,
) -> Vec<u8> {
    let count = (width as usize).saturating_mul(height as usize);
    let mut rgba = vec![255u8; count * 4];
    let span = (range.max - range.min).max(1e-5);

    match plane {
        PixelPlane::Gray8(pixels) => {
            let indices = byte_display_rgb_table(&Lut256::default(), range.min, range.max);
            for (i, &p) in pixels.iter().take(count).enumerate() {
                let off = i * 4;
                if let Some(t) = threshold {
                    let val = p as f64;
                    if val >= t.lower && val <= t.upper {
                        // ImageJ classic RED_LUT threshold highlight
                        rgba[off] = 255;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 255;
                        continue;
                    }
                }
                let norm = (indices[p as usize] & 255) as usize;
                if let Some(lut) = display_lut {
                    rgba[off] = lut.r[norm];
                    rgba[off + 1] = lut.g[norm];
                    rgba[off + 2] = lut.b[norm];
                } else {
                    let n = norm as u8;
                    rgba[off] = n;
                    rgba[off + 1] = n;
                    rgba[off + 2] = n;
                }
                rgba[off + 3] = 255;
            }
        }
        PixelPlane::Color256 { pixels, lut } => {
            let indices = byte_display_rgb_table(&Lut256::default(), range.min, range.max);
            let lut = display_lut.unwrap_or(lut);
            let has_lut = lut.r.len() == 256 && lut.g.len() == 256 && lut.b.len() == 256;
            for (i, &p) in pixels.iter().take(count).enumerate() {
                let off = i * 4;
                if let Some(t) = threshold {
                    let val = p as f64;
                    if val >= t.lower && val <= t.upper {
                        rgba[off] = 255;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 255;
                        continue;
                    }
                }
                let norm = (indices[p as usize] & 255) as usize;
                if has_lut {
                    rgba[off] = lut.r[norm];
                    rgba[off + 1] = lut.g[norm];
                    rgba[off + 2] = lut.b[norm];
                } else {
                    let n = norm as u8;
                    rgba[off] = n;
                    rgba[off + 1] = n;
                    rgba[off + 2] = n;
                }
                rgba[off + 3] = 255;
            }
        }
        PixelPlane::Gray16(pixels) => {
            let min = java_round_to_i32(range.min);
            let max = java_round_to_i32(range.max);
            let max_value = if threshold.is_some() { 254 } else { 255 };
            let scale = (f64::from(max_value) + 1.0) / f64::from(max.wrapping_sub(min).wrapping_add(1));
            for (i, &p) in pixels.iter().take(count).enumerate() {
                let off = i * 4;
                if let Some(t) = threshold {
                    let val = p as f64;
                    if val >= t.lower && val <= t.upper {
                        rgba[off] = 255;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 255;
                        continue;
                    }
                }
                let norm = usize::from(short_to_byte(p, min, scale, max_value));
                if let Some(lut) = display_lut {
                    rgba[off] = lut.r[norm];
                    rgba[off + 1] = lut.g[norm];
                    rgba[off + 2] = lut.b[norm];
                } else {
                    let n = norm as u8;
                    rgba[off] = n;
                    rgba[off + 1] = n;
                    rgba[off + 2] = n;
                }
                rgba[off + 3] = 255;
            }
        }
        PixelPlane::Gray32(pixels) => {
            for (i, &p) in pixels.iter().take(count).enumerate() {
                let off = i * 4;
                if let Some(t) = threshold {
                    let val = p as f64;
                    if val >= t.lower && val <= t.upper {
                        rgba[off] = 255;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 255;
                        continue;
                    }
                }
                let norm = ((p as f64 - range.min) / span * 255.0).clamp(0.0, 255.0) as usize;
                if let Some(lut) = display_lut {
                    rgba[off] = lut.r[norm];
                    rgba[off + 1] = lut.g[norm];
                    rgba[off + 2] = lut.b[norm];
                } else {
                    let n = norm as u8;
                    rgba[off] = n;
                    rgba[off + 1] = n;
                    rgba[off + 2] = n;
                }
                rgba[off + 3] = 255;
            }
        }
        PixelPlane::ColorRgb(pixels) => {
            for (i, &p) in pixels.iter().take(count).enumerate() {
                let off = i * 4;
                rgba[off] = ((p >> 16) & 0xff) as u8;
                rgba[off + 1] = ((p >> 8) & 0xff) as u8;
                rgba[off + 2] = (p & 0xff) as u8;
                rgba[off + 3] = 255;
            }
        }
    }

    rgba
}
