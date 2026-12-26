//! `Image > Stacks > Add Slice` and `Delete Slice` for stacks.
//!
//! Both commands use StackEditor.java 30-234. Surviving pixels, calibration,
//! ROI and title are retained. setStack creates a fresh processor, clearing
//! its threshold and resetting RGB display limits. Grayscale display limits
//! are copied from the stack. The document Undo snapshot is cleared.

use crate::{CoreError, DisplayRange, ImageDocument, PixelPlane};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StackAxis {
    Channel,
    Slice,
    Frame,
}
impl StackAxis {
    pub const ALL: [Self; 3] = [Self::Channel, Self::Slice, Self::Frame];
    pub fn label(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Slice => "slice",
            Self::Frame => "frame",
        }
    }
    pub fn len_in(self, doc: &ImageDocument) -> u32 {
        match self {
            Self::Channel => doc.n_channels,
            Self::Slice => doc.n_slices,
            Self::Frame => doc.n_frames,
        }
    }
    pub fn default_for(doc: &ImageDocument) -> Self {
        if doc.n_slices > 1 {
            Self::Slice
        } else if doc.n_frames > 1 {
            Self::Frame
        } else {
            Self::Channel
        }
    }
}

impl ImageDocument {
    pub fn axis_dialog_required(&self, delete: bool) -> bool {
        self.is_hyperstack()
            || (self.composite_display.is_some()
                && (!delete
                    || self.stack_size() == self.n_channels as usize && self.stack_size() > 1))
    }

    pub fn edit_stack_axis(
        &mut self,
        axis: StackAxis,
        delete: bool,
        prepend: bool,
    ) -> Result<(), CoreError> {
        let count = axis.len_in(self);
        if delete && count <= 1 {
            return Err(CoreError::InvalidOperation(
                "Cannot delete the only element of a stack axis",
            ));
        }
        if self
            .n_channels
            .checked_mul(self.n_slices)
            .and_then(|n| n.checked_mul(self.n_frames))
            .map(|n| n as usize)
            != Some(self.stack_size())
            || self.stack_size() == 0
            || self.slice_labels.len() != self.stack_size()
            || self
                .composite_display
                .as_ref()
                .is_some_and(|d| d.channels.len() != self.n_channels as usize)
        {
            return Err(CoreError::InvalidOperation("Invalid stack layout"));
        }
        let (current, stride) = match axis {
            StackAxis::Channel => (self.get_channel(), 1),
            StackAxis::Slice => (self.get_slice(), self.n_channels),
            StackAxis::Frame => (self.get_frame(), self.n_channels * self.n_slices),
        };
        let stride = stride as usize;
        let index = if !delete && prepend {
            0
        } else {
            current.clamp(1, count) as usize - usize::from(delete)
        };
        // Each C-fastest block contains one contiguous run per axis value
        // (StackEditor.java 98-138, 196-220). Move labels with their planes.
        let blank = (!delete).then(|| self.slices[0].empty_like(self.slices[0].len()));
        let mut old = std::mem::take(&mut self.slices)
            .into_iter()
            .zip(std::mem::take(&mut self.slice_labels));

        while old.len() > 0 {
            for i in 0..=count as usize {
                if let Some(blank) = blank.as_ref().filter(|_| i == index) {
                    self.slices
                        .extend(std::iter::repeat_n(blank.clone(), stride));
                    self.slice_labels.extend(std::iter::repeat_n(None, stride));
                }
                if i == count as usize {
                    break;
                }
                for (plane, label) in old.by_ref().take(stride) {
                    if !delete || i != index {
                        self.slices.push(plane);
                        self.slice_labels.push(label);
                    }
                }
            }
        }
        let size = if delete { count - 1 } else { count + 1 };
        match axis {
            StackAxis::Channel => {
                self.n_channels = size;
                if let Some(display) = &mut self.composite_display {
                    if delete {
                        display.channels.remove(index);
                    } else {
                        let gray: Vec<u8> = (0..=255).collect();
                        display.channels.insert(
                            index,
                            crate::CompositeChannelDisplay {
                                lut: crate::Lut256 {
                                    r: gray.clone(),
                                    g: gray.clone(),
                                    b: gray,
                                },
                                display_range: DisplayRange { min: 0., max: 0. },
                                processor_range: None,
                                byte_lut_range: None,
                            },
                        );
                    }
                    display.custom_luts = true;
                    if self.n_slices as usize == self.stack_size() {
                        self.composite_display = None;
                    }
                }
            }
            StackAxis::Slice => self.n_slices = size,
            StackAxis::Frame => self.n_frames = size,
        }
        // ImagePlus.setStack (844-863) keeps the cached C/Z/T separately
        // from the linear slice in batch mode, even across dimension changes.
        if prepend && !delete {
            self.current_slice = 1;
            self.position = [1; 3];
        } else if self.current_slice as usize > self.stack_size() {
            let last = self.stack_size() as u32;
            self.position = [1, last, 1];
            self.set_current_slice(last);
        }
        self.reset_stack_processor();
        self.sync_composite_display_range(true, true);
        Ok(())
    }
    /// `run("Add Slice")` (StackEditor.java 30-49).
    ///
    /// `insert_before_current` is `IJ.altKeyDown()`: the blank slice goes in
    /// front of the current slice instead of after it. The blank slice is
    /// `ip.createProcessor(width, height)` of the current slice, i.e. an
    /// all-zero plane of the same type and colour model
    /// (ByteProcessor.java 136-143, ColorProcessor.java 98-102,
    /// ShortProcessor.java 183-188, FloatProcessor.java 236-241).
    pub fn add_slice(&mut self, insert_before_current: bool) -> Result<(), CoreError> {
        if self.axis_dialog_required(false) {
            return self.edit_stack_axis(StackAxis::default_for(self), false, false);
        }
        let len = self.width as usize * self.height as usize;
        let blank = self.slices[self.current_slice_index()].empty_like(len);
        // StackEditor.java 41-43: `n` is the one-based current slice, and
        // ImageStack.addSlice(label, ip, n) inserts at the zero-based index
        // `n`, so the new slice lands at one-based index `n + 1`.
        let mut n = self.current_slice as i32;
        if insert_before_current {
            n -= 1;
        }
        let index = n.max(0) as usize;
        self.slices.insert(index, blank);
        self.slice_labels.insert(index, None);
        self.verify_dimensions();
        // StackEditor.java 44-45: setStack(null, stack) then setSlice(n+1).
        self.set_current_slice((n + 1) as u32);
        self.reset_stack_processor();
        Ok(())
    }

