use crate::{
    float_to_byte, plane_to_displayed_rgb, short_to_byte, CompositeDisplay, CompositeDisplayMode,
    CoreError, DisplayRange, ImageDocument, Lut256, PixelPlane,
};

impl ImageDocument {
    /// Image > Color > Split Channels (ChannelSplitter.run).
    pub fn split_channels(&self) -> Result<Vec<Self>, CoreError> {
        if matches!(self.slices.first(), Some(PixelPlane::ColorRgb(_))) {
            return self.split_rgb();
        }
        let display = self
            .composite_display
            .as_ref()
            .ok_or(CoreError::InvalidOperation("Multichannel image required"))?;
        let count = self.n_channels as usize;
        if count == 0 || count != display.channels.len() {
            return Err(CoreError::InvalidOperation(
                "Invalid composite channel count",
            ));
        }
        let mut outputs = Vec::with_capacity(count);
        let grayscale = display.mode == CompositeDisplayMode::Grayscale;
        let mut range = self.display_range;
        for (index, channel) in display.channels.iter().enumerate() {
            // HyperStackReducer.reduce takes the same C from every Z/T plane.
            let indices = (index..self.slices.len()).step_by(count);
            let planes = indices
                .clone()
                .map(|i| match &self.slices[i] {
                    PixelPlane::Color256 { pixels, .. } => PixelPlane::Gray8(pixels.clone()),
                    plane => plane.clone(),
                })
                .collect();
            let mut out = Self::new_hyperstack(
                format!("C{}-{}", index + 1, self.title),
                self.width,
                self.height,
                planes,
                1,
                self.n_slices,
                self.n_frames,
            )?;
            out.slice_labels = indices
                .map(|i| self.slice_labels.get(i).cloned().flatten())
                .collect();
            out.calibration = self.calibration.clone();
            out.density = self.density.clone();
            if channel.display_range.min != 0.0 || channel.display_range.max != 0.0 {
                range = channel.display_range;
            } else if display.mode == CompositeDisplayMode::Composite {
                range = channel
                    .processor_range
                    .unwrap_or_else(|| self.first_stack_processor_range());
            }
            out.display_range = processor_range(out.plane(), range);
            if grayscale {
                // ChannelSplitter.split runs Grays after installing the contrast.
                out.byte_lut_unscaled = matches!(out.plane(), PixelPlane::Gray8(_));
                // LutLoader.showLut calls setProcessor before show(), detaching
                // a one-plane stack and its label (ImagePlus.java 754-770).
                if out.stack_size() == 1 {
                    out.slice_labels[0] = None;
                }
            } else {
                out.display_lut = Some(channel.lut.clone());
            }
            out.set_position(1, self.get_slice() as i32, self.get_frame() as i32);
            outputs.push(out);
        }
        Ok(outputs)
    }

    fn split_rgb(&self) -> Result<Vec<Self>, CoreError> {
        let mut stacks = [Vec::new(), Vec::new(), Vec::new()];
        for plane in &self.slices {
            let PixelPlane::ColorRgb(pixels) = plane else {
                return Err(CoreError::InvalidOperation("RGB stack required"));
            };
            let mut bands = std::array::from_fn::<_, 3, _>(|_| Vec::with_capacity(pixels.len()));
            for pixel in pixels {
                let [_, r, g, b] = pixel.to_be_bytes();
                bands[0].push(r);
                bands[1].push(g);
                bands[2].push(b);
            }
            for (stack, band) in stacks.iter_mut().zip(bands) {
                stack.push(PixelPlane::Gray8(band));
            }
        }
        ["red", "green", "blue"]
            .into_iter()
            .zip(stacks)
            .map(|(name, planes)| {
                let mut out = Self::new_stack(
                    format!("{} ({name})", self.title),
                    self.width,
                    self.height,
                    planes,
                )?;
                out.calibration = self.calibration.clone();
                out.set_slice(self.current_slice as i32)?;
                Ok(out)
            })
            .collect()
    }
}

