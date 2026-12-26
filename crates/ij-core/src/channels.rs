use crate::{CompositeDisplayMode, CoreError, DisplayRange, ImageDocument, PixelPlane};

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