    /// `run("Delete Slice")` (StackEditor.java 51-71).
    ///
    /// The last remaining slice cannot be deleted: ImageJ reports
    /// `"Delete Slice" requires a stack` before locking the image.
    pub fn delete_slice(&mut self) -> Result<(), CoreError> {
        if self.slices.len() < 2 {
            return Err(CoreError::DeleteSliceRequiresStack);
        }
        if self.axis_dialog_required(true) {
            return self.edit_stack_axis(StackAxis::default_for(self), true, false);
        }
        let n = self.current_slice as usize;
        self.slices.remove(n - 1);
        self.slice_labels.remove(n - 1);
        self.verify_dimensions();
        if self.slices.len() == 1 {
            if let Some(label) = &self.slice_labels[0] {
                self.slice_label_property = Some(label.clone());
            }
        }
        // StackEditor.java 67-68: `if (n--<1) n = 1;` leaves 0 for n == 1, and
        // ImagePlus.setSlice ignores an index below 1 (ImagePlus.java 1972),
        // so the current slice stays 1 in that case.
        let next = if n < 2 { 1 } else { n - 1 };
        self.set_current_slice(next as u32);
        self.reset_stack_processor();
        Ok(())
    }

    fn reset_stack_processor(&mut self) {
        // setStack replaces the processor (ImagePlus.java 848-852).
        // ImageStack.getProcessor carries min/max only for non-RGB types
        // (ImageStack.java 308-336); thresholds are never copied.
        self.threshold = None;
        if matches!(self.plane(), PixelPlane::ColorRgb(_)) {
            self.display_range = DisplayRange {
                min: 0.0,
                max: 255.0,
            };
        }
        self.snapshot = None;
        self.snapshot_dimensions = None;
        self.snapshot_display_range = None;
        self.snapshot_byte_lut_unscaled = None;
        self.snapshot_lut = None;
    }
}