pub(crate) fn processor_range(plane: &PixelPlane, range: DisplayRange) -> DisplayRange {
    match plane {
        PixelPlane::Gray16(pixels) if range.min == 0.0 && range.max == 0.0 => {
            crate::gray16_display_range(pixels)
        }
        PixelPlane::Gray32(pixels) if range.min == 0.0 && range.max == 0.0 => {
            crate::float_processor_range(pixels)
        }
        PixelPlane::Gray32(_) => DisplayRange {
            min: f64::from(range.min as f32),
            max: f64::from(range.max as f32),
        },
        _ => DisplayRange {
            min: f64::from(crate::java_round_to_i32(range.min)),
            max: f64::from(crate::java_round_to_i32(range.max)),
        },
    }
}

pub enum ChannelMerge {
    Image(ImageDocument),
    ShowComposite(usize),
    NoOutput,
}

/// RGBStackMerge.mergeStacks validates only the assigned slots, in slot order.
pub fn merge_channels(
    sources: [Option<&ImageDocument>; 7],
    create_composite: bool,
    ignore_luts: bool,
) -> Result<ChannelMerge, CoreError> {
    let selected: Vec<_> = sources
        .iter()
        .enumerate()
        .filter_map(|(slot, source)| source.map(|doc| (slot, doc)))
        .collect();
    let Some(&(_, first)) = selected.first() else {
        return Err(CoreError::InvalidOperation(
            "Requires at least one source image or stack.",
        ));
    };
    let depth = first
        .slices
        .first()
        .ok_or(CoreError::EmptyStack)?
        .bit_depth();
    let mut hyper = false;
    let mut rgb = false;
    for &(slot, doc) in &selected {
        if doc.stack_size() != first.stack_size() {
            return Err(CoreError::InvalidOperation(
                "The source stacks must have the same number of images.",
            ));
        }
        if doc.is_hyperstack() {
            if doc
                .composite_display
                .as_ref()
                .is_some_and(|d| d.mode != CompositeDisplayMode::Composite)
            {
                return Ok(ChannelMerge::ShowComposite(slot));
            }
            if depth == 24 {
                return Err(CoreError::InvalidOperation(
                    "Source hyperstacks cannot be RGB.",
                ));
            }
            if doc.n_channels > 1 {
                return Err(CoreError::InvalidOperation(
                    "Source hyperstacks cannot have more than 1 channel.",
                ));
            }
            if (doc.n_slices, doc.n_frames) != (first.n_slices, first.n_frames) {
                return Err(CoreError::InvalidOperation(
                    "Source hyperstacks must have the same dimensions.",
                ));
            }
            hyper = true;
        }
        if (doc.width, doc.height) != (first.width, first.height) {
            return Err(CoreError::InvalidOperation(
                "The source images or stacks must have the same width and height.",
            ));
        }
        if doc.current_slice == 0
            || doc.current_slice as usize > doc.slices.len()
            || doc.slices.iter().any(|p| {
                p.len() != doc.width as usize * doc.height as usize
                    || p.bit_depth() != doc.slices[0].bit_depth()
            })
        {
            return Err(CoreError::InvalidOperation("Invalid source stack."));
        }
        if create_composite && doc.plane().bit_depth() != depth {
            return Err(CoreError::InvalidOperation(
                "The source images must have the same bit depth.",
            ));
        }
        rgb |= doc.plane().bit_depth() == 24;
    }
    let extra = sources[3..].iter().any(Option::is_some);
    let composite = create_composite || extra;
    let mut output = if rgb && extra {
        // ImageStack adopts the first input's depth. ChannelSplitter.splitRGB
        // cannot project that stack unless its processors are RGB.
        if depth != 24 {
            return Err(CoreError::InvalidOperation(
                "The first source must be RGB when projecting mixed images into extra channels.",
            ));
        }
        // mergeUsingRGBProjection uses the current processor from each input.
        let mut pixels = vec![0xff000000; first.plane().len()];
        for &(_, doc) in &selected {
            let converted;
            let values = if let PixelPlane::ColorRgb(values) = doc.plane() {
                values
            } else {
                converted = plane_to_displayed_rgb(
                    doc.plane(),
                    doc.rendering_display_range(),
                    false,
                    doc.current_display_lut(),
                );
                let PixelPlane::ColorRgb(values) = &converted else {
                    unreachable!()
                };
                values
            };
            for (dst, &src) in pixels.iter_mut().zip(values) {
                let [_, r, g, b] = u32::to_be_bytes(*dst);
                let [_, r2, g2, b2] = src.to_be_bytes();
                *dst = u32::from_be_bytes([255, r.max(r2), g.max(g2), b.max(b2)]);
            }
        }
        rgb_composite(
            first.width,
            first.height,
            vec![PixelPlane::ColorRgb(pixels)],
        )?
    } else if (composite && !rgb) || hyper {
        if selected.len() < 2 {
            return Ok(ChannelMerge::NoOutput);
        }
        merge_hyperstacks(first, &selected, ignore_luts)?
    } else {
        let planes = merge_rgb_planes(first, &selected);
        if composite {
            rgb_composite(first.width, first.height, planes)?
        } else {
            ImageDocument::new_stack("RGB", first.width, first.height, planes)?
        }
    };
    if extra && !create_composite && output.n_slices == 1 && output.n_frames == 1 {
        output = flatten_channels(&output)?;
    }
    output.calibration = first.calibration.clone();
    if output.plane().bit_depth() == first.plane().bit_depth() {
        output.density = first.density.clone();
    }
    Ok(ChannelMerge::Image(output))
}

