use ij_core::{
    CompositeDisplayMode, CompositeProjection, DisplayRange, ImageDocument, Lut256, PixelPlane,
    ThresholdLevels, byte_display_rgb_table, float_to_byte, java_round_to_i32, short_to_byte,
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
    let mut rgba = vec![255; width as usize * height as usize * 4];
    render_plane(&mut rgba, plane, range, threshold, display_lut, None);
    rgba
}

/// CompositeImage.updateImage (210-331) combines only the planes at the
/// current Z/T. Color, Grayscale and single-channel images use the processor.
pub fn document_to_rgba(doc: &ImageDocument) -> Vec<u8> {
    render_document(doc, &mut [0; 3])
}

pub(crate) fn render_document(doc: &ImageDocument, previous: &mut [u8; 3]) -> Vec<u8> {
    if let Some(display) = &doc.composite_display
        && display.mode == CompositeDisplayMode::Composite
        && doc.n_channels > 1
        && display.channels.len() == doc.n_channels as usize
    {
        let first =
            doc.get_stack_index(1, doc.get_slice() as i32, doc.get_frame() as i32) as usize - 1;
        if let Some(planes) = doc.slices.get(first..first + display.channels.len()) {
            let projection = doc.composite_projection.unwrap_or(CompositeProjection::Sum);
            let base = match projection {
                CompositeProjection::Min | CompositeProjection::Invert => 255,
                CompositeProjection::Sum | CompositeProjection::Max => 0,
            };
            let mut rgba = vec![base; doc.width as usize * doc.height as usize * 4];
            // CompositeImage.java 321-331 clears from index 1 when C1 is hidden.
            if display.hidden[0] && projection != CompositeProjection::Invert {
                rgba[..3].copy_from_slice(previous);
            }
            for pixel in rgba.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
            let current = (doc.get_channel() - 1) as usize;
            for (index, (plane, channel)) in planes.iter().zip(&display.channels).enumerate() {
                if display.hidden.get(index) == Some(&true) {
                    continue;
                }
                let current_byte = index == current
                    && matches!(plane, PixelPlane::Gray8(_) | PixelPlane::Color256 { .. });
                render_plane(
                    &mut rgba,
                    plane,
                    channel.rendering_range(projection, current_byte),
                    None,
                    Some(&channel.lut),
                    Some(projection),
                );
            }
            previous.copy_from_slice(&rgba[..3]);
            return rgba;
        }
    }
    *previous = [0; 3];
    plane_to_rgba_with_lut(
        doc.plane(),
        doc.width,
        doc.height,
        doc.rendering_display_range(),
        doc.threshold,
        doc.current_display_lut(),
    )
}

fn render_plane(
    rgba: &mut [u8],
    plane: &PixelPlane,
    range: DisplayRange,
    threshold: Option<ThresholdLevels>,
    display_lut: Option<&Lut256>,
    projection: Option<CompositeProjection>,
) {
    let lut = display_lut
        .or_else(|| match plane {
            PixelPlane::Color256 { lut, .. } => Some(lut.as_ref()),
            _ => None,
        })
        .filter(|lut| lut.r.len() == 256 && lut.g.len() == 256 && lut.b.len() == 256);
    let color = |index: u8| {
        let i = index as usize;
        lut.map_or([index; 3], |table| [table.r[i], table.g[i], table.b[i]])
    };
    let blend = |pixel: &mut [u8], rgb: [u8; 3]| {
        for (dst, src) in pixel[..3].iter_mut().zip(rgb) {
            *dst = match projection {
                None => src,
                Some(CompositeProjection::Sum) => dst.saturating_add(src),
                Some(CompositeProjection::Min) => (*dst).min(src),
                Some(CompositeProjection::Max) => (*dst).max(src),
                // CompositeImage.java 399-414 subtracts (n-1)*255 from the sum.
                // Start at white and subtract each channel's deficit in place.
                Some(CompositeProjection::Invert) => dst.saturating_sub(255 - src),
            };
        }
        pixel[3] = 255;
    };
    let highlighted = |value: f64| threshold.is_some_and(|t| value >= t.lower && value <= t.upper);
    // makeInvertedComposite uses floor and 255/span for every depth,
    // independent of the normal processor-specific rounding rules.
    let inverted = projection == Some(CompositeProjection::Invert);
    let inverted_index = |value: f64, min: f64, scale: f64| ((value - min) * scale).floor() as u8;
    match plane {
        PixelPlane::Gray8(pixels) | PixelPlane::Color256 { pixels, .. } => {
            let table = if let Some(t) = threshold {
                // ImageProcessor.setThreshold (529-546) truncates byte bounds
                // for the red overlay and copies other entries from the base LUT.
                let inside = (t.lower as i32)..=(t.upper as i32);
                std::array::from_fn(|i| {
                    if inside.contains(&(i as i32)) {
                        [255, 0, 0]
                    } else {
                        color(i as u8)
                    }
                })
            } else if inverted {
                let min = f64::from(java_round_to_i32(range.min));
                let max = f64::from(java_round_to_i32(range.max));
                let scale = 255.0 / (max - min);
                std::array::from_fn(|i| color(inverted_index(i as f64, min, scale)))
            } else {
                let gray;
                let lut = if let Some(lut) = lut {
                    lut
                } else {
                    gray = Lut256::default();
                    &gray
                };
                byte_display_rgb_table(lut, range.min, range.max).map(|rgb| {
                    let [_, r, g, b] = rgb.to_be_bytes();
                    [r, g, b]
                })
            };
            for (pixel, &value) in rgba.chunks_exact_mut(4).zip(pixels) {
                blend(pixel, table[value as usize]);
            }
        }
        PixelPlane::Gray16(pixels) => {
            let min = java_round_to_i32(range.min);
            let max = java_round_to_i32(range.max);
            let max_value = if threshold.is_some() { 254 } else { 255 };
            let scale = if inverted {
                255.0 / (f64::from(max) - f64::from(min))
            } else {
                (f64::from(max_value) + 1.0) / f64::from(max.wrapping_sub(min).wrapping_add(1))
            };
            for (pixel, &value) in rgba.chunks_exact_mut(4).zip(pixels) {
                let rgb = if highlighted(f64::from(value)) {
                    [255, 0, 0]
                } else if inverted {
                    color(inverted_index(f64::from(value), f64::from(min), scale))
                } else {
                    color(short_to_byte(value, min, scale, max_value))
                };
                blend(pixel, rgb);
            }
        }
        PixelPlane::Gray32(pixels) => {
            let min = f64::from(range.min as f32);
            let max = f64::from(range.max as f32);
            let scale = 255.0 / (max - min);
            for (pixel, &value) in rgba.chunks_exact_mut(4).zip(pixels) {
                let rgb = if highlighted(f64::from(value)) {
                    [255, 0, 0]
                } else if inverted {
                    color(inverted_index(f64::from(value), min, scale))
                } else {
                    color(
                        float_to_byte(value, min, scale).min(if threshold.is_some() {
                            254
                        } else {
                            255
                        }),
                    )
                };
                blend(pixel, rgb);
            }
        }
        PixelPlane::ColorRgb(pixels) => {
            for (pixel, &rgb) in rgba.chunks_exact_mut(4).zip(pixels) {
                let [_, r, g, b] = rgb.to_be_bytes();
                pixel.copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
}