fn merge_rgb_planes(
    first: &ImageDocument,
    selected: &[(usize, &ImageDocument)],
) -> Vec<PixelPlane> {
    let mut planes = Vec::with_capacity(first.slices.len());
    for z in 0..first.slices.len() {
        let mut rgb = vec![0xff000000; first.plane().len()];
        for &(slot, doc) in selected {
            let shift = 16 - 8 * slot;
            let plane = &doc.slices[z];
            let inverted = doc.current_lut_is_inverted();
            let put = |dst: &mut u32, v: u8| {
                *dst |= u32::from(if inverted { 255 - v } else { v }) << shift;
            };
            match plane {
                PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. } => {
                    for (dst, &v) in rgb.iter_mut().zip(v) {
                        put(dst, v);
                    }
                }
                PixelPlane::ColorRgb(v) => {
                    for (dst, &v) in rgb.iter_mut().zip(v) {
                        put(dst, (v >> shift) as u8);
                    }
                }
                PixelPlane::Gray16(v) => {
                    let range = processor_range(plane, doc.display_range);
                    let min = range.min as i32;
                    let scale =
                        256.0 / f64::from((range.max as i32).wrapping_sub(min).wrapping_add(1));
                    for (dst, &v) in rgb.iter_mut().zip(v) {
                        put(dst, short_to_byte(v, min, scale, 255));
                    }
                }
                PixelPlane::Gray32(v) => {
                    let range = processor_range(plane, doc.display_range);
                    let scale = 255.0 / (range.max - range.min);
                    for (dst, &v) in rgb.iter_mut().zip(v) {
                        put(dst, float_to_byte(v, range.min, scale));
                    }
                }
            }
        }
        planes.push(PixelPlane::ColorRgb(rgb));
    }
    planes
}

fn rgb_composite(
    width: u32,
    height: u32,
    planes: Vec<PixelPlane>,
) -> Result<ImageDocument, CoreError> {
    let count = planes.len();
    let mut channels = Vec::with_capacity(count * 3);
    for plane in planes {
        let PixelPlane::ColorRgb(pixels) = plane else {
            unreachable!()
        };
        for shift in [16, 8, 0] {
            channels.push(PixelPlane::Gray8(
                pixels.iter().map(|&v| (v >> shift) as u8).collect(),
            ));
        }
    }
    let mut out =
        ImageDocument::new_hyperstack("Composite", width, height, channels, 3, count as u32, 1)?;
    if count == 1 {
        out.slice_labels = ["Red", "Green", "Blue"]
            .map(|s| Some(s.to_owned()))
            .to_vec();
    }
    out.composite_display = Some(CompositeDisplay::new(
        3,
        out.display_range,
        CompositeDisplayMode::Composite,
    ));
    Ok(out)
}

fn merge_hyperstacks(
    first: &ImageDocument,
    selected: &[(usize, &ImageDocument)],
    ignore_luts: bool,
) -> Result<ImageDocument, CoreError> {
    let count = selected.len() as u32;
    let size = first.n_slices as usize * first.n_frames as usize;
    if size == 0 || size > first.slices.len() {
        return Err(CoreError::InvalidOperation("Invalid source stack."));
    }
    let mut planes = Vec::with_capacity(selected.len() * size);
    let mut labels = Vec::with_capacity(planes.capacity());
    let depth = first.plane().bit_depth();
    for i in 0..size {
        for &(_, doc) in selected {
            let plane = match &doc.slices[i] {
                PixelPlane::Color256 { pixels, .. } => PixelPlane::Gray8(pixels.clone()),
                other => other.clone(),
            };
            // An implicit composite (C4-C7 or Z/T) uses ImageStack.convertType.
            if plane.bit_depth() != depth {
                let mut tmp = ImageDocument::new("", doc.width, doc.height, plane)?;
                tmp.display_range = doc.display_range;
                match depth {
                    8 => tmp.convert_to_8bit(),
                    16 => tmp.convert_to_16bit()?,
                    32 => tmp.convert_to_32bit()?,
                    _ => {
                        return Err(CoreError::InvalidOperation(
                            "Source hyperstacks cannot be RGB.",
                        ))
                    }
                }
                planes.push(tmp.slices.remove(0));
            } else {
                planes.push(plane);
            }
            labels.push(doc.slice_labels.get(i).cloned().flatten());
        }
    }
    let title = first
        .title
        .strip_prefix("C1-")
        .unwrap_or(if first.n_frames > 1 {
            "Merged"
        } else {
            "Composite"
        });
    let mut out = ImageDocument::new_hyperstack(
        title,
        first.width,
        first.height,
        planes,
        count,
        first.n_slices,
        first.n_frames,
    )?;
    out.slice_labels = labels;
    let use_colors = ignore_luts
        || selected
            .iter()
            .all(|(_, doc)| !doc.current_display_lut().is_some_and(Lut256::is_color));
    let mut display = CompositeDisplay::new(7, out.display_range, CompositeDisplayMode::Composite);
    // Keep the slot's color even when empty slots have been removed.
    display.channels = selected
        .iter()
        .map(|&(slot, doc)| {
            let mut channel = display.channels[slot].clone();
            if !use_colors {
                channel.lut = doc.current_display_lut().cloned().unwrap_or_default();
            }
            channel.display_range = processor_range(doc.plane(), doc.display_range);
            channel
        })
        .collect();
    display.custom_luts = true;
    out.display_range = display.channels[0].display_range;
    out.composite_display = Some(display);
    Ok(out)
}

fn flatten_channels(doc: &ImageDocument) -> Result<ImageDocument, CoreError> {
    let display = doc
        .composite_display
        .as_ref()
        .ok_or(CoreError::InvalidOperation("Composite image required"))?;
    let mut pixels = vec![0xff000000; doc.plane().len()];
    for (plane, ch) in doc.slices.iter().zip(&display.channels) {
        let PixelPlane::ColorRgb(rgb) =
            plane_to_displayed_rgb(plane, ch.display_range, true, Some(&ch.lut))
        else {
            unreachable!()
        };
        for (dst, src) in pixels.iter_mut().zip(rgb) {
            let [_, r, g, b] = u32::to_be_bytes(*dst);
            let [_, r2, g2, b2] = src.to_be_bytes();
            *dst = u32::from_be_bytes([
                255,
                r.saturating_add(r2),
                g.saturating_add(g2),
                b.saturating_add(b2),
            ]);
        }
    }
    ImageDocument::new("RGB", doc.width, doc.height, PixelPlane::ColorRgb(pixels))
}
