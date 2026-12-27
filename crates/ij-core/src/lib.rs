pub mod binary;
pub mod binary_morphology;
mod channels;
pub mod contrast;
pub mod enhance;
mod background;
pub use background::BackgroundOptions;
pub mod edit;
pub mod fft;
pub mod filters;
pub mod histogram;
pub mod math;
pub mod maxima;
pub mod new_image;
pub mod particles;
pub mod stack_convert;
pub mod stack_edit;
pub mod threshold_palette;
pub mod transform;
pub mod wand;
pub mod zproject;

pub use binary::StackBinaryOptions;
pub use channels::{merge_channels, ChannelMerge};
pub use contrast::{
    adjust_brightness, adjust_contrast, adjust_max, adjust_min, auto_contrast_range,
    default_contrast_range, reset, set_min_and_max,
    slider_positions, slider_range_for, ContrastState, SLIDER_RANGE,
};
pub use filters::{AutoThresholdMethod, RankFilterKind};
pub use histogram::{display_histogram, DisplayHistogram};
pub use new_image::{NewImageFill, NewImageType};
pub use particles::{AnalyzedParticle, ParticleAnalysisOptions};
pub use stack_convert::{
    images_to_stack, images_to_stack_plan, stack_to_images, ImagesToStackMethod,
    ImagesToStackOptions, ImagesToStackOutput, ImagesToStackPlan, StackConvertError, StackType,
    IMAGES_TO_STACK_METHODS,
};
pub use threshold_palette::{
    adjust_max_threshold, adjust_min_threshold, format_threshold_label, plot_threshold_bins,
    scale_down, scale_up, scale_up_and_set, threshold_to_sliders, ThresholdSliders,
    DEFAULT_MAX_SLIDER, DEFAULT_MAX_THRESHOLD, DEFAULT_MIN_SLIDER, DEFAULT_MIN_THRESHOLD,
    FLOAT_NEG_LIMIT, FLOAT_POS_LIMIT, NO_THRESHOLD_PLOT_BIN, THRESHOLD_SLIDER_RANGE,
};
pub use wand::{Wand, WandMode};
pub use zproject::{ZProjectionMethod, ZProjectionOptions};
pub use edit::CREATE_SELECTION_NOT_MASK_OR_THRESHOLDED;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum CoreError {
    #[error("invalid image dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("pixel buffer length {actual} does not match expected {expected} ({width}x{height})")]
    BufferLengthMismatch {
        width: u32,
        height: u32,
        expected: usize,
        actual: usize,
    },
    #[error("coordinate ({x}, {y}) out of bounds for {width}x{height}")]
    OutOfBounds {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    #[error("invalid ROI rectangle: x={x}, y={y}, width={width}, height={height}")]
    InvalidRoi {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    #[error("empty selection or no pixels inside threshold")]
    EmptySelection,
    /// `Analyzer.summarize` reads `rt.getLabel(rt.size()-1)` before its
    /// one-row guard, so an empty table throws "Row out of range"
    /// (Analyzer.java 889, ResultsTable.java 542-545).
    #[error("Results table is empty")]
    EmptyResults,
    #[error("{0}")]
    InvalidOperation(&'static str),
    #[error("polygon ROI needs at least 3 non-collinear points")]
    InvalidPolygon,
    #[error("measurement of {0} ROIs is not implemented")]
    UnsupportedRoi(&'static str),
    #[error("filter {filter} is not implemented for {pixel_type} images")]
    UnsupportedFilter {
        filter: &'static str,
        pixel_type: &'static str,
    },
    #[error("filter {filter} does not support {parameter}={value}")]
    InvalidFilterParameter {
        filter: &'static str,
        parameter: &'static str,
        value: String,
    },
    #[error("image stack must contain at least one slice")]
    EmptyStack,
    #[error("invalid stack dimensions {channels}x{slices}x{frames} for {stack_size} slices")]
    InvalidStackDimensions {
        channels: u32,
        slices: u32,
        frames: u32,
        stack_size: usize,
    },
    #[error("stack index {index} out of range 1..={stack_size}")]
    StackIndexOutOfRange { index: i32, stack_size: usize },
    /// `IJ.error("\"Delete Slice\" requires a stack")`
    /// (original_imagej/ij/plugin/StackEditor.java 52-53).
    #[error("\"Delete Slice\" requires a stack")]
    DeleteSliceRequiresStack,
    #[error("auto-threshold method \"{0}\" is not implemented (supported: IsoData, Otsu)")]
    UnsupportedThresholdMethod(String),
    #[error("8-bit stack required to process a single slice (Thresholder.java 129-131)")]
    Gray8StackRequiredForOnlyCurrentSlice,
    #[error("auto-threshold is not implemented for {pixel_type} images")]
    UnsupportedThreshold { pixel_type: &'static str },
    #[error("auto-threshold on a {stack_size}-slice stack is not implemented yet")]
    UnsupportedThresholdStack { stack_size: usize },
    #[error("auto-threshold needs a 256-bin histogram, got {bins} bins")]
    UnsupportedThresholdHistogram { bins: usize },
    #[error("16-bit auto-threshold needs a 256- to 65536-bin histogram, got {bins} bins")]
    UnsupportedThresholdHistogram16 { bins: usize },
    #[error("auto-threshold option \"{option}\" requires a 16-bit image, got {pixel_type}")]
    UnsupportedThresholdOption {
        option: &'static str,
        pixel_type: &'static str,
    },
    #[error(
        "auto-threshold cannot select a bin range from a {bins}-bin histogram with no nonzero bins"
    )]
    EmptyThresholdHistogram { bins: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompositeProjection {
    Sum,
    Min,
    Max,
    Invert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompositeDisplayMode {
    Composite,
    Color,
    Grayscale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositeChannelDisplay {
    pub lut: Lut256,
    pub display_range: DisplayRange,
    #[serde(default)]
    pub processor_range: Option<DisplayRange>,
    /// ByteProcessor's baked color model can differ from the original LUT range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_lut_range: Option<DisplayRange>,
}

impl CompositeChannelDisplay {
    fn rounded_byte_range(range: DisplayRange) -> DisplayRange {
        DisplayRange {
            min: f64::from(java_round_to_i32(range.min)),
            max: f64::from(java_round_to_i32(range.max)),
        }
    }

    pub fn rendering_range(
        &self,
        projection: CompositeProjection,
        current_byte: bool,
    ) -> DisplayRange {
        let range = if self.display_range.min == 0.0 && self.display_range.max == 0.0 {
            self.processor_range.unwrap_or(self.display_range)
        } else {
            self.display_range
        };
        // updateImage re-applies the current processor's rounded bounds. Invert
        // bypasses the baked color model (CompositeImage.java 289, 367-376).
        if current_byte {
            Self::rounded_byte_range(range)
        } else if projection != CompositeProjection::Invert {
            self.byte_lut_range.unwrap_or(range)
        } else {
            range
        }
    }
}

/// CompositeImage's per-channel LUT array. Presence of this value means the
/// image is composite; ordinary multi-channel ImagePlus values keep using the
/// shared processor LUT and have `None` here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositeDisplay {
    #[serde(default)]
    pub hidden: [bool; 8],
    pub mode: CompositeDisplayMode,
    pub channels: Vec<CompositeChannelDisplay>,
    /// CompositeImage.customLuts: whether channel LUTs were explicitly
    /// replaced, independent of whether their entries differ from the defaults.
    #[serde(default)]
    pub custom_luts: bool,
}

impl CompositeDisplay {
    /// Default channel LUTs installed by `CompositeImage.setupLuts`: red,
    /// green, blue, white, cyan, magenta, yellow, then white beyond 7 channels.
    pub fn new(
        channel_count: u32,
        display_range: DisplayRange,
        mode: CompositeDisplayMode,
    ) -> Self {
        const COLORS: [(u8, u8, u8); 8] = [
            (255, 0, 0),
            (0, 255, 0),
            (0, 0, 255),
            (255, 255, 255),
            (0, 255, 255),
            (255, 0, 255),
            (255, 255, 0),
            (255, 255, 255),
        ];
        let channels = (0..channel_count)
            .map(|index| {
                let (red, green, blue) = COLORS[index.min(7) as usize];
                let lut = Lut256 {
                    r: (0..=255u32).map(|i| (i * u32::from(red) / 255) as u8).collect(),
                    g: (0..=255u32).map(|i| (i * u32::from(green) / 255) as u8).collect(),
                    b: (0..=255u32).map(|i| (i * u32::from(blue) / 255) as u8).collect(),
                };
                CompositeChannelDisplay {
                    lut,
                    display_range,
                    processor_range: None,
                    byte_lut_range: None,
                }
            })
            .collect();
        // CompositeImage corrects an impossible composite-mode request to
        // color mode when there are more than MAX_CHANNELS=8 channels
        // (CompositeImage.java 66-67).
        let mode = if mode == CompositeDisplayMode::Composite && channel_count > 8 {
            CompositeDisplayMode::Color
        } else {
            mode
        };
        Self {
            mode,
            channels,
            hidden: [false; 8],
            custom_luts: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lut256 {
    pub r: Vec<u8>,
    pub g: Vec<u8>,
    pub b: Vec<u8>,
}

impl Default for Lut256 {
    fn default() -> Self {
        let r: Vec<u8> = (0..=255).collect();
        let g: Vec<u8> = (0..=255).collect();
        let b: Vec<u8> = (0..=255).collect();
        Self { r, g, b }
    }
}

impl Lut256 {
    /// `ImageProcessor.isInvertedLut` (ImageProcessor.java 299-320): true when
    /// no LUT entry raises the summed RGB value, i.e. zero displays as white.
    pub fn is_inverted(&self) -> bool {
        for i in 1..255 {
            let previous =
                u32::from(self.r[i - 1]) + u32::from(self.g[i - 1]) + u32::from(self.b[i - 1]);
            let current = u32::from(self.r[i]) + u32::from(self.g[i]) + u32::from(self.b[i]);
            if previous < current {
                return false;
            }
        }
        true
    }

    /// `ImageProcessor.isColorLut` (ImageProcessor.java 327-350): true when any
    /// entry is not gray.
    pub fn is_color(&self) -> bool {
        (0..256).any(|i| self.r[i] != self.g[i] || self.g[i] != self.b[i])
    }

    /// `ImageProcessor.isDefaultLut` (ImageProcessor.java 387-410): entrywise
    /// equality with the ascending grayscale LUT, not object identity.
    pub fn is_default(&self) -> bool {
        self.r.len() == 256
            && self.g.len() == 256
            && self.b.len() == 256
            && (0..256).all(|i| {
                self.r[i] == i as u8 && self.g[i] == i as u8 && self.b[i] == i as u8
            })
    }

    /// `ImageProcessor.invertLut` (ImageProcessor.java 224-245): reverse all
    /// three LUT channels without changing pixels or the display range.
    pub fn inverted(&self) -> Self {
        let reverse = |channel: &[u8]| channel.iter().rev().copied().collect();
        Self {
            r: reverse(&self.r),
            g: reverse(&self.g),
            b: reverse(&self.b),
        }
    }
    /// `InvertAllLuts.txt` in `ij.jar`: complement each entry, rotate its HSV
    /// hue by half the hue circle, and round the resulting RGB entry.
    pub fn complement_hue_rotated(&self) -> Self {
        fn hsv_from_rgb(r: f64, g: f64, b: f64) -> [f64; 3] {
            let v = r.max(g).max(b);
            let c = v - r.min(g).min(b);
            let mut h = 0.0;
            if c > 0.0 {
                if v == r {
                    h = 256.0 / 6.0 * (g - b) / c;
                } else if v == g {
                    h = 256.0 / 6.0 * (2.0 + (b - r) / c);
                } else if v == b {
                    h = 256.0 / 6.0 * (4.0 + (r - g) / c);
                }
            }
            h = (h + 256.0) % 256.0;
            let s = if v > 0.0 { c / v * 256.0 } else { 0.0 };
            [h, s, v]
        }

        fn rgb_from_hsv(h: f64, s: f64, v: f64) -> [f64; 3] {
            let factor = |offset: f64| {
                let x = (offset + h / 256.0 * 6.0) % 6.0;
                (4.0 - x).min(1.0).min(x).max(0.0)
            };
            [
                v - v * s / 256.0 * factor(5.0),
                v - v * s / 256.0 * factor(3.0),
                v - v * s / 256.0 * factor(1.0),
            ]
        }

        let mut out = Lut256::default();
        for i in 0..256 {
            let hsv = hsv_from_rgb(
                255.0 - f64::from(self.r[i]),
                255.0 - f64::from(self.g[i]),
                255.0 - f64::from(self.b[i]),
            );
            let rgb = rgb_from_hsv((hsv[0] + 128.0) % 256.0, hsv[1], hsv[2]);
            out.r[i] = rgb[0].round() as u8;
            out.g[i] = rgb[1].round() as u8;
            out.b[i] = rgb[2].round() as u8;
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PixelPlane {
    Gray8(Vec<u8>),
    Color256 { pixels: Vec<u8>, lut: Box<Lut256> },
    Gray16(Vec<u16>),
    Gray32(Vec<f32>),
    ColorRgb(Vec<u32>),
}

impl PartialEq for PixelPlane {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Gray8(a), Self::Gray8(b)) => a == b,
            (Self::Gray16(a), Self::Gray16(b)) => a == b,
            // ImageWriter.java:166,175 writes raw bits. An unchanged NaN must
            // survive a document comparison without invalidating Undo.
            (Self::Gray32(a), Self::Gray32(b)) => {
                a.iter().map(|v| v.to_bits()).eq(b.iter().map(|v| v.to_bits()))
            }
            (Self::ColorRgb(a), Self::ColorRgb(b)) => a == b,
            (Self::Color256 { pixels: a, lut: l }, Self::Color256 { pixels: b, lut: r }) => {
                a == b && l == r
            }
            _ => false,
        }
    }
}

impl PixelPlane {
    pub fn len(&self) -> usize {
        match self {
            Self::Gray8(v) => v.len(),
            Self::Color256 { pixels, .. } => pixels.len(),
            Self::Gray16(v) => v.len(),
            Self::Gray32(v) => v.len(),
            Self::ColorRgb(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn bit_depth(&self) -> u8 {
        match self {
            Self::Gray8(_) | Self::Color256 { .. } => 8,
            Self::Gray16(_) => 16,
            Self::ColorRgb(_) => 24,
            Self::Gray32(_) => 32,
        }
    }

    pub fn sample_f64(&self, idx: usize) -> f64 {
        match self {
            Self::Gray8(v) => v[idx] as f64,
            Self::Color256 { pixels, .. } => pixels[idx] as f64,
            Self::Gray16(v) => v[idx] as f64,
            Self::Gray32(v) => v[idx] as f64,
            Self::ColorRgb(v) => {
                let c = v[idx];
                let r = ((c >> 16) & 0xff) as f64;
                let g = ((c >> 8) & 0xff) as f64;
                let b = (c & 0xff) as f64;
                (r + g + b) / 3.0
            }
        }
    }

    /// Swaps two pixels of the same plane. `ImageProcessor.getPixel`/`putPixel`
    /// round-trip through the processor's own storage, so the swap is exact for
    /// every type, including float bit patterns.
    fn swap_pixels(&mut self, a: usize, b: usize) {
        match self {
            Self::Gray8(v) => v.swap(a, b),
            Self::Color256 { pixels, .. } => pixels.swap(a, b),
            Self::Gray16(v) => v.swap(a, b),
            Self::Gray32(v) => v.swap(a, b),
            Self::ColorRgb(v) => v.swap(a, b),
        }
    }

    /// An all-zero plane of the same type and colour model, matching
    /// `createProcessor(width, height)` (ImageProcessor.java 98-102, 136-143,
    /// 183-188, 236-241).
    fn empty_like(&self, len: usize) -> PixelPlane {
        match self {
            Self::Gray8(_) => PixelPlane::Gray8(vec![0; len]),
            Self::Color256 { lut, .. } => PixelPlane::Color256 {
                pixels: vec![0; len],
                lut: lut.clone(),
            },
            Self::Gray16(_) => PixelPlane::Gray16(vec![0; len]),
            Self::Gray32(_) => PixelPlane::Gray32(vec![0.0; len]),
            Self::ColorRgb(_) => PixelPlane::ColorRgb(vec![0; len]),
        }
    }

    fn copy_pixel_from(&mut self, source: &PixelPlane, from: usize, to: usize) {
        match (self, source) {
            (Self::Gray8(dst), Self::Gray8(src)) => dst[to] = src[from],
            (Self::Color256 { pixels: dst, .. }, Self::Color256 { pixels: src, .. }) => {
                dst[to] = src[from]
            }
            (Self::Gray16(dst), Self::Gray16(src)) => dst[to] = src[from],
            (Self::Gray32(dst), Self::Gray32(src)) => dst[to] = src[from],
            (Self::ColorRgb(dst), Self::ColorRgb(src)) => dst[to] = src[from],
            _ => unreachable!("rotate_plane_90 keeps the source plane type"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisplayRange {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayLutSnapshot {
    pub display_lut: Option<Lut256>,
    pub byte_lut_range: Option<DisplayRange>,
}

impl Default for DisplayRange {
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 255.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub pixel_width: f64,
    pub pixel_height: f64,
    pub pixel_depth: f64,
    pub unit: String,
    pub invert_y: bool,
    /// `Calibration.xOrigin`/`yOrigin` (Calibration.java 24-25). The Transform
    /// commands move them (Transformer.java 29-76).
    #[serde(default)]
    pub x_origin: f64,
    #[serde(default)]
    pub y_origin: f64,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            pixel_width: 1.0,
            pixel_height: 1.0,
            pixel_depth: 1.0,
            unit: "pixel".to_string(),
            invert_y: false,
            x_origin: 0.0,
            y_origin: 0.0,
        }
    }
}

/// `Calibration.setUnit` (original_imagej/ij/measure/Calibration.java 128-137):
/// an empty unit becomes "pixel", "um" becomes the micro sign and "A" becomes
/// the angstrom sign.
fn sanitize_calibration_unit(unit: &str) -> String {
    match unit {
        "" => "pixel".to_string(),
        "um" => "\u{00b5}m".to_string(),
        "A" => "\u{00C5}".to_string(),
        other => other.to_string(),
    }
}

impl Calibration {
    pub fn transform_x(&self, x: f64) -> f64 {
        x * self.pixel_width
    }

    pub fn transform_y(&self, y: f64, image_height: u32) -> f64 {
        if self.invert_y {
            (image_height as f64 - y - 1.0) * self.pixel_height
        } else {
            y * self.pixel_height
        }
    }

    /// `Calibration.scaled()` (Calibration.java 92-94).
    pub fn scaled(&self) -> bool {
        self.pixel_width != 1.0
            || self.pixel_height != 1.0
            || self.pixel_depth != 1.0
            || self.unit != "pixel"
    }

    /// `Calibration.setUnit` with its unit canonicalization
    /// (Calibration.java 103-136).
    pub fn set_unit(&mut self, unit: &str) {
        self.unit = sanitize_calibration_unit(unit);
    }

    /// Applies the values read from `Analyze > Set Scale...`
    /// (ScaleDialog.java 90-108).
    ///
    /// `distance` and `known` are the dialog's "Distance in pixels" and "Known
    /// distance" fields, `aspect` its "Pixel aspect ratio" and `unit` its
    /// "Unit of length". A non-positive distance/known or a pixel/empty unit
    /// resets spatial scaling; otherwise pixelDepth follows pixelWidth while it
    /// is still 1.0.
    pub fn apply_scale(&mut self, distance: f64, known: f64, aspect: f64, unit: &str) {
        // ScaleDialog.java 90-91: typing "unit" with equal distances means the
        // user did not choose a real unit.
        let unit = if distance == known && unit == "unit" {
            "pixel"
        } else {
            unit
        };
        let no_scale = distance <= 0.0
            || known <= 0.0
            || unit.starts_with("pixel")
            || unit.starts_with("Pixel")
            || unit.is_empty();
        if no_scale {
            self.pixel_width = 1.0;
            self.pixel_height = 1.0;
            self.pixel_depth = 1.0;
            self.set_unit("pixel");
        } else {
            self.pixel_width = known / distance;
            if self.pixel_depth == 1.0 {
                self.pixel_depth = self.pixel_width;
            }
            // ScaleDialog.java 103-106: zero aspect also means square pixels.
            self.pixel_height = if aspect != 0.0 {
                self.pixel_width * aspect
            } else {
                self.pixel_width
            };
            self.set_unit(unit);
        }
    }

    /// `ImagePlus.removeScale` (ImagePlus.java 2206-2216).
    pub fn remove_scale(&mut self) {
        self.pixel_width = 1.0;
        self.pixel_height = 1.0;
        self.pixel_depth = 1.0;
        self.set_unit("pixel");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectRoi {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl RectRoi {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Result<Self, CoreError> {
        if width <= 0 || height <= 0 {
            return Err(CoreError::InvalidRoi {
                x,
                y,
                width,
                height,
            });
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn clamp_to(
        &self,
        img_width: u32,
        img_height: u32,
    ) -> Result<(u32, u32, u32, u32), CoreError> {
        let x0 = self.x.max(0) as u32;
        let y0 = self.y.max(0) as u32;
        let x1 = (self.x.saturating_add(self.width)).clamp(0, img_width as i32) as u32;
        let y1 = (self.y.saturating_add(self.height)).clamp(0, img_height as i32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return Err(CoreError::EmptySelection);
        }
        Ok((x0, y0, x1 - x0, y1 - y0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolygonRoi {
    pub xpoints: Vec<i32>,
    pub ypoints: Vec<i32>,
}

impl PolygonRoi {
    pub fn new(points: &[(i32, i32)]) -> Result<Self, CoreError> {
        if points.len() < 3 {
            return Err(CoreError::InvalidPolygon);
        }
        let xpoints: Vec<i32> = points.iter().map(|p| p.0).collect();
        let ypoints: Vec<i32> = points.iter().map(|p| p.1).collect();
        Ok(Self { xpoints, ypoints })
    }

    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        polygon_bounds(&self.xpoints, &self.ypoints)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointRoi {
    pub points: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AngleRoi {
    pub points: [(i32, i32); 3],
}

impl AngleRoi {
    pub fn angle(&self) -> f64 {
        let direction = |a: (i32, i32), b: (i32, i32)| {
            let dx = f64::from(b.0) - f64::from(a.0);
            let dy = f64::from(a.1) - f64::from(b.1);
            (180.0 / std::f64::consts::PI) * dy.atan2(dx)
        };
        // PolygonRoi.getAngleAsString, lines 773-788, also defines coincident arms.
        let angle = (180.0
            - (direction(self.points[0], self.points[1])
                - direction(self.points[1], self.points[2]))
            .abs())
        .abs();
        if angle > 180.0 { 360.0 - angle } else { angle }
    }
}

fn point_bounds(points: &[(i32, i32)]) -> (i32, i32, i32, i32) {
    let xs: Vec<_> = points.iter().map(|p| p.0).collect();
    let ys: Vec<_> = points.iter().map(|p| p.1).collect();
    if points.is_empty() {
        (0, 0, 0, 0)
    } else {
        polygon_bounds(&xs, &ys)
    }
}

/// A straight line selection. Line ROIs are not areas: ImageJ resets the
/// processor ROI before filters such as Invert (ImagePlus.setRoi lines
/// 2080-2083), and Analyzer measures a sampled profile instead of a mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRoi {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl LineRoi {
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        // Line.updateCoordinates sets width/height to |dx|/|dy| (Line.java
        // lines 355-359).
        (
            self.x1.min(self.x2),
            self.y1.min(self.y2),
            (self.x2 - self.x1).abs(),
            (self.y2 - self.y1).abs(),
        )
    }

    /// `Line.getRawLength` (original_imagej/ij/gui/Line.java 440-442): the
    /// uncalibrated endpoint distance used as Set Scale's initial "Distance in
    /// pixels" value (ScaleDialog.java 40-42).
    pub fn raw_length(&self) -> f64 {
        let dx = f64::from(self.x2 - self.x1);
        let dy = f64::from(self.y2 - self.y1);
        (dx * dx + dy * dy).sqrt()
    }
}

/// A segmented line (`POLYLINE`) or freehand line (`FREELINE`) selection,
/// built by the Segmented Line / Freehand Line tools, by multi-point
/// `makeLine`, and by `makeSelection("polyline"/"freeline", ...)` with
/// integer coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolylineRoi {
    pub points: Vec<(i32, i32)>,
    /// Distinguishes `FREELINE` from `POLYLINE`: a freeline with more than
    /// two points reports a smoothed length
    /// (PolygonRoi.getSmoothedLineLength 1248-1258).
    pub freehand: bool,
}

impl PolylineRoi {
    /// Integer-coordinate open lines get the "draw area" bounds: the raw
    /// bounding span plus one on each axis, so both endpoint pixels are
    /// enclosed (`PolygonRoi.finishPolygon` increments width/height,
    /// PolygonRoi.java 571-573; `Roi.setIntBounds` 538-543).
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for &(x, y) in &self.points {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if self.points.is_empty() {
            return (0, 0, 1, 1);
        }
        (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
    }

    /// `PolygonRoi.getLength` for `POLYLINE`/`FREELINE`
    /// (PolygonRoi.java 1389-1422, 1444-1463).
    pub fn length(&self, pixel_width: f64, pixel_height: f64) -> f64 {
        let n = self.points.len();
        if n < 2 {
            return 0.0;
        }
        // Java takes the smoothed length for a FREELINE with more than two
        // points unless the ROI width or height is zero. That guard is on
        // the finishPolygon-inflated bounds, which are always >= 1 here, so
        // the smoothing branch always applies (PolygonRoi.java 1397-1400).
        if self.freehand && n > 2 {
            return self.smoothed_length(pixel_width, pixel_height);
        }
        // getLength(int[], ...): plain calibrated segment sums; open lines
        // never close the shape (closeShape = isArea()).
        self.points
            .windows(2)
            .map(|pair| {
                let dx = f64::from(pair[1].0 - pair[0].0) * pixel_width;
                let dy = f64::from(pair[1].1 - pair[0].1) * pixel_height;
                (dx * dx + dy * dy).sqrt()
            })
            .sum()
    }

    /// `PolygonRoi.getSmoothedLineLength` with integer coordinates
    /// (PolygonRoi.java 1248-1258): the length of the polyline through the
    /// 3-point running averages of the vertices, endpoints included.
    fn smoothed_length(&self, pixel_width: f64, pixel_height: f64) -> f64 {
        let w2 = pixel_width * pixel_width;
        let h2 = pixel_height * pixel_height;
        // Java indexes xp[0..=2] directly, so n >= 3 here.
        let x: Vec<f64> = self.points.iter().map(|p| f64::from(p.0)).collect();
        let y: Vec<f64> = self.points.iter().map(|p| f64::from(p.1)).collect();
        let n = x.len();
        // dx = (x0+x1+x2)/3-x0, dy likewise
        let mut length =
            (((x[0] + x[1] + x[2]) / 3.0 - x[0]) * ((x[0] + x[1] + x[2]) / 3.0 - x[0]) * w2
                + ((y[0] + y[1] + y[2]) / 3.0 - y[0]) * ((y[0] + y[1] + y[2]) / 3.0 - y[0]) * h2)
                .sqrt();
        for i in 1..n - 2 {
            let dx = (x[i + 2] - x[i - 1]) / 3.0;
            let dy = (y[i + 2] - y[i - 1]) / 3.0;
            length += (dx * dx * w2 + dy * dy * h2).sqrt();
        }
        // dx = xp[nPoints-1]-(xp[n-3]+xp[n-2]+xp[n-1])/3
        let dx = x[n - 1] - (x[n - 3] + x[n - 2] + x[n - 1]) / 3.0;
        let dy = y[n - 1] - (y[n - 3] + y[n - 2] + y[n - 1]) / 3.0;
        length += (dx * dx * w2 + dy * dy * h2).sqrt();
        length
    }
}

/// A rasterized ROI mask in image coordinates. `pixels` is row-major over
/// `(width, height)` and is already clipped to the image, matching
/// ImageProcessor.setRoi(Rectangle), which crops a mask to the image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoiMask {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<bool>,
}

impl RoiMask {
    pub fn contains(&self, x: u32, y: u32) -> bool {
        if x < self.x || y < self.y {
            return false;
        }
        let lx = x - self.x;
        let ly = y - self.y;
        if lx >= self.width || ly >= self.height {
            return false;
        }
        self.pixels[(ly * self.width + lx) as usize]
    }
}

fn polygon_bounds(xpoints: &[i32], ypoints: &[i32]) -> (i32, i32, i32, i32) {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for (&x, &y) in xpoints.iter().zip(ypoints.iter()) {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (min_x, min_y, max_x - min_x, max_y - min_y)
}

fn convex_hull_area(points: &[(i32, i32)]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut sorted = points.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let cross = |a: (i32, i32), b: (i32, i32), c: (i32, i32)| -> i128 {
        let abx = i128::from(b.0) - i128::from(a.0);
        let aby = i128::from(b.1) - i128::from(a.1);
        let acx = i128::from(c.0) - i128::from(a.0);
        let acy = i128::from(c.1) - i128::from(a.1);
        abx * acy - aby * acx
    };
    let mut hull = Vec::with_capacity(sorted.len() * 2);
    for &point in &sorted {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0 {
            hull.pop();
        }
        hull.push(point);
    }
    let lower_len = hull.len();
    for &point in sorted.iter().rev().skip(1) {
        while hull.len() > lower_len
            && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0
        {
            hull.pop();
        }
        hull.push(point);
    }
    let twice_area: i128 = (0..hull.len())
        .map(|i| {
            let j = (i + 1) % hull.len();
            i128::from(hull[i].0) * i128::from(hull[j].1)
                - i128::from(hull[j].0) * i128::from(hull[i].1)
        })
        .sum();
    twice_area.abs() as f64 / 2.0
}

fn oval_convex_area(oval: RectRoi) -> f64 {
    // OvalRoi.getFloatPolygon passes a slightly expanded Ellipse2D through
    // ShapeRoi's 0.1-flatness path iterator, then Roi.getConvexHull rounds
    // those points before Analyzer.getArea uses the shoelace formula.
    let x = f64::from(oval.x) - 0.0004;
    let y = f64::from(oval.y) - 0.0004;
    let w = f64::from(oval.width) + 0.0008;
    let h = f64::from(oval.height) + 0.0008;
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    let rx = w / 2.0;
    let ry = h / 2.0;
    let k = 0.5522847498307933;
    let arcs = [
        ([(cx + rx, cy), (cx + rx, cy + k * ry), (cx + k * rx, cy + ry), (cx, cy + ry)]),
        ([(cx, cy + ry), (cx - k * rx, cy + ry), (cx - rx, cy + k * ry), (cx - rx, cy)]),
        ([(cx - rx, cy), (cx - rx, cy - k * ry), (cx - k * rx, cy - ry), (cx, cy - ry)]),
        ([(cx, cy - ry), (cx + k * rx, cy - ry), (cx + rx, cy - k * ry), (cx + rx, cy)]),
    ];
    let mut points = vec![arcs[0][0]];
    for arc in arcs {
        flatten_cubic(arc, 0, &mut points);
    }
    let mut points: Vec<(f64, f64)> = points
        .into_iter()
        .map(|(x, y)| (x as f32 as f64, y as f32 as f64))
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap());
    points.dedup();
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    let mut hull = Vec::new();
    for &point in &points {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0.0 {
            hull.pop();
        }
        hull.push(point);
    }
    let lower_len = hull.len();
    for &point in points.iter().rev().skip(1) {
        while hull.len() > lower_len && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0.0 {
            hull.pop();
        }
        hull.push(point);
    }
    let rounded: Vec<(i32, i32)> = hull
        .into_iter()
        .map(|(x, y)| ((x + 0.5).floor() as i32, (y + 0.5).floor() as i32))
        .collect();
    let twice_area: i128 = (0..rounded.len())
        .map(|i| {
            let j = (i + 1) % rounded.len();
            i128::from(rounded[i].0) * i128::from(rounded[j].1)
                - i128::from(rounded[j].0) * i128::from(rounded[i].1)
        })
        .sum();
    twice_area.abs() as f64 / 2.0
}

fn flatten_cubic(curve: [(f64, f64); 4], depth: u8, points: &mut Vec<(f64, f64)>) {
    let (x0, y0) = curve[0];
    let (x3, y3) = curve[3];
    let dx = x3 - x0;
    let dy = y3 - y0;
    let distance2 = |(x, y): (f64, f64)| {
        if dx == 0.0 && dy == 0.0 {
            (x - x0).powi(2) + (y - y0).powi(2)
        } else {
            let t = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy);
            (x - x0 - t * dx).powi(2) + (y - y0 - t * dy).powi(2)
        }
    };
    if depth >= 10 || distance2(curve[1]).max(distance2(curve[2])) < 0.01 {
        points.push(curve[3]);
        return;
    }
    let midpoint = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let p01 = midpoint(curve[0], curve[1]);
    let p12 = midpoint(curve[1], curve[2]);
    let p23 = midpoint(curve[2], curve[3]);
    let p012 = midpoint(p01, p12);
    let p123 = midpoint(p12, p23);
    let center = midpoint(p012, p123);
    flatten_cubic([curve[0], p01, p012, center], depth + 1, points);
    flatten_cubic([center, p123, p23, curve[3]], depth + 1, points);
}

fn polygon_perimeter(poly: &PolygonRoi, pixel_width: f64, pixel_height: f64) -> f64 {
    let n = poly.xpoints.len();
    if n < 2 {
        return 0.0;
    }
    let dx = |i: usize, j: usize| i64::from(poly.xpoints[j]) - i64::from(poly.xpoints[i]);
    let dy = |i: usize, j: usize| i64::from(poly.ypoints[j]) - i64::from(poly.ypoints[i]);
    let traced = (0..n).all(|i| {
        let j = (i + 1) % n;
        dx(i, j) == 0 || dy(i, j) == 0
    });
    if traced {
        // PolygonRoi.getTracedPerimeter shortens non-adjacent corners by
        // (w+h)-sqrt(w²+h²), even for an orthogonal user polygon.
        if n < 4 {
            return 0.0;
        }
        let mut sum_dx = 0i64;
        let mut sum_dy = 0i64;
        let mut corners = 0u32;
        let mut side = dx(n - 1, 0).abs() + dy(n - 1, 0).abs();
        let mut previous_dx = dx(n - 1, 0);
        let mut previous_dy = dy(n - 1, 0);
        let mut corner = false;
        for i in 0..n {
            let j = (i + 1) % n;
            let next_dx = dx(i, j);
            let next_dy = dy(i, j);
            sum_dx += previous_dx.abs();
            sum_dy += previous_dy.abs();
            if side > 1 || !corner {
                corner = true;
                corners += 1;
            } else {
                corner = false;
            }
            previous_dx = next_dx;
            previous_dy = next_dy;
            side = next_dx.abs() + next_dy.abs();
        }
        let corner_loss = pixel_width + pixel_height
            - (pixel_width * pixel_width + pixel_height * pixel_height).sqrt();
        return sum_dx as f64 * pixel_width + sum_dy as f64 * pixel_height
            - f64::from(corners) * corner_loss;
    }
    (0..n)
        .map(|i| {
            let j = (i + 1) % n;
            let x = dx(i, j) as f64 * pixel_width;
            let y = dy(i, j) as f64 * pixel_height;
            (x * x + y * y).sqrt()
        })
        .sum()
}

/// Closed paths in image coordinates. The final edge is implicit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShapeRoi {
    pub contours: Vec<PolygonRoi>,
}

impl ShapeRoi {
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        self.contours
            .iter()
            .map(PolygonRoi::bounds)
            .reduce(|(x, y, w, h), (a, b, c, d)| {
                let left = x.min(a);
                let top = y.min(b);
                (
                    left,
                    top,
                    (x + w).max(a + c) - left,
                    (y + h).max(b + d) - top,
                )
            })
            .unwrap_or_default()
    }

    fn mask(&self) -> Vec<bool> {
        let (x, y, w, h) = self.bounds();
        let mut pixels = vec![false; w as usize * h as usize];
        // ThresholdToSelection.java:402 uses WIND_EVEN_ODD for all subpaths.
        for p in &self.contours {
            let (a, b, c, d) = p.bounds();
            let local = polygon_mask(&p.xpoints, &p.ypoints, c, d);
            for j in 0..d {
                for i in 0..c {
                    pixels[((b - y + j) * w + a - x + i) as usize] ^= local[(j * c + i) as usize];
                }
            }
        }
        pixels
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Roi {
    Shape(ShapeRoi),
    Rect(RectRoi),
    Oval(RectRoi),
    Polygon(PolygonRoi),
    Line(LineRoi),
    Point(PointRoi),
    Angle(AngleRoi),
    Polyline(PolylineRoi),
}

impl Roi {
    // Resizer.java:51-60 intersects the actual paths before choosing the crop bounds.
    fn intersect_image(&self, width: u32, height: u32) -> Result<Self, CoreError> {
        let bounds = self.bounds();
        if !matches!(self, Self::Shape(_))
            || (bounds.0 >= 0
                && bounds.1 >= 0
                && bounds.0 + bounds.2 <= width as i32
                && bounds.1 + bounds.3 <= height as i32)
        {
            return Ok(self.clone());
        }
        let outside = CoreError::InvalidOperation("Selection is outside image");
        let mask = self
            .raster_mask(width, height)
            .map_err(|_| outside)?
            .unwrap();
        let pixels = mask
            .pixels
            .into_iter()
            .map(|b| if b { 255 } else { 0 })
            .collect();
        let mut doc =
            ImageDocument::new("crop", mask.width, mask.height, PixelPlane::Gray8(pixels))?;
        doc.create_selection(true)?;
        let contours = match doc.roi {
            Some(Roi::Polygon(p)) => vec![p],
            Some(Roi::Shape(s)) => s.contours,
            Some(Roi::Rect(r)) => {
                let (x, y, w, h) = (r.x, r.y, r.width, r.height);
                vec![PolygonRoi::new(&[
                    (x, y),
                    (x + w, y),
                    (x + w, y + h),
                    (x, y + h),
                ])?]
            }
            _ => return Err(CoreError::InvalidOperation("Selection is outside image")),
        };
        let mut result = Self::Shape(ShapeRoi { contours });
        let (x, y, _, _) = result.bounds();
        result.set_location(x + mask.x as i32, y + mask.y as i32);
        Ok(result)
    }

    pub fn is_area(&self) -> bool {
        matches!(self, Self::Rect(_) | Self::Oval(_) | Self::Polygon(_) | Self::Shape(_))
    }

    /// `Roi.isLine` covers straight, segmented, freehand and angle selections.
    pub fn is_line(&self) -> bool {
        matches!(self, Self::Line(_) | Self::Polyline(_) | Self::Angle(_))
    }

    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        match self {
            Self::Rect(r) | Self::Oval(r) => (r.x, r.y, r.width, r.height),
            Self::Polygon(p) => p.bounds(),
            Self::Shape(s) => s.bounds(),
            Self::Line(l) => l.bounds(),
            Self::Point(p) => {
                let (x, y, w, h) = point_bounds(&p.points);
                (x, y, w + 1, h + 1)
            }
            Self::Angle(a) => point_bounds(&a.points),
            Self::Polyline(p) => p.bounds(),
        }
    }

    /// Returns the intersection of the ROI bounds with the image. This is the
    /// rectangle that ImageProcessor.setRoi(Rectangle) leaves in roiX/roiY/
    /// roiWidth/roiHeight (ImageProcessor.java lines 855-877).
    pub fn clipped_bounds(
        &self,
        img_width: u32,
        img_height: u32,
    ) -> Result<(u32, u32, u32, u32), CoreError> {
        let (bx, by, bw, bh) = self.bounds();
        let x0 = bx.max(0) as u32;
        let y0 = by.max(0) as u32;
        let x1 = bx.saturating_add(bw).clamp(0, img_width as i32) as u32;
        let y1 = by.saturating_add(bh).clamp(0, img_height as i32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return Err(CoreError::EmptySelection);
        }
        Ok((x0, y0, x1 - x0, y1 - y0))
    }

    /// Returns `None` for rectangular ROIs, whose processor has no mask, and
    /// for line ROIs (straight, segmented and freehand), which
    /// `ImagePlus.setRoi` turns into `resetRoi` (ImagePlus.java 2078-2083).
    /// Those cases return `None` even when the bounds lie outside the image;
    /// only area masks can fail with `EmptySelection`.
    pub fn raster_mask(
        &self,
        img_width: u32,
        img_height: u32,
    ) -> Result<Option<RoiMask>, CoreError> {
        let (bx, by, bw, bh) = self.bounds();
        let local = match self {
            Self::Rect(_) | Self::Line(_) | Self::Polyline(_) | Self::Point(_) | Self::Angle(_) => return Ok(None),
            Self::Oval(_) => oval_mask(bw, bh),
            Self::Shape(s) => s.mask(),
            Self::Polygon(p) => polygon_mask(&p.xpoints, &p.ypoints, bw, bh),
        };
        let (ox, oy, mw, mh) = self.clipped_bounds(img_width, img_height)?;

        let mut pixels = vec![false; (mw * mh) as usize];
        for ly in 0..bh {
            let gy = by + ly;
            if gy < oy as i32 || gy >= (oy + mh) as i32 {
                continue;
            }
            for lx in 0..bw {
                let gx = bx + lx;
                if gx < ox as i32 || gx >= (ox + mw) as i32 {
                    continue;
                }
                if local[(ly * bw + lx) as usize] {
                    pixels[(((gy - oy as i32) as u32) * mw + (gx - ox as i32) as u32) as usize] =
                        true;
                }
            }
        }
        Ok(Some(RoiMask {
            x: ox,
            y: oy,
            width: mw,
            height: mh,
            pixels,
        }))
    }

    /// Moves the ROI so that its bounding box top-left is at (new_x, new_y)
    /// (Roi.java lines 262-277).
    pub fn set_location(&mut self, new_x: i32, new_y: i32) {
        let (old_x, old_y, _, _) = self.bounds();
        match self {
            Self::Point(p) => {
                for (x, y) in &mut p.points {
                    *x += new_x - old_x;
                    *y += new_y - old_y;
                }
            }
            Self::Angle(a) => {
                for (x, y) in &mut a.points {
                    *x += new_x - old_x;
                    *y += new_y - old_y;
                }
            }
            Self::Rect(r) | Self::Oval(r) => {
                r.x = new_x;
                r.y = new_y;
            }
            Self::Shape(s) => {
                for p in &mut s.contours {
                    for x in &mut p.xpoints { *x += new_x-old_x; }
                    for y in &mut p.ypoints { *y += new_y-old_y; }
                }
            }
            Self::Polygon(p) => {
                let (bx, by, _, _) = p.bounds();
                let dx = new_x - bx;
                let dy = new_y - by;
                for x in &mut p.xpoints {
                    *x += dx;
                }
                for y in &mut p.ypoints {
                    *y += dy;
                }
            }
            Self::Line(l) => {
                let (bx, by, _, _) = l.bounds();
                let dx = new_x - bx;
                let dy = new_y - by;
                l.x1 += dx;
                l.y1 += dy;
                l.x2 += dx;
                l.y2 += dy;
            }
            Self::Polyline(p) => {
                let (bx, by, _, _) = p.bounds();
                let dx = new_x - bx;
                let dy = new_y - by;
                for point in p.points.iter_mut() {
                    point.0 += dx;
                    point.1 += dy;
                }
            }
        }
    }

    /// Evaluates `ImagePlus.isSmaller(Roi r)` (ImagePlus.java lines 2285-2290).
    /// If the ROI has a mask, returns true if the mask foreground area is <= image area.
    /// If the ROI has no mask (Rect, Line), returns false.
    pub fn is_smaller(&self, img_width: u32, img_height: u32) -> bool {
        let (_, _, bw, bh) = self.bounds();
        let mask = match self {
            Self::Rect(_) | Self::Line(_) | Self::Polyline(_) | Self::Point(_) | Self::Angle(_) => return false,
            Self::Oval(_) => oval_mask(bw, bh),
            Self::Shape(s) => s.mask(),
            Self::Polygon(p) => polygon_mask(&p.xpoints, &p.ypoints, bw, bh),
        };
        let area = mask.into_iter().filter(|&b| b).count();
        area <= (img_width as usize) * (img_height as usize)
    }
}

/// OvalRoi.getMask() (original_imagej/ij/gui/OvalRoi.java lines 403-425).
fn oval_mask(width: i32, height: i32) -> Vec<bool> {
    let mut pixels = vec![false; (width * height) as usize];
    if width <= 0 || height <= 0 {
        return pixels;
    }
    let a = width as f64 / 2.0;
    let b = height as f64 / 2.0;
    let a2 = a * a;
    let b2 = b * b;
    let a = a - 0.5;
    let b = b - 0.5;
    for y in 0..height {
        for x in 0..width {
            let xx = x as f64 - a;
            let yy = y as f64 - b;
            if xx * xx / a2 + yy * yy / b2 <= 1.0 {
                pixels[(y * width + x) as usize] = true;
            }
        }
    }
    pixels
}

/// Port of ij.process.PolygonFiller.fillByteProcessorMask() for integer
/// polygon coordinates. Coordinates are relative to the polygon bounds.
fn polygon_mask(xpoints: &[i32], ypoints: &[i32], width: i32, height: i32) -> Vec<bool> {
    let mut pixels = vec![false; (width * height) as usize];
    let n = xpoints.len();
    if n < 3 || width <= 0 || height <= 0 {
        return pixels;
    }
    let (bx, by, _, _) = polygon_bounds(xpoints, ypoints);
    let xs: Vec<i32> = xpoints.iter().map(|&x| x - bx).collect();
    let ys: Vec<i32> = ypoints.iter().map(|&y| y - by).collect();

    let mut edges: Vec<Edge> = Vec::with_capacity(n);
    let mut y_min = i32::MAX;
    let mut y_max = i32::MIN;
    for i in 0..n {
        let iplus1 = if i == n - 1 { 0 } else { i + 1 };
        let mut y1 = ys[i];
        let mut y2 = ys[iplus1];
        let mut x1 = xs[i];
        let mut x2 = xs[iplus1];
        if y1 == y2 {
            continue;
        }
        if y1 > y2 {
            std::mem::swap(&mut y1, &mut y2);
            std::mem::swap(&mut x1, &mut x2);
        }
        let slope = (x2 - x1) as f64 / (y2 - y1) as f64;
        edges.push(Edge {
            x: x1 as f64 + 0.5 * slope + 1e-8,
            y1,
            y2,
            slope,
        });
        y_min = y_min.min(y1);
        y_max = y_max.max(y2);
    }

    let mut active: Vec<usize> = Vec::new();
    let y_start = y_min.max(0);
    if y_min != 0 {
        for (i, edge) in edges.iter_mut().enumerate() {
            if edge.y1 < y_start && edge.y2 >= y_start {
                edge.x += edge.slope * (y_start - edge.y1) as f64;
                active.push(i);
            }
        }
        sort_active_edges(&mut active, &edges);
    }

    for y in y_start..height.min(y_max + 1) {
        active.retain(|&i| !(y < edges[i].y1 || y >= edges[i].y2));
        for (edge_index, edge) in edges.iter().enumerate() {
            if y == edge.y1 {
                let mut index = 0;
                while index < active.len() && edge.x > edges[active[index]].x {
                    index += 1;
                }
                active.insert(index, edge_index);
            }
        }
        let offset = y * width;
        let mut i = 0;
        while i + 1 < active.len() {
            let mut x1 = (edges[active[i]].x + 0.5) as i32;
            let mut x2 = (edges[active[i + 1]].x + 0.5) as i32;
            x1 = x1.clamp(0, width);
            x2 = x2.clamp(0, width);
            for x in x1..x2 {
                pixels[(offset + x) as usize] = true;
            }
            i += 2;
        }
        for &index in &active {
            edges[index].x += edges[index].slope;
        }
        sort_active_edges(&mut active, &edges);
    }
    pixels
}

struct Edge {
    x: f64,
    y1: i32,
    y2: i32,
    slope: f64,
}

fn sort_active_edges(active: &mut [usize], edges: &[Edge]) {
    active.sort_by(|&a, &b| {
        edges[a]
            .x
            .partial_cmp(&edges[b].x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn default_display_range(plane: &PixelPlane) -> DisplayRange {
    match plane {
        PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } | PixelPlane::ColorRgb(_) => {
            DisplayRange {
                min: 0.0,
                max: 255.0,
            }
        }
        PixelPlane::Gray16(_) => DisplayRange {
            min: 0.0,
            max: 65535.0,
        },
        PixelPlane::Gray32(v) => {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for &val in v {
                let f = val as f64;
                if f < min {
                    min = f;
                }
                if f > max {
                    max = f;
                }
            }
            if !min.is_finite() || !max.is_finite() {
                DisplayRange { min: 0.0, max: 1.0 }
            } else {
                DisplayRange { min, max }
            }
        }
    }
}

/// Java's `(int)Math.round(double)`: `floor(value + 0.5)` narrowed through a
/// long, with NaN mapping to 0 like the JVM cast.
pub fn java_round_to_i32(value: f64) -> i32 {
    ((value + 0.5).floor() as i64) as i32
}

/// TypeConverter.convertShortToByte (TypeConverter.java 49-63) with scaling.
pub fn short_to_byte(pixel: u16, min: i32, scale: f64, max_value: u8) -> u8 {
    let mut value = i32::from(pixel).wrapping_sub(min);
    if value < 0 {
        value = 0;
    }
    let scaled = (f64::from(value) * scale + 0.5) as i32;
    if scaled > i32::from(max_value) {
        max_value
    } else {
        // Java casts to byte, which wraps negative results.
        scaled as u8
    }
}

/// TypeConverter.convertFloatToShort (TypeConverter.java 178-199) with
/// scaling. Java clamps before adding 0.5 and casting through a short, which
/// keeps 65535 representable as the unsigned value.
fn float_to_short(pixel: f32, min: f64, scale: f64) -> u16 {
    let mut value = (f64::from(pixel) - min) * scale;
    if value < 0.0 {
        value = 0.0;
    }
    if value > 65535.0 {
        value = 65535.0;
    }
    (value + 0.5) as u16
}

/// ShortProcessor.findMinAndMax (ShortProcessor.java 70-87) over a converted
/// 16-bit plane. ImageJ never stores NaN in a ShortProcessor, so the lazy
/// processor range is just the pixel minimum and maximum.
fn gray16_display_range(pixels: &[u16]) -> DisplayRange {
    let mut min = u16::MAX;
    let mut max = 0u16;
    for &value in pixels {
        if value < min {
            min = value;
        }
        if value > max {
            max = value;
        }
    }
    DisplayRange {
        min: f64::from(min),
        max: f64::from(max),
    }
}

pub(crate) fn float_processor_range(pixels: &[f32]) -> DisplayRange {
    // FloatProcessor.findMinAndMax skips leading NaNs, then compares every
    // remaining value (FloatProcessor.java 92-114).
    let first = pixels
        .iter()
        .copied()
        .find(|value| !value.is_nan())
        .unwrap_or(f32::NAN);
    let (mut min, mut max) = (first, first);
    for &value in pixels {
        if value < min {
            min = value;
        } else if value > max {
            max = value;
        }
    }
    DisplayRange {
        min: f64::from(min),
        max: f64::from(max),
    }
}

fn range_after_float_conversion(
    doc: &ImageDocument,
    source: &PixelPlane,
    converted: &PixelPlane,
    display_range: DisplayRange,
) -> DisplayRange {
    // ByteProcessor and ShortProcessor round display bounds to integers;
    // FloatProcessor stores them as floats and treats 0/0 as resetMinAndMax.
    let source_range = match source {
        PixelPlane::Gray8(_) | PixelPlane::Gray16(_) => DisplayRange {
            min: f64::from(java_round_to_i32(display_range.min)),
            max: f64::from(java_round_to_i32(display_range.max)),
        },
        _ => display_range,
    };
    let source_range = if let Some(cal) = &doc.density {
        let bound = |x| {
            let y = cal.evaluate(x);
            if cal.zero_clip && y < 0.0 { 0.0 } else { y }
        };
        DisplayRange { min: bound(source_range.min), max: bound(source_range.max) }
    } else {
        source_range
    };
    if source_range.min == 0.0 && source_range.max == 0.0 {
        let PixelPlane::Gray32(pixels) = converted else {
            unreachable!("32-bit conversion must yield Gray32")
        };
        float_processor_range(pixels)
    } else {
        DisplayRange {
            min: f64::from(source_range.min as f32),
            max: f64::from(source_range.max as f32),
        }
    }
}

/// FloatProcessor.create8BitImage (FloatProcessor.java 190-208).
pub fn float_to_byte(pixel: f32, min: f64, scale: f64) -> u8 {
    let mut value = f64::from(pixel) - min;
    if value < 0.0 {
        value = 0.0;
    }
    let scaled = (value * scale + 0.5) as i32;
    if scaled > 255 {
        255
    } else {
        scaled as u8
    }
}

/// TypeConverter.convertRGBToByte (TypeConverter.java 95-117) with
/// ColorProcessor's default equal weights (ColorProcessor.java 26).
pub(crate) fn rgb_to_byte(pixel: u32) -> u8 {
    let r = f64::from((pixel >> 16) & 0xff);
    let g = f64::from((pixel >> 8) & 0xff);
    let b = f64::from(pixel & 0xff);
    let weight = 1.0 / 3.0;
    (r * weight + g * weight + b * weight + 0.5) as u8
}

/// TypeConverter.convertRGBToFloat (TypeConverter.java 123-139) with
/// ColorProcessor's default equal weights (ColorProcessor.java 26).
pub(crate) fn rgb_to_float(pixel: u32) -> f32 {
    let r = f64::from((pixel >> 16) & 0xff);
    let g = f64::from((pixel >> 8) & 0xff);
    let b = f64::from(pixel & 0xff);
    let weight = 1.0 / 3.0;
    (r * weight + g * weight + b * weight) as f32
}

fn lut_rgb(lut: &Lut256, index: u8) -> u32 {
    let i = index as usize;
    (u32::from(lut.r[i]) << 16) | (u32::from(lut.g[i]) << 8) | u32::from(lut.b[i])
}

/// ByteProcessor.setMinAndMax (ByteProcessor.java 433-474): the display range
/// of an 8-bit image is baked into a copy of its LUT, indexed by pixel value.
/// `max < min` is ignored by Java and leaves the base LUT in place. Values are
/// opaque ARGB like every `ColorRgb` plane loaded from ImageJ.
pub fn byte_display_rgb_table(lut: &Lut256, min: f64, max: f64) -> [u32; 256] {
    let mut table = [0u32; 256];
    let rounded_min = java_round_to_i32(min);
    for (i, entry) in table.iter_mut().enumerate() {
        let index = if max < min {
            i
        } else if (i as f64) < min {
            0
        } else if (i as f64) > max {
            255
        } else {
            let offset = i as i32 - rounded_min;
            // Java's double-to-int cast saturates and maps NaN to 0, as Rust's does.
            ((256.0 * f64::from(offset) / (max - min)) as i32).clamp(0, 255) as usize
        };
        *entry = 0xff00_0000 | lut_rgb(lut, index as u8);
    }
    table
}

/// `ImageProcessor.convertToRGB` (TypeConverter.java 248-255): convert to the
/// displayed 8-bit image with scaling, then read it back through its color
/// model. 8-bit planes display through their LUT with the range baked in; a
/// stack's slices take that range from the current processor, which has
/// already rounded it (ImageStack.java 205-208, 330-331).
pub(crate) fn plane_to_displayed_rgb(
    plane: &PixelPlane,
    range: DisplayRange,
    stack: bool,
    display_lut: Option<&Lut256>,
) -> PixelPlane {
    let gray = |value: u8| 0xff00_0000 | u32::from(value) * 0x0001_0101;
    match plane {
        PixelPlane::Gray8(pixels) | PixelPlane::Color256 { pixels, .. } => {
            let default_lut = Lut256::default();
            let lut = match plane {
                PixelPlane::Color256 { lut, .. } => lut.as_ref(),
                _ => display_lut.unwrap_or(&default_lut),
            };
            let (min, max) = if stack {
                (
                    f64::from(java_round_to_i32(range.min)),
                    f64::from(java_round_to_i32(range.max)),
                )
            } else {
                (range.min, range.max)
            };
            let table = byte_display_rgb_table(lut, min, max);
            PixelPlane::ColorRgb(pixels.iter().map(|&px| table[usize::from(px)]).collect())
        }
        PixelPlane::Gray16(pixels) => {
            // convertShortToByte (TypeConverter.java 49-63); the resulting
            // ByteProcessor keeps ImageJ's default grayscale LUT.
            let min = java_round_to_i32(range.min);
            let max = java_round_to_i32(range.max);
            let scale = 256.0 / f64::from(max.wrapping_sub(min).wrapping_add(1));
            PixelPlane::ColorRgb(
                pixels
                    .iter()
                    .map(|&px| {
                        let byte = short_to_byte(px, min, scale, 255);
                        display_lut.map_or_else(|| gray(byte), |lut| 0xff00_0000 | lut_rgb(lut, byte))
                    })
                    .collect(),
            )
        }
        PixelPlane::Gray32(pixels) => {
            // FloatProcessor.create8BitImage (FloatProcessor.java 190-208).
            let min = f64::from(range.min as f32);
            let max = f64::from(range.max as f32);
            let scale = 255.0 / (max - min);
            PixelPlane::ColorRgb(
                pixels
                    .iter()
                    .map(|&px| {
                        let byte = float_to_byte(px, min, scale);
                        display_lut.map_or_else(|| gray(byte), |lut| 0xff00_0000 | lut_rgb(lut, byte))
                    })
                    .collect(),
            )
        }
        PixelPlane::ColorRgb(pixels) => PixelPlane::ColorRgb(pixels.clone()),
    }
}

/// ImageProcessor.isPseudoColorLut (ImageProcessor.java 351-386). The active
/// threshold case cannot occur because `Converter.java 55-56` resets it first.
pub fn is_pseudo_color_lut(lut: &Lut256) -> bool {
    let mut r2 = i32::from(lut.r[0]);
    let mut g2 = i32::from(lut.g[0]);
    let mut b2 = i32::from(lut.b[0]);
    let mut sum = 0.0;
    let mut sum2 = 0.0;
    for i in 0..256 {
        let r = i32::from(lut.r[i]);
        let g = i32::from(lut.g[i]);
        let b = i32::from(lut.b[i]);
        for (value, previous) in [(r, r2), (g, g2), (b, b2)] {
            let d = f64::from(value - previous);
            sum += d;
            sum2 += d * d;
        }
        r2 = r;
        g2 = g;
        b2 = b;
    }
    let mut std_dev = (768.0 * sum2 - sum * sum) / 768.0;
    if std_dev > 0.0 {
        std_dev = (std_dev / 767.0).sqrt();
    } else {
        std_dev = 0.0;
    }
    std_dev < 20.0 || std_dev as i32 == 67
}

/// The lower/upper levels of `ImageProcessor.minThreshold`/`maxThreshold`
/// (original_imagej/ij/process/ImageProcessor.java lines 31-33). Thresholding
/// never rewrites pixels; only this state (and the display LUT in ImageJ) is
/// updated by `setAutoThreshold`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThresholdLevels {
    pub lower: f64,
    pub upper: f64,
}

/// Returns ImageJ's unique window title for a duplicate
/// (`WindowManager.getUniqueName(String)`, original_imagej/ij/WindowManager.java
/// 357-385).
///
/// The extension is split off only when it is shorter than six characters,
/// a trailing `-N` is stripped when fewer than four characters remain and the
/// first digit is not `0`, then the first free `-1`..`-99` suffix is used.
pub fn default_duplicate_title(existing_titles: &[&str], source_title: &str) -> String {
    let mut name = source_title;
    let mut extension = "";
    // WindowManager.java 362-367.
    if let Some(last_dot) = name.rfind('.') {
        if name.len() - last_dot < 6 && last_dot != name.len() - 1 {
            extension = &name[last_dot..];
            name = &name[..last_dot];
        }
    }
    // WindowManager.java 369-373: only a short trailing -digit token is
    // replaced; a suffix starting with "0" is kept.
    if let Some(last_dash) = name.rfind('-') {
        let suffix = &name.as_bytes()[last_dash + 1..];
        if name.len() - last_dash < 4
            && last_dash < name.len() - 1
            && suffix[0].is_ascii_digit()
            && suffix[0] != b'0'
        {
            name = &name[..last_dash];
        }
    }
    // WindowManager.java 375-379.
    for i in 1..=99 {
        let candidate = format!("{name}-{i}{extension}");
        if !existing_titles.iter().any(|title| *title == candidate) {
            return candidate;
        }
    }
    source_title.to_string()
}

/// Data behind `Analyze > Plot Profile` (`ij.gui.ProfilePlot`). `x_inc` is
/// the distance between samples on the x axis and `units` is the pluralized
/// spatial unit from `Calibration.getUnits()` (ProfilePlot.java 66-68).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileData {
    pub x_inc: f64,
    pub units: String,
    pub values: Vec<f64>,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DensityCalibration {
    pub coefficients: Vec<f64>,
    pub unit: String,
    pub zero_clip: bool,
}

impl DensityCalibration {
    const DEFAULT_VALUE_UNIT: &'static str = "Gray Value";

    pub fn signed16() -> Self {
        Self {
            coefficients: vec![-32768.0, 1.0],
            unit: Self::DEFAULT_VALUE_UNIT.into(),
            zero_clip: false,
        }
    }

    pub fn valid(&self) -> bool {
        (self.coefficients.is_empty() || (2..=5).contains(&self.coefficients.len()))
            && self.coefficients.iter().all(|v| v.is_finite())
            && !self.unit.trim().is_empty() && !self.unit.contains(['\n','\r','\0'])
    }

    pub fn evaluate(&self, x: f64) -> f64 {
        self.coefficients.iter().rev().copied().reduce(|y,c| c + x*y).unwrap_or(x)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageDocument {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<DensityCalibration>,
    pub title: String,
    pub width: u32,
    pub height: u32,
    /// Pixel planes in stack order: `slices[n-1]` is the one-based stack index n.
    pub slices: Vec<PixelPlane>,
    /// Optional ImageJ slice labels in stack order.
    pub slice_labels: Vec<Option<String>>,
    /// `ImagePlus.getProp("Slice_Label")`, separate from a one-slice stack's
    /// label. Delete Slice sets it when collapsing a stack (StackEditor.java
    /// 63-66); Images to Stack reads this property, not the stack label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice_label_property: Option<String>,
    /// One-based dimensions matching ImagePlus.nChannels/nSlices/nFrames.
    pub n_channels: u32,
    pub n_slices: u32,
    pub n_frames: u32,
    /// One-based current stack index (ImagePlus.currentSlice).
    pub current_slice: u32,
    /// One-based (channel, slice, frame) (ImagePlus.position).
    pub position: [u32; 3],
    pub display_range: DisplayRange,
    #[serde(default)]
    pub byte_lut_unscaled: bool,
    /// ByteProcessor's LUT scaling arguments may differ from its rounded bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_lut_range: Option<DisplayRange>,
    /// Display LUT for grayscale planes. `None` is ImageJ's default ascending
    /// grayscale LUT; indexed-color planes carry their LUT in `PixelPlane`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_lut: Option<Lut256>,
    /// ImagePlus `CurrentLUT` label, independent of the palette bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_lut_name: Option<String>,
    /// ImagePlus `CompositeProjection` property. `None` is the unset empty
    /// property observed before `InvertAllLuts` first runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composite_projection: Option<CompositeProjection>,
    /// Per-channel LUT state when this is a CompositeImage. `None` means an
    /// ordinary ImagePlus, including ordinary non-composite hyperstacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composite_display: Option<CompositeDisplay>,
    pub calibration: Calibration,
    pub roi: Option<Roi>,
    /// Active threshold levels (`ImageProcessor.NO_THRESHOLD` is modelled as
    /// `None`). `set_auto_threshold` changes this state without touching
    /// pixels.
    pub threshold: Option<ThresholdLevels>,
    /// Undo snapshot of all pixel planes.
    pub snapshot: Option<Vec<PixelPlane>>,
    /// Dimensions of the planes in `snapshot`. A transform can change image
    /// dimensions, so restoring only its pixels would invalidate the document.
    #[serde(default)]
    pub snapshot_dimensions: Option<(u32, u32)>,
    /// Original processor range saved for TYPE_CONVERSION undo only.
    #[serde(default)]
    pub snapshot_display_range: Option<DisplayRange>,
    #[serde(default)]
    pub snapshot_byte_lut_unscaled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_density: Option<DensityCalibration>,
    /// Save protection immediately before this particular Enhance Contrast snapshot.
    #[serde(skip)]
    pub snapshot_contrast_unsaved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_lut: Option<DisplayLutSnapshot>,
}

impl ImageDocument {
    pub fn new(
        title: impl Into<String>,
        width: u32,
        height: u32,
        plane: PixelPlane,
    ) -> Result<Self, CoreError> {
        Self::new_stack(title, width, height, vec![plane])
    }

    /// Builds a stack from planes in stack order. A plain N-slice stack has
    /// `(C,Z,T) = (1,N,1)`, matching ImagePlus.verifyDimensions
    /// (original_imagej/ij/ImagePlus.java lines 1351-1364).
    pub fn new_stack(
        title: impl Into<String>,
        width: u32,
        height: u32,
        slices: Vec<PixelPlane>,
    ) -> Result<Self, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        if slices.is_empty() {
            return Err(CoreError::EmptyStack);
        }
        let expected = (width as usize).saturating_mul(height as usize);
        for plane in &slices {
            let actual = plane.len();
            if actual != expected {
                return Err(CoreError::BufferLengthMismatch {
                    width,
                    height,
                    expected,
                    actual,
                });
            }
        }
        let stack_size = slices.len() as u32;
        let slice_labels = vec![None; slices.len()];
        let (n_channels, n_slices, n_frames) = if stack_size == 1 {
            (1, 1, 1)
        } else {
            (1, stack_size, 1)
        };
        let display_range = default_display_range(&slices[0]);
        Ok(Self {
            title: title.into(),
            width,
            height,
            slices,
            slice_labels,
            slice_label_property: None,
            n_channels,
            n_slices,
            n_frames,
            current_slice: 1,
            position: [1, 1, 1],
            display_range,
            byte_lut_unscaled: false,
            byte_lut_range: None,
            display_lut: None,
            current_lut_name: None,
            composite_projection: None,
            composite_display: None,
            density: None,
            calibration: Calibration::default(),
            roi: None,
            threshold: None,
            snapshot: None,
            snapshot_dimensions: None,
            snapshot_display_range: None,
            snapshot_byte_lut_unscaled: None,
            snapshot_density: None,
            snapshot_contrast_unsaved: None,
            snapshot_lut: None,
        })
    }

    /// Builds a stack with explicit one-based C/Z/T dimensions. The product
    /// must equal the number of planes.
    pub fn new_hyperstack(
        title: impl Into<String>,
        width: u32,
        height: u32,
        slices: Vec<PixelPlane>,
        n_channels: u32,
        n_slices: u32,
        n_frames: u32,
    ) -> Result<Self, CoreError> {
        let mut doc = Self::new_stack(title, width, height, slices)?;
        let stack_size = doc.slices.len() as u32;
        if n_channels == 0
            || n_slices == 0
            || n_frames == 0
            || n_channels.saturating_mul(n_slices).saturating_mul(n_frames) != stack_size
        {
            return Err(CoreError::InvalidStackDimensions {
                channels: n_channels,
                slices: n_slices,
                frames: n_frames,
                stack_size: stack_size as usize,
            });
        }
        doc.set_dimensions(n_channels, n_slices, n_frames)?;
        Ok(doc)
    }

    pub fn new_ramp_8bit(
        title: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Result<Self, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        let mut pixels = vec![0u8; (width * height) as usize];
        for x in 0..width {
            let val = if width <= 1 {
                0u8
            } else {
                ((x as f64 * 256.0 / width as f64).min(255.0)) as u8
            };
            for y in 0..height {
                pixels[(y * width + x) as usize] = val;
            }
        }
        Self::new(title, width, height, PixelPlane::Gray8(pixels))
    }

    pub fn new_ramp_16bit(
        title: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Result<Self, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        // NewImage.java line 286: (short)(((i*65536.0)/width)+0.5)
        let mut ramp = Vec::with_capacity(width as usize);
        for x in 0..width {
            ramp.push((((x as f64 * 65536.0) / width as f64) + 0.5) as u16);
        }
        let mut pixels = vec![0u16; (width * height) as usize];
        for y in 0..height {
            for x in 0..width {
                pixels[(y * width + x) as usize] = ramp[x as usize];
            }
        }
        Self::new(title, width, height, PixelPlane::Gray16(pixels))
    }

    pub fn new_ramp_32bit(
        title: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Result<Self, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        // NewImage.java line 334: (float)((i*1.0)/width)
        let mut ramp = Vec::with_capacity(width as usize);
        for x in 0..width {
            ramp.push((x as f64 / width as f64) as f32);
        }
        let mut pixels = vec![0f32; (width * height) as usize];
        for y in 0..height {
            for x in 0..width {
                pixels[(y * width + x) as usize] = ramp[x as usize];
            }
        }
        let mut doc = Self::new(title, width, height, PixelPlane::Gray32(pixels))?;
        // NewImage.java line 354: default display range of a new float image
        doc.display_range = DisplayRange { min: 0.0, max: 1.0 };
        Ok(doc)
    }

    pub fn stack_size(&self) -> usize {
        self.slices.len().max(1)
    }

    /// The processor for the current stack index.
    pub fn plane(&self) -> &PixelPlane {
        &self.slices[self.current_slice_index()]
    }

    pub fn plane_mut(&mut self) -> &mut PixelPlane {
        let index = self.current_slice_index();
        &mut self.slices[index]
    }

    fn current_slice_index(&self) -> usize {
        let size = self.slices.len().max(1) as u32;
        (self.current_slice.clamp(1, size) - 1) as usize
    }

    /// `Analyzer.getFileName` (Analyzer.java 811-841): the image title, plus
    /// the current slice label or number for stacks. This is the text
    /// `Analyzer.saveResults` writes into the Label column when Display label
    /// is on (Analyzer.java 554-555).
    pub fn results_label(&self) -> String {
        self.results_label_with_roi(None)
    }

    pub fn results_label_with_roi(&self, roi_name: Option<&str>) -> String {
        let mut label = self.title.clone();
        if let Some(name) = roi_name.filter(|name| !name.contains('.')) {
            label.push(':');
            if name.encode_utf16().count() > 30 {
                label.push_str(&String::from_utf16_lossy(&name.encode_utf16().take(27).collect::<Vec<_>>()));
                label.push_str("...");
            } else {
                label.push_str(name);
            }
        }
        if self.stack_size() > 1 {
            let slice = self.current_slice.clamp(1, self.stack_size() as u32);
            let slice_label = stack_convert::short_slice_label(
                self.slice_labels.get(slice as usize - 1).and_then(Option::as_deref),
            )
            .filter(|label| !label.is_empty());
            let colon = if label.is_empty() { "" } else { ":" };
            match slice_label {
                Some(slice_label) => label.push_str(&format!("{colon}{slice_label}")),
                None => label.push_str(&format!("{colon}{slice}")),
            }
        }
        label
    }

    pub fn get_n_channels(&self) -> u32 {
        self.n_channels
    }

    pub fn get_n_slices(&self) -> u32 {
        self.n_slices
    }

    pub fn get_n_frames(&self) -> u32 {
        self.n_frames
    }

    /// Returns `[width, height, channels, slices, frames]` like
    /// ImagePlus.getDimensions.
    pub fn get_dimensions(&self) -> [u32; 5] {
        [
            self.width,
            self.height,
            self.n_channels,
            self.n_slices,
            self.n_frames,
        ]
    }

    pub fn get_slice_number(&self) -> u32 {
        self.current_slice
    }

    pub fn get_channel(&self) -> u32 {
        self.position[0]
    }

    pub fn get_slice(&self) -> u32 {
        self.position[1]
    }

    pub fn get_frame(&self) -> u32 {
        self.position[2]
    }

    pub fn get_position(&self) -> (u32, u32, u32) {
        (self.position[0], self.position[1], self.position[2])
    }

    /// ImagePlus.getNDimensions (original_imagej/ij/ImagePlus.java 1301-1309):
    /// starts at 2 and adds one for every C/Z/T dimension greater than 1.
    pub fn get_n_dimensions(&self) -> u32 {
        2 + u32::from(self.n_channels > 1)
            + u32::from(self.n_slices > 1)
            + u32::from(self.n_frames > 1)
    }

    /// ImagePlus.isHyperStack: more than three dimensions (ImagePlus.java
    /// 1294-1297).
    pub fn is_hyperstack(&self) -> bool {
        self.get_n_dimensions() > 3
    }

    /// ImagePlus.verifyDimensions (original_imagej/ij/ImagePlus.java
    /// 1349-1364). Dimensions are cached, so ImageJ re-derives them from the
    /// stack size before reading or positioning.
    fn verify_dimensions(&mut self) {
        let stack_size = self.slices.len().max(1) as u32;
        if self.n_slices == 1 {
            if self.n_channels > 1 && self.n_frames == 1 {
                self.n_channels = stack_size;
            } else if self.n_frames > 1 && self.n_channels == 1 {
                self.n_frames = stack_size;
            }
        }
        if self
            .n_channels
            .saturating_mul(self.n_slices)
            .saturating_mul(self.n_frames)
            != stack_size
        {
            self.n_slices = stack_size;
            self.n_channels = 1;
            self.n_frames = 1;
        }
    }

    /// ImagePlus.setDimensions (original_imagej/ij/ImagePlus.java 1262-1288).
    ///
    /// When `channels*slices*frames` does not match the stack size, ImageJ
    /// silently falls back to a plain Z-stack `(1, stackSize, 1)` rather than
    /// raising. Without a StackWindow the `updateWin` branch never runs, so
    /// neither `currentSlice` nor `position` is touched; both may therefore be
    /// stale after a shape change, exactly as in headless ImageJ.
    pub fn set_dimensions(
        &mut self,
        channels: u32,
        slices: u32,
        frames: u32,
    ) -> Result<(), CoreError> {
        let stack_size = self.slices.len().max(1) as u32;
        if channels.saturating_mul(slices).saturating_mul(frames) != stack_size {
            self.n_channels = 1;
            self.n_slices = stack_size;
            self.n_frames = 1;
        } else {
            self.n_channels = channels;
            self.n_slices = slices;
            self.n_frames = frames;
        }
        Ok(())
    }

    /// ImagePlus.getStackIndex (original_imagej/ij/ImagePlus.java lines
    /// 1916-1924): channel varies fastest, then Z, then T.
    pub fn get_stack_index(&self, channel: i32, slice: i32, frame: i32) -> u32 {
        let c = channel.clamp(1, self.n_channels as i32) as u32;
        let z = slice.clamp(1, self.n_slices as i32) as u32;
        let t = frame.clamp(1, self.n_frames as i32) as u32;
        (t - 1) * self.n_channels * self.n_slices + (z - 1) * self.n_channels + c
    }

    /// ImagePlus.convertIndexToPosition (original_imagej/ij/ImagePlus.java
    /// lines 1948-1957).
    pub fn convert_index_to_position(&self, n: i32) -> Result<[u32; 3], CoreError> {
        let stack_size = self.slices.len().max(1);
        if n < 1 || n as usize > stack_size {
            return Err(CoreError::StackIndexOutOfRange {
                index: n,
                stack_size,
            });
        }
        let n = n as u32;
        let channel = (n - 1) % self.n_channels + 1;
        let slice = ((n - 1) / self.n_channels) % self.n_slices + 1;
        let frame = ((n - 1) / (self.n_channels * self.n_slices)) % self.n_frames + 1;
        Ok([channel, slice, frame])
    }

    /// ImagePlus.setPosition (original_imagej/ij/ImagePlus.java lines
    /// 1850-1875): negatives become zero, zero keeps the current coordinate,
    /// and values above the dimension are clamped. Like ImageJ, changing the
    /// displayed stack index discards the processor snapshot used by Undo.
    /// CompositeImage.setDisplayRange writes both the current processor range
    /// and the current channel LUT range (CompositeImage.java 678-686).
    pub fn set_display_range(&mut self, range: DisplayRange) {
        // All grayscale processors discard the threshold in setMinAndMax.
        self.threshold = None;
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;
        let composite_mode = self
            .composite_display
            .as_ref()
            .map(|composite| composite.mode);
        let reset_range = if range.min == 0.0 && range.max == 0.0 {
            match (composite_mode, self.plane()) {
                (Some(_), PixelPlane::Gray16(pixels)) => Some(gray16_display_range(pixels)),
                (Some(_), PixelPlane::Gray32(pixels)) => Some(float_processor_range(pixels)),
                (Some(CompositeDisplayMode::Composite), PixelPlane::Gray8(_)) => {
                    Some(DisplayRange { min: 0.0, max: 0.0 })
                }
                (Some(CompositeDisplayMode::Composite), _) => Some(self.display_range),
                _ => None,
            }
        } else {
            None
        };
        let processor_range = if composite_mode == Some(CompositeDisplayMode::Composite) {
            reset_range
        } else {
            None
        };
        self.display_range = reset_range.unwrap_or(range);
        let current = self.get_channel();
        if let Some(composite) = &mut self.composite_display {
            let channel = current.min(composite.channels.len() as u32).max(1);
            if let Some(channel) = composite.channels.get_mut((channel - 1) as usize) {
                channel.display_range = range;
                channel.processor_range = processor_range;
                channel.byte_lut_range = None;
            }
        }
    }

    pub fn reset_threshold(&mut self) {
        self.threshold = None;
        // ImageProcessor.resetThreshold (777-786) restores baseCM, not
        // the contrast-adjusted byte LUT, while retaining getMin/getMax.
        if matches!(self.plane(), PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }) {
            self.byte_lut_unscaled = true;
            self.byte_lut_range = None;
        }
    }

    pub fn rendering_display_range(&self) -> DisplayRange {
        if (self.byte_lut_unscaled || self.threshold.is_some())
            && matches!(
                self.plane(),
                PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }
            )
        {
            DisplayRange {
                min: 0.0,
                max: 255.0,
            }
        } else if matches!(self.plane(), PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }) {
            self.byte_lut_range.unwrap_or(self.display_range)
        } else {
            self.display_range
        }
    }

    fn first_stack_processor_range(&self) -> DisplayRange {
        match self.slices.first() {
            Some(PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }) => DisplayRange {
                min: 0.0,
                max: 255.0,
            },
            Some(PixelPlane::Gray16(pixels)) => gray16_display_range(pixels),
            Some(PixelPlane::Gray32(pixels)) => float_processor_range(pixels),
            Some(PixelPlane::ColorRgb(_)) | None => self.display_range,
        }
    }

    fn clear_composite_processor_ranges(&mut self) {
        if let Some(composite) = &mut self.composite_display {
            for channel in &mut composite.channels {
                channel.processor_range = None;
                channel.byte_lut_range = None;
            }
        }
    }

    fn remember_current_composite_processor_range(&mut self) {
        let display_range = self.display_range;
        let channel_index = (self.get_channel() - 1) as usize;
        let byte = matches!(self.plane(), PixelPlane::Gray8(_) | PixelPlane::Color256 { .. });
        if let Some(composite) = &mut self.composite_display {
            if composite.mode == CompositeDisplayMode::Composite {
                if let Some(channel) = composite.channels.get_mut(channel_index) {
                    if channel.display_range.min == 0.0 && channel.display_range.max == 0.0 {
                        channel.processor_range = Some(display_range);
                    } else if byte && channel.byte_lut_range.is_none() {
                        let rounded = CompositeChannelDisplay::rounded_byte_range(channel.display_range);
                        channel.byte_lut_range = (rounded != channel.display_range).then_some(rounded);
                    }
                }
            }
        }
    }

    fn sync_composite_display_range(&mut self, channel_changed: bool, plane_changed: bool) {
        let channel_index = (self.get_channel() - 1) as usize;
        let Some((mode, display_range, cached_range)) =
            self.composite_display.as_mut().and_then(|composite| {
                composite.channels.get_mut(channel_index).map(|channel| {
                    channel.byte_lut_range = None;
                    (
                        composite.mode,
                        channel.display_range,
                        channel.processor_range,
                    )
                })
            })
        else {
            return;
        };
        // ImagePlus.setSlice installs a LUT on each plane in Composite
        // mode. Color and Grayscale update on C changes only (2005-2009,
        // CompositeImage.java 226-238).
        if (plane_changed && mode == CompositeDisplayMode::Composite)
            || (channel_changed && (mode == CompositeDisplayMode::Color
                || display_range.min != 0.0 || display_range.max != 0.0))
        {
            self.threshold = None;
        }
        self.byte_lut_range = None;
        if display_range.min != 0.0 || display_range.max != 0.0 {
            self.display_range = display_range;
            self.byte_lut_unscaled = false;
        } else if mode == CompositeDisplayMode::Composite {
            let processor_range =
                cached_range.unwrap_or_else(|| self.first_stack_processor_range());
            self.display_range = processor_range;
            if cached_range.is_none() {
                if let Some(channel) = self
                    .composite_display
                    .as_mut()
                    .and_then(|composite| composite.channels.get_mut(channel_index))
                {
                    channel.processor_range = Some(processor_range);
                }
            }
        } else if mode == CompositeDisplayMode::Color && channel_changed {
            self.byte_lut_unscaled = matches!(
                self.plane(),
                PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }
            );
        }
    }

    pub fn set_position(&mut self, channel: i32, slice: i32, frame: i32) {
        self.verify_dimensions();
        let mut c = channel.max(0) as u32;
        let mut z = slice.max(0) as u32;
        let mut t = frame.max(0) as u32;
        if c == 0 {
            c = self.position[0];
        }
        if z == 0 {
            z = self.position[1];
        }
        if t == 0 {
            t = self.position[2];
        }
        c = c.min(self.n_channels);
        z = z.min(self.n_slices);
        t = t.min(self.n_frames);
        let index = self.get_stack_index(c as i32, z as i32, t as i32);
        let changed = index != self.current_slice;
        let channel_changed = c != self.get_channel();
        self.remember_current_composite_processor_range();
        self.current_slice = index;
        self.position = [c, z, t];
        if changed {
            // ImagePlus.setSlice swaps in different stack pixels and calls
            // ip.setSnapshotPixels(null) (ImagePlus.java 1997-1999).
            self.clear_snapshot();
        }
        self.sync_composite_display_range(channel_changed, changed);
    }

    /// ImagePlus.setPosition(int n) (original_imagej/ij/ImagePlus.java lines
    /// 1942-1946): converts a one-based stack index to C/Z/T and applies it.
    pub fn set_position_from_index(&mut self, n: i32) -> Result<(), CoreError> {
        self.verify_dimensions();
        let [c, z, t] = self.convert_index_to_position(n)?;
        self.set_position(c as i32, z as i32, t as i32);
        Ok(())
    }

    /// ImagePlus.setSlice (original_imagej/ij/ImagePlus.java lines
    /// 1966-2024): only a stack shaped like a single dimension updates the
    /// hyperstack position (setCurrentSlice, ImagePlus.java 1823-1829). An
    /// out-of-range index does nothing in ImageJ; callers that model the macro
    /// function should use [`Self::set_slice_macro`] for the error check.
    pub fn set_slice(&mut self, index: i32) -> Result<(), CoreError> {
        let stack_size = self.slices.len().max(1);
        if index < 1 || index as usize > stack_size {
            return Ok(());
        }
        if self.current_slice as i32 == index {
            return Ok(());
        }
        self.remember_current_composite_processor_range();
        let previous_channel = self.get_channel();
        self.set_current_slice(index as u32);
        self.sync_composite_display_range(previous_channel != self.get_channel(), true);
        // ImagePlus.setSlice calls ip.setSnapshotPixels(null) when it switches
        // processors, so Undo no longer has a snapshot (ImagePlus.java
        // 1997-1999).
        self.clear_snapshot();
        Ok(())
    }

    fn set_current_slice(&mut self, slice: u32) {
        self.current_slice = slice;
        let stack_size = self.slices.len().max(1) as u32;
        if self.n_channels == stack_size {
            self.position = [slice, 1, 1];
        }
        if self.n_slices == stack_size {
            self.position = [1, slice, 1];
        }
        if self.n_frames == stack_size {
            self.position = [1, 1, slice];
        }
    }

    /// Port of the macro function `setSlice` (original_imagej/ij/macro/
    /// Functions.java lines 3544-3560). Unlike ImagePlus.setSlice, a macro
    /// `setSlice(n)` on a hyperstack calls `setPosition(n)`, converting the
    /// stack index to C/Z/T. The macro also rejects out-of-range indices.
    pub fn set_slice_macro(&mut self, index: i32) -> Result<(), CoreError> {
        let n_slices = self.slices.len().max(1);
        if index == 1 && n_slices == 1 {
            return Ok(());
        }
        if index < 1 || index as usize > n_slices {
            return Err(CoreError::StackIndexOutOfRange {
                index,
                stack_size: n_slices,
            });
        }
        if self.is_hyperstack() {
            self.set_position_from_index(index)?;
        } else {
            self.set_slice(index)?;
        }
        Ok(())
    }

    /// Port of `IJ.makeRectangle` plus `ImagePlus.setRoi` (original_imagej
    /// lines IJ.java 1298-1308 and ImagePlus.java 2048-2084). A width <= 0 or
    /// a negative height deletes the current selection and records nothing;
    /// a zero height is legal and `Roi` clamps it to one pixel (Roi.java 151-152).
    pub fn set_rect_roi(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), CoreError> {
        if width <= 0 || height < 0 {
            self.roi = None;
            return Ok(());
        }
        self.roi = Some(Roi::Rect(RectRoi {
            x,
            y,
            width,
            height: height.max(1),
        }));
        Ok(())
    }

    /// Port of `IJ.makeOval` plus `ImagePlus.setRoi` (IJ.java 1320-1335).
    /// Degenerate sizes delete the current selection; a zero height becomes one.
    pub fn set_oval_roi(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), CoreError> {
        if width <= 0 || height < 0 {
            self.roi = None;
            return Ok(());
        }
        self.roi = Some(Roi::Oval(RectRoi {
            x,
            y,
            width,
            height: height.max(1),
        }));
        Ok(())
    }

    pub fn set_polygon_roi(&mut self, points: &[(i32, i32)]) -> Result<(), CoreError> {
        if points.len() < 3 {
            return Err(CoreError::InvalidPolygon);
        }
        let xpoints: Vec<i32> = points.iter().map(|p| p.0).collect();
        let ypoints: Vec<i32> = points.iter().map(|p| p.1).collect();
        let (_, _, width, height) = polygon_bounds(&xpoints, &ypoints);
        if width == 0 && height == 0 {
            self.roi = None;
            return Ok(());
        }
        self.roi = Some(Roi::Polygon(PolygonRoi::new(points)?));
        Ok(())
    }

    pub fn set_line_roi(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        self.roi = Some(Roi::Line(LineRoi { x1, y1, x2, y2 }));
    }

    /// Sets a segmented-line (or freehand-line) selection. `finishPolygon`
    /// deletes open lines with fewer than two vertices
    /// (PolygonRoi.java 591-593).
    pub fn set_polyline_roi(
        &mut self,
        points: &[(i32, i32)],
        freehand: bool,
    ) -> Result<(), CoreError> {
        if points.len() < 2 {
            return Err(CoreError::InvalidPolygon);
        }
        self.roi = Some(Roi::Polyline(PolylineRoi {
            points: points.to_vec(),
            freehand,
        }));
        Ok(())
    }

    /// The irregular ROI mask, or `None` for the whole image, rectangular
    /// ROIs (Roi.getMask returns null for rectangles) and line ROIs (a line
    /// resets the processor ROI instead of installing a mask, ImagePlus.java
    /// 2080-2083).
    pub fn roi_mask(&self) -> Result<Option<RoiMask>, CoreError> {
        match &self.roi {
            Some(roi) => roi.raster_mask(self.width, self.height),
            None => Ok(None),
        }
    }

    pub fn clear_roi(&mut self) {
        self.roi = None;
    }

    /// `Edit > Selection > Select All`: sets a rectangular selection covering the whole image
    /// (Selection.java lines 40-44, ImagePlus.java line 2098).
    pub fn select_all(&mut self) -> Result<(), CoreError> {
        self.set_rect_roi(0, 0, self.width as i32, self.height as i32)
    }

    /// Restores a previously saved ROI according to ImagePlus.restoreRoi (ImagePlus.java 2261-2283).
    /// Returns true if the ROI was restored, false if it did not fit.
    pub fn restore_roi(&mut self, prev: &Roi) -> bool {
        let (rx, ry, rw, rh) = prev.bounds();
        let w = self.width as i32;
        let h = self.height as i32;
        let fits =
            rw <= w || rh <= h || (rx < w && ry < h) || prev.is_smaller(self.width, self.height);
        if !fits {
            return false;
        }
        let mut restored = prev.clone();
        if rx >= w || ry >= h || (rx + rw) < 0 || (ry + rh) < 0 {
            restored.set_location((w - rw) / 2, (h - rh) / 2);
        } else if rw == w && rh == h {
            restored.set_location(0, 0);
        }
        self.roi = Some(restored);
        true
    }

    /// Reinterpret indexed bytes using the shared palette as a processor LUT.
    pub fn restore_processor_lut(&mut self) {
        let PixelPlane::Color256 { lut, .. } = self.plane() else {
            return;
        };
        self.display_lut = Some((**lut).clone());
        for plane in &mut self.slices {
            if let PixelPlane::Color256 { pixels, .. } = plane {
                *plane = PixelPlane::Gray8(std::mem::take(pixels));
            }
        }
    }

    /// Crops every stack plane to the area selection's clipped bounds
    /// (Resizer.java 25-195, StackProcessor.java 137-152). A rectangular
    /// selection is cleared; oval and polygon selections move to (0, 0).
    pub fn crop(&mut self) -> Result<(), CoreError> {
        let roi = self
            .roi
            .clone()
            .ok_or(CoreError::InvalidOperation("Area selection required"))?;
        if !roi.is_area() {
            return Err(CoreError::InvalidOperation("Area selection required"));
        }
        let roi=roi.intersect_image(self.width,self.height)?;
        let (x, y, width, height) = roi
            .clipped_bounds(self.width, self.height)
            .map_err(|_| CoreError::InvalidOperation("Selection is outside image"))?;
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidOperation("Selection is outside image"));
        }
        let (bx, by, bw, bh) = roi.bounds();
        let clipped_shape = (i64::from(bx), i64::from(by), i64::from(bw), i64::from(bh))
            != (i64::from(x), i64::from(y), i64::from(width), i64::from(height));
        if !matches!(roi, Roi::Rect(_) | Roi::Shape(_)) && clipped_shape {
            // Resizer.java 51-60 turns this intersection into a ShapeRoi.
            return Err(CoreError::InvalidOperation(
                "Crop of clipped non-rectangular ROI requires ShapeRoi",
            ));
        }

        // Undo.setup(Undo.TRANSFORM, imp) runs before the resize and only for
        // single-slice images (Resizer.java 145-146). Whole-stack filters
        // clear ImageJ's undo state.
        if self.stack_size() == 1 {
            self.save_snapshot();
        } else {
            self.clear_snapshot();
        }

        let source_width = self.width;
        let source_slices = std::mem::take(&mut self.slices);
        self.slices = source_slices
            .iter()
            .map(|plane| crop_plane(plane, source_width, x, y, width, height))
            .collect();
        // Resizer replaces the stack, resetting ByteProcessor to GRAY8
        // (ImagePlus.setProcessor2, ImagePlus.java 793-806).
        self.restore_processor_lut();
        self.byte_lut_range = None;
        self.width = width;
        self.height = height;

        self.roi = match roi {
            Roi::Rect(_) => None,
            Roi::Oval(r) => Some(Roi::Oval(RectRoi {
                x: 0,
                y: 0,
                width: r.width,
                height: r.height,
            })),
            // roi.setLocation(0, 0) moves the polygon points relative to the
            // crop origin (Resizer.java 181-183).
            Roi::Shape(_) => { let mut moved=roi; moved.set_location(0,0); Some(moved) },
            Roi::Polygon(p) => Some(Roi::Polygon(PolygonRoi {
                xpoints: p.xpoints.iter().map(|px| px - x as i32).collect(),
                ypoints: p.ypoints.iter().map(|py| py - y as i32).collect(),
            })),
            Roi::Line(_) | Roi::Polyline(_) | Roi::Point(_) | Roi::Angle(_) => {
                unreachable!("non-area ROIs are rejected above")
            }
        };
        Ok(())
    }

    /// Returns a copy of the image, current slice, or a stack range, matching
    /// `Duplicator.run(imp)` / `Duplicator.crop(imp)` / `Duplicator.run(imp,
    /// firstSlice, lastSlice)` (original_imagej/ij/plugin/Duplicator.java
    /// 230-401).
    ///
    /// An area selection is cropped to its clipped bounds; oval and polygon
    /// selections move to `(0, 0)` in the copy while a rectangle is cleared
    /// (Duplicator.java 121-123). A line selection is not an area, so it is
    /// ignored and the whole image is copied. With `duplicate_stack == false`
    /// only `current_slice` is copied; with `duplicate_stack == true` the
    /// requested range (or every slice) and its labels are copied.
    pub fn duplicate(
        &self,
        new_title: String,
        duplicate_stack: bool,
        slice_range: Option<(u32, u32)>,
    ) -> Result<ImageDocument, CoreError> {
        let stack_size = self.stack_size() as u32;
        let unscaled_byte_copy = self.byte_lut_unscaled
            && self.composite_display.is_none()
            && matches!(self.plane(), PixelPlane::Gray8(_) | PixelPlane::Color256 { .. });

        // Duplicator.cropRoi (Duplicator.java 675-693) intersects an
        // out-of-bounds selection with the image; a non-rectangular result
        // becomes a ShapeRoi that the Rust ROI model cannot represent.
        let mut crop_rect: Option<(u32, u32, u32, u32)> = None;
        let mut relocated_roi: Option<Roi> = None;
        if let Some(roi) = &self.roi {
            if roi.is_area() {
                let roi=&roi.intersect_image(self.width,self.height)?;
                let (x, y, width, height) = roi
                    .clipped_bounds(self.width, self.height)
                    .map_err(|_| CoreError::InvalidOperation("Selection is outside image"))?;
                if width == 0 || height == 0 {
                    return Err(CoreError::InvalidOperation("Selection is outside image"));
                }
                let (bx, by, bw, bh) = roi.bounds();
                let clipped = (i64::from(bx), i64::from(by), i64::from(bw), i64::from(bh))
                    != (
                        i64::from(x),
                        i64::from(y),
                        i64::from(width),
                        i64::from(height),
                    );
                if !matches!(roi, Roi::Rect(_) | Roi::Shape(_)) && clipped {
                    return Err(CoreError::InvalidOperation(
                        "Duplicate of clipped non-rectangular ROI requires ShapeRoi",
                    ));
                }
                crop_rect = Some((x, y, width, height));
                // Duplicator.java 121-123 calls roi.setLocation(0, 0) for
                // non-rectangular area selections.
                relocated_roi = match roi {
                    Roi::Rect(_) | Roi::Line(_) | Roi::Polyline(_) | Roi::Point(_) | Roi::Angle(_) => None,
                    Roi::Oval(r) => Some(Roi::Oval(RectRoi {
                        x: 0,
                        y: 0,
                        width: r.width,
                        height: r.height,
                    })),
                    Roi::Shape(_) => { let mut moved=roi.clone(); moved.set_location(0,0); Some(moved) },
                    Roi::Polygon(p) => Some(Roi::Polygon(PolygonRoi {
                        xpoints: p.xpoints.iter().map(|px| px - x as i32).collect(),
                        ypoints: p.ypoints.iter().map(|py| py - y as i32).collect(),
                    })),
                };
            }
        }
        let crop = |plane: &PixelPlane| match crop_rect {
            Some((x, y, width, height)) => {
                crop_plane(plane, self.width, x, y, width, height)
            }
            None => plane.clone(),
        };

        let (planes, labels, n_channels, n_slices, n_frames, current_slice) =
            if duplicate_stack && stack_size > 1 {
                // Duplicator.showDialog clamps the Range field to the stack
                // (Duplicator.java 530-558): first < 1 becomes 1, last past
                // the end becomes stackSize, and first > last falls back to
                // the whole stack.
                let (mut first, mut last) = slice_range.unwrap_or((1, stack_size));
                first = first.max(1);
                last = last.min(stack_size);
                if first > last {
                    first = 1;
                    last = stack_size;
                }
                let start = (first - 1) as usize;
                let end = last as usize;
                let planes = self.slices[start..end].iter().map(&crop).collect();
                let labels = (start..end)
                    .map(|index| self.slice_labels.get(index).cloned().unwrap_or(None))
                    .collect();
                let count = last - first + 1;
                if first == 1 && last == stack_size {
                    // Duplicator.java 284-290 copies the source C/Z/T shape
                    // and line 114 restores the source current slice.
                    (
                        planes,
                        labels,
                        self.n_channels,
                        self.n_slices,
                        self.n_frames,
                        self.current_slice.clamp(1, count),
                    )
                } else if self.n_frames == stack_size {
                    // Duplicator.java 384-387: a T-series keeps size in the
                    // frame dimension.
                    (planes, labels, 1, 1, count, 1)
                } else {
                    (planes, labels, 1, count, 1, 1)
                }
            } else if self.n_channels > 1
                && self
                    .composite_display
                    .as_ref()
                    .is_some_and(|composite| composite.mode == CompositeDisplayMode::Composite)
            {
                // Duplicator.crop delegates composite-mode images to
                // run(imp, 1, channels, z, z, t, t): the result keeps every
                // channel at the current Z/T position, not only the current
                // channel (Duplicator.java 297-301).
                let z = self.get_slice() as i32;
                let t = self.get_frame() as i32;
                let indices: Vec<usize> = (1..=self.n_channels)
                    .map(|c| self.get_stack_index(c as i32, z, t) as usize - 1)
                    .collect();
                (
                    indices.iter().map(|index| crop(&self.slices[*index])).collect(),
                    indices
                        .iter()
                        .map(|index| self.slice_labels.get(*index).cloned().unwrap_or(None))
                        .collect(),
                    self.n_channels,
                    1,
                    1,
                    self.get_channel(),
                )
            } else {
                // Duplicator.crop(imp) uses imp.getProcessor(), i.e. the
                // current stack slice, and stores no Slice_Label on the new
                // single-plane image (Duplicator.java 316-355).
                let index = self.current_slice_index();
                (
                    vec![crop(&self.slices[index])],
                    vec![None],
                    1,
                    1,
                    1,
                    1,
                )
            };
        let full_stack_duplicate = duplicate_stack
            && planes.len() == stack_size as usize
            && n_channels == self.n_channels
            && n_slices == self.n_slices
            && n_frames == self.n_frames;

        let (width, height) = match crop_rect {
            Some((_, _, width, height)) => (width, height),
            None => (self.width, self.height),
        };
        let mut doc = ImageDocument::new_hyperstack(
            new_title,
            width,
            height,
            planes,
            n_channels,
            n_slices,
            n_frames,
        )?;
        doc.slice_labels = labels;
        // ImagePlus.createImagePlus copies the calibration and the cropped
        // processors keep their min/max display range (ImagePlus.java
        // 2649-2654, ByteProcessor.java 136-143, ShortProcessor.java 183-188).
        doc.calibration = self.calibration.clone();
        doc.density = self.density.clone();
        doc.display_range = self.display_range;
        doc.byte_lut_unscaled = self.byte_lut_unscaled;
        if unscaled_byte_copy {
            doc.byte_lut_unscaled = false;
            if !duplicate_stack || stack_size == 1 {
                doc.display_range = DisplayRange {
                    min: 0.0,
                    max: 255.0,
                };
            }
        }
        doc.display_lut = self.display_lut.clone();
        doc.current_lut_name = self.current_lut_name.clone();
        doc.composite_projection = self.composite_projection;
        if let Some(composite) = &self.composite_display {
            if n_channels == self.n_channels && (n_channels > 1 || full_stack_duplicate) {
                let mut copied_composite = composite.clone();
                let inherited_processor_range = match self.plane() {
                    PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } => self.display_range,
                    PixelPlane::Gray16(_) | PixelPlane::Gray32(_)
                        if self.display_range.min == 0.0 && self.display_range.max == 0.0 =>
                    {
                        doc.first_stack_processor_range()
                    }
                    PixelPlane::Gray16(_) | PixelPlane::Gray32(_) => self.display_range,
                    PixelPlane::ColorRgb(_) => self.display_range,
                };
                doc.display_range = inherited_processor_range;
                doc.byte_lut_unscaled = matches!(
                    self.plane(),
                    PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }
                ) && (copied_composite.mode == CompositeDisplayMode::Color
                    || (copied_composite.mode == CompositeDisplayMode::Grayscale
                        && full_stack_duplicate));
                let processor_range = (copied_composite.mode == CompositeDisplayMode::Composite)
                    .then_some(inherited_processor_range);
                for channel in &mut copied_composite.channels {
                    channel.processor_range = processor_range;
                    channel.byte_lut_range = None;
                }
                if copied_composite.mode == CompositeDisplayMode::Grayscale && full_stack_duplicate
                {
                    doc.display_lut = None;
                }
                doc.composite_display = Some(copied_composite);
            } else if n_channels == 1 {
                let channel = self.get_channel().min(composite.channels.len() as u32).max(1);
                if let Some(channel) = composite.channels.get((channel - 1) as usize) {
                    doc.display_range = channel.display_range;
                    doc.display_lut = (composite.mode != CompositeDisplayMode::Grayscale)
                        .then(|| channel.lut.clone());
                }
            }
        }
        doc.roi = relocated_roi;
        doc.threshold = None;
        doc.set_position_from_index(current_slice as i32)?;
        Ok(doc)
    }

    /// Converts every plane to 8-bit grayscale, matching `Image > Type > 8-bit`
    /// with `doScaling = true` and `Prefs.calibrateConversions = false`.
    /// `Converter.java 38-39` sends single images to
    /// `ImageConverter.convertToGray8` (ImageConverter.java 24-55) and stacks
    /// to `StackConverter.convertToGray8` (StackConverter.java 26-122).
    pub fn convert_to_8bit(&mut self) {
        // Converter.java 55-56 resets the threshold before converting.
        self.threshold = None;
        if self.slices.len() > 1 {
            self.convert_stack_to_8bit();
            return;
        }
        // Undo.setup(Undo.TYPE_CONVERSION, imp) runs for single images only
        // (Converter.java 100-101).
        self.save_snapshot();
        let (converted, new_processor) = match self.slices[0].clone() {
            PixelPlane::Gray8(pixels) => {
                // ImageConverter.java 42-45: the default 8-bit LUT is
                // pseudo-color, so ImageJ only swaps in an identical grayscale
                // LUT and keeps the display range.
                (PixelPlane::Gray8(pixels), false)
            }
            PixelPlane::Gray16(pixels) => {
                // ShortProcessor.setMinAndMax rounds the display range
                // (ShortProcessor.java 272-273); convertShortToByte then
                // truncates the already integral bounds (TypeConverter.java 54).
                let min = java_round_to_i32(self.display_range.min);
                let max = java_round_to_i32(self.display_range.max);
                let scale = 256.0 / f64::from(max.wrapping_sub(min).wrapping_add(1));
                (
                    PixelPlane::Gray8(
                        pixels
                            .iter()
                            .map(|&px| short_to_byte(px, min, scale, 255))
                            .collect(),
                    ),
                    true,
                )
            }
            PixelPlane::Gray32(pixels) => {
                // FloatProcessor.setMinAndMax stores the bounds as float
                // (FloatProcessor.java 128-129).
                let min = f64::from(self.display_range.min as f32);
                let max = f64::from(self.display_range.max as f32);
                let scale = 255.0 / (max - min);
                (
                    PixelPlane::Gray8(
                        pixels
                            .iter()
                            .map(|&px| float_to_byte(px, min, scale))
                            .collect(),
                    ),
                    true,
                )
            }
            PixelPlane::ColorRgb(pixels) => (
                PixelPlane::Gray8(pixels.iter().map(|&px| rgb_to_byte(px)).collect()),
                true,
            ),
            PixelPlane::Color256 { pixels, lut } => {
                if is_pseudo_color_lut(&lut) {
                    // ImageConverter.java 42-45 keeps the indices and swaps in
                    // a grayscale LUT.
                    (PixelPlane::Gray8(pixels), false)
                } else {
                    // ImageConverter.java 46-49 builds a ColorProcessor from
                    // the LUT and converts with the equal-weight RGB formula.
                    (
                        PixelPlane::Gray8(
                            pixels
                                .iter()
                                .map(|&index| rgb_to_byte(lut_rgb(&lut, index)))
                                .collect(),
                        ),
                        true,
                    )
                }
            }
        };
        if self.plane().bit_depth() != 8 {
            self.density = None;
        }
        self.slices[0] = converted;
        if new_processor {
            self.clear_composite_processor_ranges();
            self.snapshot_byte_lut_unscaled = Some(self.byte_lut_unscaled);
            self.snapshot_lut = Some(DisplayLutSnapshot {
                display_lut: self.display_lut.clone(),
                byte_lut_range: self.byte_lut_range,
            });
            self.byte_lut_unscaled = false;
            self.byte_lut_range = None;
            self.snapshot_display_range = Some(self.display_range);
            // A new ByteProcessor starts with the default 0..255 range.
            self.display_range = DisplayRange {
                min: 0.0,
                max: 255.0,
            };
        }
    }

    fn convert_stack_to_8bit(&mut self) {
        // A whole-stack type conversion does not create an Undo buffer, and
        // ImageJ's Undo is a no-op afterwards (measured with the 1.54u oracle).
        self.clear_snapshot();

        let current = self.current_slice_index();
        if self.composite_display.is_none() && matches!(self.plane(), PixelPlane::Gray8(_)) {
            if let Some(lut) = self.display_lut.as_ref().filter(|lut| lut.is_color()) {
                // StackConverter.java 33-44 distinguishes display pseudocolor
                // from colors that must be converted into pixel intensities.
                if is_pseudo_color_lut(lut) {
                    let gray = Lut256::default();
                    self.display_lut = Some(if lut.is_inverted() { gray.inverted() } else { gray });
                    self.byte_lut_unscaled = true;
                } else {
                    let table = byte_display_rgb_table(
                        lut,
                        f64::from(java_round_to_i32(self.display_range.min)),
                        f64::from(java_round_to_i32(self.display_range.max)),
                    );
                    for plane in &mut self.slices {
                        if let PixelPlane::Gray8(pixels) = plane {
                            for pixel in pixels {
                                *pixel = rgb_to_byte(table[usize::from(*pixel)]);
                            }
                        }
                    }
                    self.display_lut = None;
                    self.display_range = DisplayRange { min: 0.0, max: 255.0 };
                    self.byte_lut_unscaled = false;
                }
                self.byte_lut_range = None;
                return;
            }
        }
        let color256 = matches!(self.slices[current], PixelPlane::Color256 { .. });
        if color256 && self.composite_display.is_none() {
            self.byte_lut_unscaled = false;
            self.byte_lut_range = None;
            // StackConverter.java 40-44 sends COLOR_256 stacks to
            // convertRGBToGray8 (93-122) only for non-composite stacks.
            for plane in &mut self.slices {
                if let PixelPlane::Color256 { pixels, lut } = plane {
                    let converted = pixels
                        .iter()
                        .map(|&index| rgb_to_byte(lut_rgb(lut, index)))
                        .collect();
                    *plane = PixelPlane::Gray8(converted);
                }
            }
            self.display_range = DisplayRange {
                min: 0.0,
                max: 255.0,
            };
            return;
        }

        // StackConverter.java 55-56 reads each composite channel's LUT range.
        let composite_ranges = self.composite_display.as_ref().map(|composite| {
            composite
                .channels
                .iter()
                .map(|channel| channel.display_range)
                .collect::<Vec<_>>()
        });

        let all_gray8 = self
            .slices
            .iter()
            .all(|plane| matches!(plane, PixelPlane::Gray8(_)));
        let preserves_unscaled_lut = self.byte_lut_unscaled
            && self.composite_display.is_none()
            && all_gray8
            && self
                .current_display_lut()
                .is_some_and(|lut| lut.is_color() && is_pseudo_color_lut(lut));
        if !preserves_unscaled_lut {
            self.byte_lut_unscaled = false;
            self.byte_lut_range = None;
        }
        if self.plane().bit_depth() != 8 {
            self.density = None;
        }
        self.slices = self
            .slices
            .iter()
            .enumerate()
            .map(|(plane_index, plane)| {
                let channel_range = composite_ranges
                    .as_ref()
                    .and_then(|ranges| {
                        ranges
                            .get(plane_index % self.n_channels.max(1) as usize)
                            .copied()
                    })
                    .unwrap_or(self.display_range);
                match plane {
                    // A ByteProcessor converts to itself (TypeConverter.java 35-36).
                    PixelPlane::Gray8(pixels) => PixelPlane::Gray8(pixels.clone()),
                    PixelPlane::Gray16(pixels) => {
                        let range = if composite_ranges.is_some()
                            && channel_range.min == 0.0
                            && channel_range.max == 0.0
                        {
                            gray16_display_range(pixels)
                        } else {
                            channel_range
                        };
                        let min = java_round_to_i32(range.min);
                        let max = java_round_to_i32(range.max);
                        let scale = 256.0 / f64::from(max.wrapping_sub(min).wrapping_add(1));
                        PixelPlane::Gray8(
                            pixels
                                .iter()
                                .map(|&px| short_to_byte(px, min, scale, 255))
                                .collect(),
                        )
                    }
                    PixelPlane::Gray32(pixels) => {
                        let range = if composite_ranges.is_some()
                            && channel_range.min == 0.0
                            && channel_range.max == 0.0
                        {
                            float_processor_range(pixels)
                        } else {
                            channel_range
                        };
                        let min = f64::from(range.min as f32);
                        let max = f64::from(range.max as f32);
                        let scale = 255.0 / (max - min);
                        PixelPlane::Gray8(
                            pixels
                                .iter()
                                .map(|&px| float_to_byte(px, min, scale))
                                .collect(),
                        )
                    }
                    PixelPlane::ColorRgb(pixels) => {
                        PixelPlane::Gray8(pixels.iter().map(|&px| rgb_to_byte(px)).collect())
                    }
                    PixelPlane::Color256 { pixels, .. } => PixelPlane::Gray8(pixels.clone()),
                }
            })
            .collect();
        self.clear_composite_processor_ranges();
        let converted_range = DisplayRange {
            min: 0.0,
            max: 255.0,
        };
        let channel_index = (self.get_channel() - 1) as usize;
        if let Some(composite) = &mut self.composite_display {
            for channel in &mut composite.channels {
                channel.display_range = converted_range;
            }
            composite.custom_luts = true;
            self.display_range = composite
                .channels
                .get(channel_index)
                .map(|channel| channel.display_range)
                .unwrap_or(converted_range);
        } else if !all_gray8 {
            // StackConverter.java 77-78 does not set a display range, so the
            // new ByteProcessors keep their default 0..255.
            self.display_range = converted_range;
        }
    }

    /// Converts every plane to 16-bit grayscale, matching `Image > Type >
    /// 16-bit` with `doScaling = true` and `Prefs.calibrateConversions = false`.
    /// Single images go through `ImageConverter.convertToGray16`
    /// (ImageConverter.java 58-77); stacks go through
    /// `StackConverter.convertToGray16` (StackConverter.java 144-180).
    ///
    /// `COLOR_256` images throw `IllegalArgumentException` in Java
    /// (ImageConverter.java 59-62), and stacks of any type other than GRAY8 or
    /// GRAY32 throw from the stack converter (StackConverter.java 145-148).
    pub fn convert_to_16bit(&mut self) -> Result<(), CoreError> {
        // Converter.java 55-56 resets the threshold before the type checks, and
        // the catch block (Converter.java 136-143) does not restore it.
        self.threshold = None;
        if self.slices.len() > 1 {
            return self.convert_stack_to_16bit();
        }
        if matches!(self.slices[0], PixelPlane::Color256 { .. }) {
            // ImageConverter.java 59-62 rejects COLOR_256 even for a
            // pseudo-color LUT. Converter.java 136-143 only aborts the macro.
            return Err(CoreError::InvalidOperation("Unsupported conversion"));
        }
        // Undo.setup(Undo.TYPE_CONVERSION, imp) runs for single images only
        // (Converter.java 100-101); a GRAY16 no-op also replaces the buffer.
        self.save_snapshot();
        let converted = match self.slices[0].clone() {
            // ImageConverter.java 59-60 returns without touching anything.
            PixelPlane::Gray16(_) => return Ok(()),
            // convertByteToShort (TypeConverter.java 149-160).
            PixelPlane::Gray8(pixels) => {
                PixelPlane::Gray16(pixels.into_iter().map(u16::from).collect())
            }
            PixelPlane::Gray32(pixels) => {
                // FloatProcessor.setMinAndMax stores the bounds as float
                // (FloatProcessor.java 123-133). Zero/zero resets them from
                // the pixels before TypeConverter reads the range.
                let range = if self.display_range.min == 0.0 && self.display_range.max == 0.0 {
                    float_processor_range(&pixels)
                } else {
                    self.display_range
                };
                let min = f64::from(range.min as f32);
                let max = f64::from(range.max as f32);
                let scale = if (max - min) == 0.0 {
                    1.0
                } else {
                    65535.0 / (max - min)
                };
                PixelPlane::Gray16(
                    pixels
                        .iter()
                        .map(|&px| float_to_short(px, min, scale))
                        .collect(),
                )
            }
            // convertToShort sends RGB through convertRGBToByte
            // (TypeConverter.java 149-160); the ByteProcessor levels become
            // u16 values unchanged.
            PixelPlane::ColorRgb(pixels) => PixelPlane::Gray16(
                pixels.iter().map(|&px| u16::from(rgb_to_byte(px))).collect(),
            ),
            PixelPlane::Color256 { .. } => unreachable!("COLOR_256 was rejected above"),
        };
        self.snapshot_byte_lut_unscaled = Some(self.byte_lut_unscaled);
        self.snapshot_lut = Some(DisplayLutSnapshot {
            display_lut: self.display_lut.clone(),
            byte_lut_range: self.byte_lut_range,
        });
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;
        if self.plane().bit_depth() != 16 {
            self.density = None;
        }
        self.slices[0] = converted;
        self.clear_composite_processor_ranges();
        // `imp.setProcessor` installs a fresh ShortProcessor whose range is
        // computed lazily from the new pixels (ShortProcessor.java 70-87), so
        // any custom display range is replaced by the data range.
        self.snapshot_display_range = Some(self.display_range);
        let PixelPlane::Gray16(pixels) = &self.slices[0] else {
            unreachable!("conversion always produces Gray16")
        };
        self.display_range = gray16_display_range(pixels);
        Ok(())
    }

    fn convert_stack_to_16bit(&mut self) -> Result<(), CoreError> {
        let current = self.current_slice_index();
        // StackConverter.java 145-148 only accepts GRAY8 and GRAY32; GRAY16 is
        // a silent no-op on line 146.
        match self.slices[current] {
            PixelPlane::Gray16(_) => return Ok(()),
            PixelPlane::Gray8(_) | PixelPlane::Gray32(_) => {}
            _ => return Err(CoreError::InvalidOperation("Unsupported conversion")),
        }
        // ImageJ stacks share one type, so a mixed Rust stack has no Java
        // equivalent; reject it rather than convert some planes silently.
        if self.slices.iter().any(|plane| {
            matches!(
                plane,
                PixelPlane::ColorRgb(_) | PixelPlane::Color256 { .. }
            )
        }) {
            return Err(CoreError::InvalidOperation("Unsupported conversion"));
        }
        // A whole-stack type conversion does not create an Undo buffer.
        self.clear_snapshot();
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;

        // StackConverter.java 167 only scales a GRAY32 stack; GRAY8 stacks
        // keep their 0..=255 values (convertByteToShort ignores the scale).
        let source_is_32 = matches!(self.slices[current], PixelPlane::Gray32(_));
        let range = if source_is_32 && self.display_range.min == 0.0 && self.display_range.max == 0.0 {
            let PixelPlane::Gray32(pixels) = &self.slices[current] else {
                unreachable!("source_is_32 requires a Gray32 plane")
            };
            float_processor_range(pixels)
        } else {
            self.display_range
        };
        let composite_ranges = if self.n_channels > 1 {
            self.composite_display.as_ref().map(|composite| {
                composite
                    .channels
                    .iter()
                    .map(|channel| channel.display_range)
                    .collect::<Vec<_>>()
            })
        } else {
            None
        };
        if self.plane().bit_depth() != 16 {
            self.density = None;
        }
        self.slices = self
            .slices
            .iter()
            .enumerate()
            .map(|(plane_index, plane)| {
                let channel_range = composite_ranges
                    .as_ref()
                    .and_then(|ranges| {
                        ranges
                            .get(plane_index % self.n_channels.max(1) as usize)
                            .copied()
                    })
                    .unwrap_or(range);
                let channel_range = if composite_ranges.is_some()
                    && source_is_32
                    && channel_range.min == 0.0
                    && channel_range.max == 0.0
                {
                    match plane {
                        PixelPlane::Gray32(pixels) => float_processor_range(pixels),
                        _ => channel_range,
                    }
                } else {
                    channel_range
                };
                let min = f64::from(channel_range.min as f32);
                let max = f64::from(channel_range.max as f32);
                let scale = if (max - min) == 0.0 {
                    1.0
                } else {
                    65535.0 / (max - min)
                };
                match plane {
                    // convertByteToShort keeps the 8-bit value (TypeConverter.java 149-160).
                    PixelPlane::Gray8(pixels) => {
                        PixelPlane::Gray16(pixels.iter().map(|&px| u16::from(px)).collect())
                    }
                    // convertToShort returns the ShortProcessor itself (TypeConverter.java 151).
                    PixelPlane::Gray16(pixels) => PixelPlane::Gray16(pixels.clone()),
                    // StackConverter.java 167-171 uses each channel LUT range
                    // for composite stacks and the current range for plain stacks.
                    PixelPlane::Gray32(pixels) => PixelPlane::Gray16(
                        pixels
                            .iter()
                            .map(|&px| float_to_short(px, min, scale))
                            .collect(),
                    ),
                    PixelPlane::ColorRgb(_) | PixelPlane::Color256 { .. } => {
                        unreachable!("color stacks were rejected above")
                    }
                }
            })
            .collect();
        self.clear_composite_processor_ranges();
        if source_is_32 {
            // StackConverter.java 178-179 resets the display range.
            let converted_range = DisplayRange {
                min: 0.0,
                max: 65535.0,
            };
            if let Some(composite) = &mut self.composite_display {
                for channel in &mut composite.channels {
                    channel.display_range = converted_range;
                }
            }
            self.display_range = converted_range;
        } else {
            // ImageStack.addSlice captures the first converted processor's range
            // (ImageStack.java 116-119); CompositeImage then restores nonzero LUT
            // ranges, while a 0/0 LUT leaves that processor range in place.
            let PixelPlane::Gray16(pixels) = &self.slices[0] else {
                unreachable!("conversion always produces Gray16")
            };
            self.display_range = gray16_display_range(pixels);
            if composite_ranges.is_some() {
                self.sync_composite_display_range(true, true);
            }
        }
        if composite_ranges.is_some() {
            if let Some(composite) = &mut self.composite_display {
                composite.custom_luts = true;
            }
        }
        Ok(())
    }

    /// Converts every plane to 32-bit float grayscale, matching `Image > Type >
    /// 32-bit` with `doScaling = true` and `Prefs.calibrateConversions = false`.
    /// Single images go through `ImageConverter.convertToGray32`
    /// (ImageConverter.java 171-190); stacks go through
    /// `StackConverter.convertToGray32` (StackConverter.java 181-223).
    ///
    /// `COLOR_256` images throw `IllegalArgumentException` in Java
    /// (ImageConverter.java 174-175, StackConverter.java 184-185).
    pub fn convert_to_32bit(&mut self) -> Result<(), CoreError> {
        // Converter.java 51-52 resets the threshold before the type checks, and
        // the catch block (Converter.java 132-140) does not restore it.
        self.threshold = None;
        if self.slices.len() > 1 {
            return self.convert_stack_to_32bit();
        }
        if matches!(self.slices[0], PixelPlane::Color256 { .. }) {
            // ImageConverter.java 174-175 rejects COLOR_256.
            return Err(CoreError::InvalidOperation("Unsupported conversion"));
        }
        // Undo.setup(Undo.TYPE_CONVERSION, imp) runs for single images only
        // (Converter.java 96-103); a GRAY32 no-op also replaces the buffer.
        self.save_snapshot();
        let converted = match self.slices[0].clone() {
            // ImageConverter.java 172-173 returns without touching anything.
            PixelPlane::Gray32(_) => return Ok(()),
            // convertByteToFloat (TypeConverter.java 211-225).
            PixelPlane::Gray8(pixels) => {
                PixelPlane::Gray32(pixels.into_iter().map(|px| self.density_value(px as f64) as f32).collect())
            }
            // convertShortToFloat (TypeConverter.java 231-245).
            PixelPlane::Gray16(pixels) => {
                PixelPlane::Gray32(pixels.into_iter().map(|px| self.density_value(px as f64) as f32).collect())
            }
            // convertRGBToFloat (TypeConverter.java 123-139).
            PixelPlane::ColorRgb(pixels) => {
                PixelPlane::Gray32(pixels.into_iter().map(rgb_to_float).collect())
            }
            PixelPlane::Color256 { .. } => unreachable!("COLOR_256 was rejected above"),
        };
        let converted_range =
            range_after_float_conversion(self, &self.slices[0], &converted, self.display_range);
        self.retain_value_unit();
        self.snapshot_byte_lut_unscaled = Some(self.byte_lut_unscaled);
        self.snapshot_lut = Some(DisplayLutSnapshot {
            display_lut: self.display_lut.clone(),
            byte_lut_range: self.byte_lut_range,
        });
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;
        self.slices[0] = converted;
        self.clear_composite_processor_ranges();
        // ImageConverter.java 188 restores the original display range via
        // IJ.setMinAndMax(imp, min, max).
        self.snapshot_display_range = Some(self.display_range);
        self.display_range = converted_range;
        Ok(())
    }

    fn convert_stack_to_32bit(&mut self) -> Result<(), CoreError> {
        let current = self.current_slice_index();
        // StackConverter.java 182-185 accepts GRAY8, GRAY16, and COLOR_RGB;
        // GRAY32 is a silent no-op on line 183.
        match self.slices[current] {
            PixelPlane::Gray32(_) => return Ok(()),
            PixelPlane::Gray8(_) | PixelPlane::Gray16(_) | PixelPlane::ColorRgb(_) => {}
            _ => return Err(CoreError::InvalidOperation("Unsupported conversion")),
        }
        // ImageJ stacks share one type, so a mixed Rust stack has no Java
        // equivalent; reject it rather than convert some planes silently.
        if self.slices.iter().any(|plane| {
            matches!(
                plane,
                PixelPlane::Color256 { .. }
            )
        }) {
            return Err(CoreError::InvalidOperation("Unsupported conversion"));
        }
        // A whole-stack type conversion does not create an Undo buffer.
        self.clear_snapshot();
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;

        let source_plane = self.slices[current].clone();
        self.slices = self
            .slices
            .iter()
            .map(|plane| match plane {
                PixelPlane::Gray8(pixels) => {
                    PixelPlane::Gray32(pixels.iter().map(|&px| self.density_value(px as f64) as f32).collect())
                }
                PixelPlane::Gray16(pixels) => {
                    PixelPlane::Gray32(pixels.iter().map(|&px| self.density_value(px as f64) as f32).collect())
                }
                PixelPlane::Gray32(pixels) => PixelPlane::Gray32(pixels.clone()),
                PixelPlane::ColorRgb(pixels) => {
                    PixelPlane::Gray32(pixels.iter().map(|&px| rgb_to_float(px)).collect())
                }
                PixelPlane::Color256 { .. } => {
                    unreachable!("color256 stacks were rejected above")
                }
            })
            .collect();
        self.clear_composite_processor_ranges();
        // ImageConverter.java 181 restores the source range via
        // IJ.setMinAndMax(imp, min, max), subject to processor rounding.
        self.display_range = range_after_float_conversion(
            self,
            &source_plane,
            &self.slices[current],
            self.display_range,
        );
        self.retain_value_unit();
        Ok(())
    }

    fn retain_value_unit(&mut self) {
        // ImagePlus.getFileInfo omits the default value unit without a function.
        self.density = self
            .density
            .take()
            .filter(|c| c.unit != DensityCalibration::DEFAULT_VALUE_UNIT);
        if let Some(cal) = &mut self.density {
            cal.coefficients.clear();
            cal.zero_clip = false;
        }
    }

    /// Converts every plane to RGB, matching `Image > Type > RGB Color` with
    /// `doScaling = true`. Single images go through
    /// `ImageConverter.convertToRGB` (ImageConverter.java 192-202); stacks go
    /// through `StackConverter.convertToRGB` (StackConverter.java 226-261).
    /// Both call `ImageProcessor.convertToRGB`, which renders the processor
    /// as its displayed 8-bit image (TypeConverter.java 248-255).
    ///
    /// Composite documents are rejected because ImageJ routes them through
    /// `RGBStackConverter` (StackConverter.java 229-231), which uses a
    /// different channel projection.
    pub fn convert_to_rgb(&mut self) -> Result<(), CoreError> {
        if self.composite_display.is_some() {
            return Err(CoreError::InvalidOperation(
                "RGB conversion is not supported for composite images",
            ));
        }

        let is_stack = self.slices.len() > 1;
        let mut range = if is_stack {
            self.display_range
        } else {
            self.rendering_display_range()
        };
        // Converter.java 55-56 resets the threshold before converting.
        self.threshold = None;
        if is_stack {
            // A whole-stack type conversion does not create an Undo buffer.
            self.clear_snapshot();
        } else {
            // Undo.setup(Undo.TYPE_CONVERSION, imp) runs for single images
            // only (Converter.java 100-101), even when the conversion is a
            // no-op.
            self.save_snapshot();
        }
        // ImageConverter.java 193-194 and ImageProcessor.convertToRGB leave
        // RGB planes alone.
        if self
            .slices
            .iter()
            .all(|plane| matches!(plane, PixelPlane::ColorRgb(_)))
        {
            self.byte_lut_unscaled = false;
            return Ok(());
        }

        if !is_stack {
            self.snapshot_byte_lut_unscaled = Some(self.byte_lut_unscaled);
            self.snapshot_lut = Some(DisplayLutSnapshot {
                display_lut: self.display_lut.clone(),
                byte_lut_range: self.byte_lut_range,
            });
        }
        self.byte_lut_unscaled = false;
        self.byte_lut_range = None;

        let current = self.current_slice_index();
        if let PixelPlane::Gray32(pixels) = &self.slices[current] {
            // FloatProcessor.setMinAndMax treats 0/0 as resetMinAndMax
            // (FloatProcessor.java 124-129); the stack reads the range from the
            // current slice's processor (ImageStack.java 205-208).
            if range.min == 0.0 && range.max == 0.0 {
                range = float_processor_range(pixels);
            }
        }
        let display_lut = self.display_lut.clone();
        for plane in &mut self.slices {
            *plane = plane_to_displayed_rgb(plane, range, is_stack, display_lut.as_ref());
        }
        if !is_stack {
            self.snapshot_display_range = Some(self.display_range);
        }
        self.density = None;
        // A ColorProcessor does not carry the source image's display LUT.
        self.display_lut = None;
        // A new ColorProcessor starts with the default 0..255 range.
        self.display_range = DisplayRange {
            min: 0.0,
            max: 255.0,
        };
        Ok(())
    }

    pub fn clear_snapshot(&mut self) {
        self.snapshot_contrast_unsaved = None;
        self.snapshot_density = None;
        self.snapshot = None;
        self.snapshot_dimensions = None;
        self.snapshot_display_range = None;
        self.snapshot_byte_lut_unscaled = None;
        self.snapshot_lut = None;
    }

    pub fn save_snapshot(&mut self) {
        self.clear_snapshot();
        self.snapshot_density = self.density.clone();
        self.snapshot = Some(self.slices.clone());
        self.snapshot_dimensions = Some((self.width, self.height));
    }

    /// The TIFF bridge carries the image, but not the local Undo buffer.
    pub fn inherit_snapshot_from(&mut self, source: &Self) {
        if (self.width, self.height) == (source.width, source.height)
            && self.current_slice == source.current_slice
            && self.slices == source.slices
        {
            self.snapshot.clone_from(&source.snapshot);
            self.snapshot_dimensions = source.snapshot_dimensions;
            self.snapshot_display_range = source.snapshot_display_range;
            self.snapshot_byte_lut_unscaled = source.snapshot_byte_lut_unscaled;
            self.snapshot_lut.clone_from(&source.snapshot_lut);
            self.snapshot_density.clone_from(&source.snapshot_density);
            self.snapshot_contrast_unsaved = source.snapshot_contrast_unsaved;
        }
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.snapshot.take() {
            let dimensions = self
                .snapshot_dimensions
                .take()
                .filter(|(width, height)| {
                    let expected = (*width as usize).saturating_mul(*height as usize);
                    prev.iter().all(|plane| plane.len() == expected)
                })
                .unwrap_or((self.width, self.height));
            let expected = (dimensions.0 as usize).saturating_mul(dimensions.1 as usize);
            if prev.is_empty() || prev.iter().any(|plane| plane.len() != expected) {
                self.clear_snapshot();
                return false;
            }
            self.snapshot_contrast_unsaved = None;
            let previous_density = self.snapshot_density.take();
            if Some(prev[0].bit_depth()) != self.slices.first().map(PixelPlane::bit_depth) {
                self.density = previous_density;
            }
            self.slices = prev;
            self.width = dimensions.0;
            self.height = dimensions.1;
            if let Some(display_range) = self.snapshot_display_range.take() {
                self.display_range = display_range;
            }
            if let Some(byte_lut_unscaled) = self.snapshot_byte_lut_unscaled.take() {
                self.byte_lut_unscaled = byte_lut_unscaled;
            }
            if let Some(lut) = self.snapshot_lut.take() {
                self.display_lut = lut.display_lut;
                self.byte_lut_range = lut.byte_lut_range;
            }
            let size = self.slices.len().max(1) as u32;
            self.current_slice = self.current_slice.clamp(1, size);
            true
        } else {
            self.clear_snapshot();
            false
        }
    }

    /// `Image > Transform > Flip Horizontally` (Transformer.java 26-33).
    ///
    /// `ImageProcessor.flipHorizontal` swaps the columns of the processor ROI
    /// (ImageProcessor.java 1659-1668), so an area selection limits the flip
    /// to its bounding box and a line selection flips the whole image
    /// (ImagePlus.java 2080-2083 resets the processor ROI for lines).
    /// `whole_stack` mirrors the "Process Stack?" answer; otherwise only the
    /// current slice changes.
    pub fn flip_horizontal(&mut self, whole_stack: bool) {
        self.transform_planes(whole_stack, |plane, width, height, bounds| {
            flip_plane_horizontal(plane, width, height, bounds)
        });
        // Transformer.java 29-31 only moves the origin when the processor ROI
        // exactly matches the image bounds.
        if self.calibration.x_origin != 0.0 || self.calibration.y_origin != 0.0 {
            if self.transform_covers_whole_image() {
                self.calibration.x_origin = self.width as f64 - 1.0 - self.calibration.x_origin;
            }
        }
    }

    /// `Image > Transform > Flip Vertically` (Transformer.java 34-40).
    pub fn flip_vertical(&mut self, whole_stack: bool) {
        self.transform_planes(whole_stack, |plane, width, height, bounds| {
            flip_plane_vertical(plane, width, height, bounds)
        });
        if self.calibration.x_origin != 0.0 || self.calibration.y_origin != 0.0 {
            if self.transform_covers_whole_image() {
                self.calibration.y_origin = self.height as f64 - 1.0 - self.calibration.y_origin;
            }
        }
    }

    /// `Image > Transform > Rotate 90 Degrees Right` (Transformer.java 41-60).
    ///
    /// `StackProcessor.rotate90Degrees` rotates every slice and keeps its
    /// label (StackProcessor.java 155-180); the calibration swaps pixel width
    /// and height (Transformer.java 61-69). The existing Calibration model
    /// has one spatial unit.
    pub fn rotate_90_right(&mut self) {
        self.rotate_90(true);
    }

    /// `Image > Transform > Rotate 90 Degrees Left` (Transformer.java 41-60).
    pub fn rotate_90_left(&mut self) {
        self.rotate_90(false);
    }

    fn rotate_90(&mut self, clockwise: bool) {
        let source_width = self.width;
        let source_height = self.height;
        for plane in &mut self.slices {
            *plane = rotate_plane_90(plane, source_width, source_height, clockwise);
        }
        self.byte_lut_range = None;
        self.width = source_height;
        self.height = source_width;
        // Transformer.java 61-69.
        let pixel_width = self.calibration.pixel_width;
        self.calibration.pixel_width = self.calibration.pixel_height;
        self.calibration.pixel_height = pixel_width;
        if self.calibration.x_origin != 0.0 || self.calibration.y_origin != 0.0 {
            let (x_origin, y_origin) = if clockwise {
                (
                    source_height as f64 - 1.0 - self.calibration.y_origin,
                    self.calibration.x_origin,
                )
            } else {
                (
                    self.calibration.y_origin,
                    source_width as f64 - 1.0 - self.calibration.x_origin,
                )
            };
            self.calibration.x_origin = x_origin;
            self.calibration.y_origin = y_origin;
        }
        // A rotation changes the image dimensions, so any pending snapshot no
        // longer describes this document.
        self.clear_snapshot();
    }

    /// True when the active selection covers the whole image, which is the
    /// `r.x==0 && r.y==0 && r.width==ip.getWidth() && r.height==ip.getHeight()`
    /// test in Transformer.java 30 and 37.
    fn transform_covers_whole_image(&self) -> bool {
        match &self.roi {
            None => true,
            Some(roi) if !roi.is_area() => true,
            Some(roi) => {
                let (x, y, w, h) = roi.bounds();
                x == 0 && y == 0 && w == self.width as i32 && h == self.height as i32
            }
        }
    }

    /// Applies `transform` to the current slice or to every slice. Transformer
    /// returns `NO_UNDO` (Transformer.java 19-21), so no snapshot is created
    /// and any existing one is dropped.
    fn transform_planes<F>(&mut self, whole_stack: bool, transform: F)
    where
        F: Fn(&mut PixelPlane, u32, u32, (u32, u32, u32, u32)),
    {
        let width = self.width;
        let height = self.height;
        let bounds = match &self.roi {
            None => (0, 0, width, height),
            Some(roi) if !roi.is_area() => (0, 0, width, height),
            Some(roi) => roi
                .clipped_bounds(width, height)
                .unwrap_or((0, 0, width, height)),
        };
        let indices: Vec<usize> = if whole_stack {
            (0..self.slices.len()).collect()
        } else {
            vec![self.current_slice_index()]
        };
        for index in indices {
            transform(&mut self.slices[index], width, height, bounds);
        }
        self.clear_snapshot();
    }

    /// Inverts the current display LUT without changing pixels, matching
    /// `LutLoader.invertLut` (LutLoader.java 162-182).
    /// Grayscale stacks share a document-level processor LUT; ordinary indexed
    /// planes carry their own palette.
    pub fn invert_lut(&mut self) -> Result<(), CoreError> {
        let index = self.current_slice_index();
        match &self.slices[index] {
            PixelPlane::ColorRgb(_) => {
                return Err(CoreError::InvalidOperation("RGB images do not use LUTs"));
            }
            _ => {}
        }
        // ImageProcessor.setColorModel clears minThreshold (187-196).
        self.threshold = None;
        self.byte_lut_range = None;
        if self.composite_display.is_some() {
            let channel_index = (self.get_channel() - 1) as usize;
            let (grayscale, lut, unscaled) = {
                let composite = self.composite_display.as_mut().unwrap();
                let mode = composite.mode;
                let grayscale = mode == CompositeDisplayMode::Grayscale;
                composite.custom_luts = true;
                let Some(channel) = composite.channels.get_mut(channel_index) else {
                    return Err(CoreError::InvalidOperation(
                        "composite channel LUT state does not match image dimensions",
                    ));
                };
                channel.lut = channel.lut.inverted();
                (
                    grayscale,
                    channel.lut.clone(),
                    (mode != CompositeDisplayMode::Composite || self.n_channels == 1)
                        && channel.display_range.min == 0.0
                        && channel.display_range.max == 0.0,
                )
            };
            self.byte_lut_unscaled = unscaled
                && matches!(
                    self.plane(),
                    PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }
                );
            if grayscale {
                self.display_lut = Some(lut);
            }
            return Ok(());
        }
        self.byte_lut_unscaled = false;
        match &self.slices[index] {
            PixelPlane::ColorRgb(_) => unreachable!("RGB rejected above"),
            PixelPlane::Color256 { .. } => {
                for plane in &mut self.slices {
                    if let PixelPlane::Color256 { lut, .. } = plane {
                        *lut = Box::new(lut.inverted());
                    }
                }
            }
            PixelPlane::Gray8(_) | PixelPlane::Gray16(_) | PixelPlane::Gray32(_) => {
                let lut = self.display_lut.clone().unwrap_or_default();
                self.display_lut = Some(lut.inverted());
            }
        }
        Ok(())
    }

    /// Applies `InvertAllLuts.txt`: transform every channel LUT, return to
    /// channel 1, then align the observable CompositeProjection property.
    /// Composite Color and Composite modes use per-channel LUTs; Grayscale
    /// mode also retains the shared processor LUT. Ordinary multi-channel
    /// ImagePlus values reuse one processor LUT across the channel loop.
    pub fn invert_luts(&mut self) -> Result<(), CoreError> {
        let index = self.current_slice_index();
        if matches!(self.slices[index], PixelPlane::ColorRgb(_)) {
            return Err(CoreError::InvalidOperation("Non-RGB image expected"));
        }
        let byte_plane = matches!(
            self.slices[index],
            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }
        );
        self.threshold = None;
        self.byte_lut_range = None;

        if let Some((mode, channels)) = self
            .composite_display
            .as_ref()
            .map(|composite| (composite.mode, composite.channels.len()))
        {
            for channel_index in 0..channels {
                self.set_position(
                    channel_index as i32 + 1,
                    self.get_slice() as i32,
                    self.get_frame() as i32,
                );
                let (lut, display_range) = {
                    let composite = self.composite_display.as_mut().unwrap();
                    let channel = &mut composite.channels[channel_index];
                    channel.lut = channel.lut.complement_hue_rotated();
                    // setChannelLut installs an unscaled byte color model until
                    // this channel is selected again (CompositeImage.java 649).
                    channel.byte_lut_range = (byte_plane && mode == CompositeDisplayMode::Composite)
                        .then_some(DisplayRange { min: 0.0, max: 255.0 });
                    (channel.lut.clone(), channel.display_range)
                };
                self.byte_lut_unscaled = byte_plane
                    && (mode != CompositeDisplayMode::Composite || self.n_channels == 1)
                    && display_range.min == 0.0
                    && display_range.max == 0.0;
                if mode == CompositeDisplayMode::Grayscale {
                    self.display_lut = Some(lut);
                }
            }
            self.composite_display.as_mut().unwrap().custom_luts = true;
        } else {
            for _ in 0..self.n_channels.max(1) {
                match &self.slices[index] {
                    PixelPlane::ColorRgb(_) => unreachable!("RGB rejected above"),
                    PixelPlane::Color256 { .. } => {
                        for plane in &mut self.slices {
                            if let PixelPlane::Color256 { lut, .. } = plane {
                                *lut = Box::new(lut.complement_hue_rotated());
                            }
                        }
                    }
                    PixelPlane::Gray8(_) | PixelPlane::Gray16(_) | PixelPlane::Gray32(_) => {
                        let lut = self.display_lut.clone().unwrap_or_default();
                        self.display_lut = Some(lut.complement_hue_rotated());
                    }
                }
            }
            self.byte_lut_unscaled = byte_plane;
        }

        if self.n_channels > 1 {
            self.clear_snapshot();
        }
        self.set_position(1, self.get_slice() as i32, self.get_frame() as i32);
        let inverted = if let Some(composite) = &self.composite_display {
            if composite.mode == CompositeDisplayMode::Grayscale {
                self.current_lut_is_inverted()
            } else {
                composite
                    .channels
                    .first()
                    .is_some_and(|channel| channel.lut.is_inverted())
            }
        } else {
            self.current_lut_is_inverted()
        };
        let mode = self.composite_projection;
        let unchanged = (inverted
            && matches!(
                mode,
                Some(CompositeProjection::Min) | Some(CompositeProjection::Invert)
            ))
            || (!inverted
                && matches!(
                    mode,
                    Some(CompositeProjection::Sum) | Some(CompositeProjection::Max)
                ));
        if !unchanged {
            self.composite_projection = Some(match mode {
                Some(CompositeProjection::Invert) => CompositeProjection::Sum,
                Some(CompositeProjection::Min) => CompositeProjection::Max,
                Some(CompositeProjection::Max) => CompositeProjection::Min,
                Some(CompositeProjection::Sum) | None => CompositeProjection::Invert,
            });
        }
        Ok(())
    }

    /// The display LUT for the current plane. Composite Color and Composite
    /// modes use channel LUTs; Grayscale mode uses the shared processor LUT.
    /// RGB planes do not use LUTs, and grayscale planes fall back to ImageJ's
    /// default until a command materializes an inversion.
    pub fn current_display_lut(&self) -> Option<&Lut256> {
        if matches!(self.plane(), PixelPlane::ColorRgb(_)) {
            return None;
        }
        if let Some(composite) = &self.composite_display {
            if composite.mode != CompositeDisplayMode::Grayscale {
                let channel = (self.get_channel() - 1) as usize;
                return composite.channels.get(channel).map(|channel| &channel.lut);
            }
        }
        match self.plane() {
            PixelPlane::Color256 { lut, .. } => {
                if self
                    .composite_display
                    .as_ref()
                    .is_some_and(|composite| composite.mode == CompositeDisplayMode::Grayscale)
                {
                    self.display_lut.as_ref().or(Some(lut.as_ref()))
                } else {
                    Some(lut.as_ref())
                }
            }
            PixelPlane::ColorRgb(_) => None,
            PixelPlane::Gray8(_) | PixelPlane::Gray16(_) | PixelPlane::Gray32(_) => {
                self.display_lut.as_ref()
            }
        }
    }

    /// `ImageProcessor.isInvertedLut` for the current display LUT.
    pub fn current_lut_is_inverted(&self) -> bool {
        self.current_display_lut()
            .is_some_and(Lut256::is_inverted)
    }

    /// Inverts the current stack slice, matching `run("Invert", "slice")`.
    pub fn invert(&mut self) {
        self.save_snapshot();
        let index = self.current_slice_index();
        self.invert_plane_at(index);
    }

    /// Inverts every stack slice, matching `run("Invert", "stack")`. A
    /// complete-stack filter clears ImageJ's Undo state
    /// (PlugInFilterRunner.java 118-120 calls `Undo.reset()`), so only a
    /// one-plane image keeps a snapshot and remains undoable.
    pub fn invert_stack(&mut self) {
        if self.slices.len() > 1 {
            self.clear_snapshot();
        } else {
            self.save_snapshot();
        }
        for index in 0..self.slices.len() {
            self.invert_plane_at(index);
        }
    }

    fn invert_plane_at(&mut self, index: usize) {
        let width = self.width;
        let height = self.height;
        let display_range = self.display_range;
        let (rx, ry, rw, rh, mask) = match &self.roi {
            None => (0, 0, width, height, None),
            // Line ROIs are not areas, so ImagePlus resets the processor ROI
            // and Invert affects the whole image (ImagePlus.java lines 2080-2083).
            Some(roi) if !roi.is_area() => (0, 0, width, height, None),
            Some(roi) => {
                let (rx, ry, rw, rh) = roi.clipped_bounds(width, height).unwrap_or((0, 0, 0, 0));
                let mask = roi.raster_mask(width, height).ok().flatten();
                (rx, ry, rw, rh, mask)
            }
        };
        let plane = &mut self.slices[index];
        match plane {
            PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. } => {
                for y in ry..(ry + rh) {
                    for x in rx..(rx + rw) {
                        if mask.as_ref().is_some_and(|m| !m.contains(x, y)) {
                            continue;
                        }
                        let idx = (y * width + x) as usize;
                        v[idx] = 255 - v[idx];
                    }
                }
            }
            PixelPlane::Gray16(v) => {
                // ShortProcessor.invert() resets min/max to the image's own range
                // before process(INVERT) and then restores the display range
                // (original_imagej/ij/process/ShortProcessor.java lines 591-596),
                // so every pixel becomes imageMin + imageMax - v.
                let mut image_min = u16::MAX;
                let mut image_max = 0u16;
                for &px in v.iter() {
                    if px < image_min {
                        image_min = px;
                    }
                    if px > image_max {
                        image_max = px;
                    }
                }
                let min = image_min as i32;
                let max = image_max as i32;
                for y in ry..(ry + rh) {
                    for x in rx..(rx + rw) {
                        if mask.as_ref().is_some_and(|m| !m.contains(x, y)) {
                            continue;
                        }
                        let idx = (y * width + x) as usize;
                        let inverted = max - (v[idx] as i32 - min);
                        v[idx] = inverted as u16;
                    }
                }
            }
            PixelPlane::Gray32(v) => {
                let min = display_range.min as f32;
                let max = display_range.max as f32;
                for y in ry..(ry + rh) {
                    for x in rx..(rx + rw) {
                        if mask.as_ref().is_some_and(|m| !m.contains(x, y)) {
                            continue;
                        }
                        let idx = (y * width + x) as usize;
                        v[idx] = max - (v[idx] - min);
                    }
                }
            }
            PixelPlane::ColorRgb(v) => {
                for y in ry..(ry + rh) {
                    for x in rx..(rx + rw) {
                        if mask.as_ref().is_some_and(|m| !m.contains(x, y)) {
                            continue;
                        }
                        let idx = (y * width + x) as usize;
                        v[idx] = 0xff00_0000 | (!v[idx] & 0x00ff_ffff);
                    }
                }
            }
        }
    }

    /// Runs one grayscale filter on every slice, matching the "Yes" answer to
    /// ImageJ's "Process Stack?" prompt.
    ///
    /// `IJ.setupDialog` adds `PlugInFilter.DOES_STACKS`
    /// (original_imagej/ij/IJ.java 1252-1290), and
    /// `PlugInFilterRunner.processStack` applies the same processor ROI to
    /// every slice (original_imagej/ij/plugin/filter/PlugInFilterRunner.java
    /// 181-199), so the current selection is reused slice by slice. A
    /// complete-stack filter calls `Undo.reset()`
    /// (PlugInFilterRunner.java 118-120), so only a one-plane image keeps a
    /// snapshot and stays undoable (the same rule as [`Self::invert_stack`]).
    ///
    /// `apply` is the already-verified single-slice filter, so each slice is
    /// processed exactly like the "No" answer to the same prompt. The planes
    /// are swapped in one at a time so the filter's PlugInFilterRunner
    /// snapshot (`PlugInFilterRunner.java 107-121`) copies one plane instead
    /// of re-cloning the whole stack for every slice.
    fn filter_all_slices(
        &mut self,
        filter: &'static str,
        mut apply: impl FnMut(&mut Self) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        // Reject unsupported pixel types before touching any slice so a
        // heterogeneous stack cannot be left half-filtered.
        for plane in &self.slices {
            match plane {
                PixelPlane::Gray8(_) | PixelPlane::Gray16(_) | PixelPlane::Gray32(_) => {}
                PixelPlane::Color256 { .. } => {
                    return Err(CoreError::UnsupportedFilter {
                        filter,
                        pixel_type: "8-bit color (indexed)",
                    });
                }
                PixelPlane::ColorRgb(_) => {
                    return Err(CoreError::UnsupportedFilter {
                        filter,
                        pixel_type: "RGB",
                    });
                }
            }
        }

        let selected = self.current_slice;
        let stack_size = self.slices.len();
        let planes = std::mem::take(&mut self.slices);
        let mut processed = Vec::with_capacity(planes.len());
        let mut result = Ok(());
        for plane in planes {
            self.slices = vec![plane];
            self.current_slice = 1;
            if result.is_ok() {
                if let Err(error) = apply(self) {
                    result = Err(error);
                }
            }
            // Keep the plane even after an error so no slice is ever dropped;
            // `apply` only rewrites pixels, so this is still the same plane.
            processed.append(&mut self.slices);
        }
        self.slices = processed;
        self.current_slice = selected;
        if stack_size > 1 {
            self.clear_snapshot();
        }
        result
    }

    /// `run("Smooth", "stack")`: the whole-stack answer to Process > Smooth.
    pub fn smooth_stack(&mut self) -> Result<(), CoreError> {
        self.filter_all_slices("Smooth", |doc| doc.smooth())
    }

    /// `run("Sharpen", "stack")`: the whole-stack answer to Process > Sharpen.
    pub fn sharpen_stack(&mut self) -> Result<(), CoreError> {
        self.filter_all_slices("Sharpen", |doc| doc.sharpen())
    }

    /// `run("Find Edges", "stack")`: the whole-stack answer to Process > Find
    /// Edges.
    pub fn find_edges_stack(&mut self) -> Result<(), CoreError> {
        self.filter_all_slices("Find Edges", |doc| doc.find_edges())
    }

    /// `run("Gaussian Blur...", "sigma=N stack")`.
    pub fn gaussian_blur_stack(&mut self, sigma: f64) -> Result<(), CoreError> {
        self.gaussian_blur_stack_with_workers(sigma, 0)
    }

    /// `run("Median...", "stack radius=N")`.
    pub fn median_stack(&mut self, radius: f64) -> Result<(), CoreError> {
        self.filter_all_slices("Median", |doc| {
            doc.rank_filter(RankFilterKind::Median, radius)
        })
    }

    /// `run("Minimum...", "stack radius=N")`.
    pub fn minimum_stack(&mut self, radius: f64) -> Result<(), CoreError> {
        self.filter_all_slices("Minimum", |doc| {
            doc.rank_filter(RankFilterKind::Minimum, radius)
        })
    }

    /// `run("Maximum...", "stack radius=N")`.
    pub fn maximum_stack(&mut self, radius: f64) -> Result<(), CoreError> {
        self.filter_all_slices("Maximum", |doc| {
            doc.rank_filter(RankFilterKind::Maximum, radius)
        })
    }

    /// `run("Despeckle", "stack")`: the median filter with radius 1 on every
    /// slice (RankFilters.java 117-119).
    pub fn despeckle_stack(&mut self) -> Result<(), CoreError> {
        self.filter_all_slices("Despeckle", |doc| doc.despeckle())
    }

    pub fn measure(&self) -> Result<MeasurementSummary, CoreError> {
        self.measure_with_config(MeasurementConfig::default())
    }

    pub fn measure_rows_with_config(
        &self,
        config: MeasurementConfig,
    ) -> Result<Vec<MeasurementSummary>, CoreError> {
        if let Some(Roi::Point(points)) = &self.roi {
            let mut sample = self.clone();
            return points
                .points
                .iter()
                .map(|&(x, y)| {
                    sample.roi = Some(Roi::Rect(RectRoi {
                        x,
                        y,
                        width: 1,
                        height: 1,
                    }));
                    let mut row = sample.measure_with_config(config)?;
                    row.area = 0.0;
                    row.perimeter = 0.0;
                    row.circularity = 0.0;
                    row.aspect_ratio = 0.0;
                    row.roundness = 0.0;
                    row.solidity = f64::NAN;
                    // Analyzer.measurePoint stores uncalibrated coordinates in XM/YM.
                    row.x_center_of_mass = f64::from(x);
                    row.y_center_of_mass = f64::from(y);
                    row.point = Some((
                        self.calibration.transform_x(f64::from(x)),
                        self.calibration.transform_y(f64::from(y), self.height),
                    ));
                    Ok(row)
                })
                .collect();
        }
        Ok(vec![self.measure_with_config(config)?])
    }

    /// Measures the active ROI/slice with the `Analyze > Set Measurements...`
    /// options. Only `LIMIT` changes the numbers: when it is enabled and a
    /// threshold is active, each statistics class clips its histogram and
    /// moment scans to the threshold range (ByteStatistics.java 21-51,
    /// ShortStatistics.java 23-63, FloatStatistics.java 22-46). Column
    /// selection and precision belong to the ResultsTable layer.
    pub fn measure_with_config(
        &self,
        config: MeasurementConfig,
    ) -> Result<MeasurementSummary, CoreError> {
        self.measure_with_mask(config, None)
    }

    pub(crate) fn measure_with_mask(
        &self,
        config: MeasurementConfig,
        mask_override: Option<&RoiMask>,
    ) -> Result<MeasurementSummary, CoreError> {
        if let Some(Roi::Point(_)) = &self.roi {
            return self
                .measure_rows_with_config(config)?
                .into_iter()
                .next()
                .ok_or(CoreError::EmptySelection);
        }
        if let Some(Roi::Angle(angle)) = &self.roi {
            let (x, y, w, h) = self.roi.as_ref().unwrap().bounds();
            let mut row = MeasurementSummary {
                angle: Some(angle.angle()),
                perimeter: self.roi_perimeter(),
                roi_x: self.calibration.transform_x(f64::from(x)),
                roi_y: self.calibration.transform_y(f64::from(y), self.height),
                roi_width: f64::from(w) * self.calibration.pixel_width,
                roi_height: f64::from(h) * self.calibration.pixel_height,
                stack_position: self.stack_position(),
                threshold_range: config.contains(MeasurementFlags::LIMIT).then_some(
                    ThresholdLevels {
                        lower: 0.0,
                        upper: 0.0,
                    },
                ),
                ..MeasurementSummary::default()
            };
            self.populate_shape_descriptors(&mut row, config);
            return Ok(row);
        }
        // Analyzer.java 510-511 applies the processor threshold to the profile
        // FloatProcessor before measuring a line, so LIMIT also clips line stats.
        let limit = if config.contains(MeasurementFlags::LIMIT) {
            self.threshold
        } else {
            None
        };
        if let Some(Roi::Line(line)) = &self.roi {
            let mut summary = self.measure_line(
                *line,
                config.contains(MeasurementFlags::LIMIT),
                limit,
                config.contains(MeasurementFlags::CENTROID),
            );
            summary.threshold_range = self.measurement_threshold_range(config);
            self.populate_shape_descriptors(&mut summary, config);
            return Ok(summary);
        }
        if let Some(Roi::Polyline(polyline)) = &self.roi {
            let mut summary = self.measure_polyline(
                polyline,
                config.contains(MeasurementFlags::LIMIT),
                limit,
            );
            summary.threshold_range = self.measurement_threshold_range(config);
            self.populate_shape_descriptors(&mut summary, config);
            return Ok(summary);
        }
        let (rx, ry, rw, rh) = match &self.roi {
            // A selection entirely outside the image leaves a 0x0 processor
            // ROI (ImageProcessor.setRoi lines 860-864) but still produces a
            // measurement row. The per-type statistics classes then report
            // their empty result instead of raising.
            Some(roi) => roi
                .clipped_bounds(self.width, self.height)
                .unwrap_or((0, 0, 0, 0)),
            None => (0, 0, self.width, self.height),
        };
        let mask = if rw == 0 || rh == 0 || mask_override.is_some() {
            None
        } else {
            self.roi_mask()?
        };
        let mask = mask_override.or(mask.as_ref());

        let raw = match self.plane() {
            PixelPlane::Gray8(pixels) => self.measure_byte_like(
                pixels,
                rx,
                ry,
                rw,
                rh,
                mask,
                self.threshold,
                limit,
            ),
            PixelPlane::Color256 { pixels, .. } => self.measure_byte_like(
                pixels,
                rx,
                ry,
                rw,
                rh,
                mask,
                self.threshold,
                limit,
            ),
            PixelPlane::Gray16(pixels) => self.measure_short(
                pixels,
                rx,
                ry,
                rw,
                rh,
                mask,
                self.threshold,
                limit,
            ),
            PixelPlane::Gray32(pixels) => self.measure_float(
                pixels,
                rx,
                ry,
                rw,
                rh,
                mask,
                self.threshold,
                limit,
            ),
            PixelPlane::ColorRgb(pixels) => self.measure_rgb(pixels, rx, ry, rw, rh, mask),
        };

        let mut summary = self.finish_measurement(rx, ry, rw, rh, raw);
        summary.threshold_range = self.measurement_threshold_range(config);
        if config.contains(MeasurementFlags::ELLIPSE)
            || config.contains(MeasurementFlags::SHAPE_DESCRIPTORS)
        {
            let (major, minor, angle, centroid) =
                self.fit_ellipse(rx, ry, rw, rh, mask, limit);
            summary.major = major;
            summary.minor = minor;
            summary.ellipse_angle = angle;
            summary.x_centroid = self.calibration.transform_x(centroid.0);
            summary.y_centroid = self.calibration.transform_y(centroid.1, self.height);
        }
        self.populate_shape_descriptors(&mut summary, config);
        Ok(summary)
    }

    /// Port of `ij.gui.ProfilePlot` for the current slice and selection.
    ///
    /// A rectangular selection produces the column-average profile
    /// (`ProfilePlot.getColumnAverageProfile`, ProfilePlot.java 210-225); a
    /// straight line produces the sampled line profile
    /// (`getStraightLineProfile`, ProfilePlot.java 184-203). ImageJ's
    /// `PlotWindow.interpolate` defaults to true (PlotWindow.java 50), so the
    /// line is sampled bilinearly. Any other selection is rejected with the
    /// message the constructor prints (ProfilePlot.java 59-62).
    pub fn is_signed16(&self) -> bool {
        matches!(self.plane(), PixelPlane::Gray16(_))
            && self.density.as_ref().is_some_and(|d| d.coefficients.starts_with(&[-32768.0, 1.0]))
    }

    pub fn density_value(&self, x: f64) -> f64 {
        let Some(cal) = &self.density else { return x };
        let y = cal.evaluate(x);
        // Calibration.make16BitCTable omits the byte table's zero clipping.
        match self.plane() {
            PixelPlane::Gray16(_) => y as f32 as f64,
            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } =>
                if cal.zero_clip && y < 0.0 { 0.0 } else { y as f32 as f64 },
            _ => x,
        }
    }

    pub fn plot_profile(&self) -> Result<ProfileData, CoreError> {
        let mut x_inc = self.calibration.pixel_width;
        let values = match self.roi.as_ref() {
            Some(Roi::Rect(rect)) => self.column_average_profile(rect),
            Some(Roi::Polyline(poly)) => {
                // ProfilePlot.java 82-86: POLYLINE and FREELINE selections
                // sample the raw segments via getIrregularProfile; only the
                // straight-line branch recalibrates xInc, so the increment
                // stays at cal.pixelWidth.
                self.irregular_profile(&poly.points)
            }
            Some(Roi::Line(line)) => {
                let values = self.straight_line_profile(*line);
                // ProfilePlot.java 190-203: only a non-square pixel keeps the
                // pixel-space increment; otherwise xInc stays pixelWidth.
                if self.calibration.pixel_width != self.calibration.pixel_height {
                    let dx = f64::from(line.x2) - f64::from(line.x1);
                    let dy = f64::from(line.y2) - f64::from(line.y1);
                    let pixel_length = (dx * dx + dy * dy).sqrt();
                    let calibrated_dx = self.calibration.pixel_width * dx;
                    let calibrated_dy = self.calibration.pixel_height * dy;
                    let calibrated_length =
                        (calibrated_dx * calibrated_dx + calibrated_dy * calibrated_dy).sqrt();
                    x_inc = calibrated_length * 1.0 / pixel_length;
                }
                values
            }
            _ => {
                return Err(CoreError::InvalidOperation(
                    "Line or rectangular selection required.",
                ))
            }
        };
        // ProfilePlot.findMinAndMax (ProfilePlot.java 323-338). The `else if`
        // is deliberate: a value below the running minimum is not checked
        // against the maximum, so this must not be a plain min/max.
        let mut min = values[0];
        let mut max = values[0];
        for &value in &values[1..] {
            if value < min {
                min = value;
            } else if value > max {
                max = value;
            }
        }
        Ok(ProfileData {
            x_inc,
            units: profile_units(&self.calibration.unit),
            values,
            min,
            max,
        })
    }

    /// `ProfilePlot.getColumnAverageProfile` (ProfilePlot.java 210-225).
    fn column_average_profile(&self, rect: &RectRoi) -> Vec<f64> {
        let width = rect.width.max(0) as usize;
        let mut profile = vec![0.0; width];
        let mut counts = vec![0usize; width];
        for y in rect.y..rect.y.saturating_add(rect.height) {
            let line = self.get_line_uninterpolated(
                f64::from(rect.x),
                f64::from(y),
                f64::from(rect.x.saturating_add(rect.width - 1)),
                f64::from(y),
            );
            for (index, &value) in line.iter().enumerate() {
                // getPixelValue returns NaN outside the image and the
                // averaging loop skips those samples (ProfilePlot.java
                // 216-221).
                if !value.is_nan() {
                    profile[index] += value;
                    counts[index] += 1;
                }
            }
        }
        for (value, &count) in profile.iter_mut().zip(counts.iter()) {
            // 0/0 is NaN in Java too; a fully clipped column keeps NaN.
            *value /= count as f64;
        }
        profile
    }

    /// `ProfilePlot.getStraightLineProfile` (ProfilePlot.java 184-203) with
    /// `PlotWindow.interpolate` true, i.e. `ImageProcessor.getLine`'s
    /// bilinear branch (ImageProcessor.java 1125-1130).
    fn straight_line_profile(&self, line: LineRoi) -> Vec<f64> {
        let x1 = f64::from(line.x1);
        let y1 = f64::from(line.y1);
        let dx = f64::from(line.x2) - x1;
        let dy = f64::from(line.y2) - y1;
        // ImageProcessor.getLine: n = (int)Math.round(sqrt(dx*dx+dy*dy)).
        let n = ((dx * dx + dy * dy).sqrt() + 0.5).floor() as usize;
        let xinc = if n > 0 { dx / n as f64 } else { 0.0 };
        let yinc = if n > 0 { dy / n as f64 } else { 0.0 };
        let mut values = Vec::with_capacity(n + 1);
        let mut rx = x1;
        let mut ry = y1;
        for _ in 0..=n {
            values.push(self.interpolated_value(rx, ry));
            rx += xinc;
            ry += yinc;
        }
        values
    }

    /// `ImageProcessor.getLine` with `interpolate == false`
    /// (ImageProcessor.java 1131-1137). Out-of-image samples are NaN because
    /// `getPixelValue` returns NaN there (ByteProcessor.java 313-319).
    fn get_line_uninterpolated(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> Vec<f64> {
        let dx = x2 - x1;
        let dy = y2 - y1;
        let n = ((dx * dx + dy * dy).sqrt() + 0.5).floor() as usize;
        let xinc = if n > 0 { dx / n as f64 } else { 0.0 };
        let yinc = if n > 0 { dy / n as f64 } else { 0.0 };
        let mut values = Vec::with_capacity(n + 1);
        let mut rx = x1;
        let mut ry = y1;
        for _ in 0..=n {
            // (int)Math.round(v) is floor(v+0.5), which differs from
            // f64::round for negative halves.
            values.push(self.pixel_value_or_nan(
                (rx + 0.5).floor() as i32,
                (ry + 0.5).floor() as i32,
            ));
            rx += xinc;
            ry += yinc;
        }
        values
    }

    fn pixel_value_or_nan(&self, x: i32, y: i32) -> f64 {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            f64::NAN
        } else {
            self.pixel_value(x, y)
        }
    }

    /// Port of `Analyzer.measureLength` for a 1-pixel-wide straight line.
    ///
    /// `ProfilePlot.getStraightLineProfile` samples the line with
    /// `ImageProcessor.getLine` (ImageProcessor.java 1116-1139) and wraps the
    /// values in a one-row FloatProcessor. Default measurements therefore
    /// report the profile statistics (`Area` is the number of samples), plus
    /// the Results-table-only `Length` and `Angle` columns.
    fn measure_line(
        &self,
        line: LineRoi,
        limit_enabled: bool,
        limit: Option<ThresholdLevels>,
        centroid: bool,
    ) -> MeasurementSummary {
        let x1 = line.x1 as f64;
        let y1 = line.y1 as f64;
        let x2 = line.x2 as f64;
        let y2 = line.y2 as f64;
        let dx = x2 - x1;
        let dy = y2 - y1;
        // ImageProcessor.getLine: n = (int)Math.round(sqrt(dx*dx+dy*dy)).
        let n = ((dx * dx + dy * dy).sqrt() + 0.5).floor() as usize;
        let xinc = if n > 0 { dx / n as f64 } else { 0.0 };
        let yinc = if n > 0 { dy / n as f64 } else { 0.0 };

        // ProfilePlot leaves PlotWindow.interpolate true, so getLine uses the
        // bilinear path. FloatProcessor(double[]) then narrows the samples to
        // float (FloatProcessor.java 49-53) before FloatStatistics runs.
        let mut profile = Vec::with_capacity(n + 1);
        let mut rx = x1;
        let mut ry = y1;
        for _ in 0..=n {
            profile.push(self.interpolated_value(rx, ry) as f32);
            rx += xinc;
            ry += yinc;
        }

        let samples = (n + 1) as u32;
        // Analyzer.java 500-511 converts the float profile back to the source
        // depth whenever LIMIT is selected, even if no threshold is active.
        let raw = match (limit_enabled, self.plane()) {
            (true, PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }) => {
                // ByteProcessor.setPixels(int, FloatProcessor) adds 0.5f,
                // clamps, then narrows to byte (ByteProcessor.java 1268-1278).
                let pixels: Vec<u8> = profile
                    .iter()
                    .map(|&value| (value + 0.5_f32).clamp(0.0, 255.0) as u8)
                    .collect();
                self.measure_byte_like(&pixels, 0, 0, samples, 1, None, None, limit)
            }
            (true, PixelPlane::Gray16(_)) => {
                let pixels: Vec<u16> = profile
                    .iter()
                    .map(|&value| float_to_short(value, 0.0, 1.0))
                    .collect();
                self.measure_short(&pixels, 0, 0, samples, 1, None, None, limit)
            }
            _ => self.measure_float(&profile, 0, 0, samples, 1, None, None, limit),
        };
        let mut summary = self.finish_measurement(0, 0, samples, 1, raw);

        // Analyzer.measureLine calls ImageStatistics with
        // AREA+MEAN+STD_DEV+MODE+MIN_MAX+MEDIAN (Analyzer.java 512), so
        // xCenterOfMass/yCenterOfMass stay at zero even when CENTER_OF_MASS is
        // selected; the ResultsTable still prints those zero cells.
        summary.x_center_of_mass = 0.0;
        summary.y_center_of_mass = 0.0;

        // Analyzer.measureLine (Analyzer.java 515-524) replaces the synthetic
        // profile centroid with the line's endpoint midpoint for CENTROID.
        if centroid {
            summary.x_centroid = self
                .calibration
                .transform_x(x1 + (x2 - x1) / 2.0);
            summary.y_centroid = self
                .calibration
                .transform_y(y1 + (y2 - y1) / 2.0, self.height);
        }

        // Analyzer.saveResults uses the line's integer ROI bounds for RECT,
        // not the sampled profile's 0..samples processor ROI. Roi.setIntBounds
        // includes both endpoint pixels (Roi.java 538-549).
        let bounds_x = line.x1.min(line.x2);
        let bounds_y = line.y1.min(line.y2);
        summary.roi_x = self.calibration.transform_x(f64::from(bounds_x));
        summary.roi_y = self.calibration.transform_y(f64::from(bounds_y), self.height);
        summary.roi_width = f64::from((line.x2 - line.x1).abs() + 1)
            * self.calibration.pixel_width;
        summary.roi_height = f64::from((line.y2 - line.y1).abs() + 1)
            * self.calibration.pixel_height;

        // Line.getLength (Line.java 430-437) and Roi.getFloatAngle
        // (Roi.java 1960-1969) apply the spatial calibration; the angle's dy
        // is y1-y2 so ImageJ reports negative angles for downward lines.
        let length = (((x2 - x1) * self.calibration.pixel_width).powi(2)
            + ((y2 - y1) * self.calibration.pixel_height).powi(2))
        .sqrt();
        let angle = (((y1 - y2) * self.calibration.pixel_height)
            .atan2((x2 - x1) * self.calibration.pixel_width))
        .to_degrees();
        summary.line = Some(LineMeasurement {
            length,
            angle,
            show_angle: true,
        });
        summary
    }

    /// `Analyzer.measureLength` for a 1-pixel-wide segmented or freehand
    /// line (Analyzer.java 443-519): the statistics come from the
    /// `getIrregularProfile` samples wrapped in a one-row FloatProcessor,
    /// and `Area` is the sample count scaled by the spatial calibration.
    fn measure_polyline(
        &self,
        polyline: &PolylineRoi,
        limit_enabled: bool,
        limit: Option<ThresholdLevels>,
    ) -> MeasurementSummary {
        let profile = self.irregular_profile(&polyline.points);
        // FloatProcessor(double[]) narrows the samples to float before
        // FloatStatistics runs (FloatProcessor.java 49-53).
        let profile: Vec<f32> = profile.into_iter().map(|value| value as f32).collect();
        let samples = profile.len() as u32;
        // Analyzer.java 500-511 converts the float profile back to the
        // source depth whenever LIMIT is selected, even without a threshold.
        let raw = match (limit_enabled, self.plane()) {
            (true, PixelPlane::Gray8(_) | PixelPlane::Color256 { .. }) => {
                // ByteProcessor.setPixels(int, FloatProcessor) adds 0.5f,
                // clamps, then narrows to byte (ByteProcessor.java 1268-1278).
                let pixels: Vec<u8> = profile
                    .iter()
                    .map(|&value| (value + 0.5_f32).clamp(0.0, 255.0) as u8)
                    .collect();
                self.measure_byte_like(&pixels, 0, 0, samples, 1, None, None, limit)
            }
            (true, PixelPlane::Gray16(_)) => {
                let pixels: Vec<u16> = profile
                    .iter()
                    .map(|&value| float_to_short(value, 0.0, 1.0))
                    .collect();
                self.measure_short(&pixels, 0, 0, samples, 1, None, None, limit)
            }
            _ => self.measure_float(&profile, 0, 0, samples, 1, None, None, limit),
        };
        let mut summary = self.finish_measurement(0, 0, samples, 1, raw);

        // Analyzer.measureLength calls ImageStatistics with
        // AREA+MEAN+STD_DEV+MODE+MIN_MAX+MEDIAN (+LIMIT) (Analyzer.java
        // 512), so CENTROID/CENTER_OF_MASS stay at ImageStatistics' 0.0
        // defaults for polylines: the endpoint-midpoint override only
        // exists for straight Lines (Analyzer.java 515-524).
        summary.x_centroid = 0.0;
        summary.y_centroid = 0.0;
        summary.x_center_of_mass = 0.0;
        summary.y_center_of_mass = 0.0;

        // Analyzer.saveResults writes the selection's integer bounds for
        // RECT (Analyzer.java 598-611); open lines carry the +1 draw-area
        // inset (PolygonRoi.finishPolygon 571-573).
        let (bx, by, bw, bh) = polyline.bounds();
        summary.roi_x = self.calibration.transform_x(f64::from(bx));
        summary.roi_y = self.calibration.transform_y(f64::from(by), self.height);
        summary.roi_width = f64::from(bw) * self.calibration.pixel_width;
        summary.roi_height = f64::from(bh) * self.calibration.pixel_height;

        // Analyzer.saveResults writes the Length column for every line
        // selection (Analyzer.java 692-693); only straight Lines also write
        // Angle, so the polyline Angle cell stays unset.
        let length = polyline.length(self.calibration.pixel_width, self.calibration.pixel_height);
        summary.line = Some(LineMeasurement {
            length,
            angle: f64::NAN,
            show_angle: false,
        });
        summary
    }

    /// `ProfilePlot.getIrregularProfile` (ProfilePlot.java 236-290) with
    /// `PlotWindow.interpolate` true: walk each segment in `inc = 0.01`
    /// micro-steps and sample bilinearly whenever the point is at least
    /// `1.0 - inc/2` from the previous sample. The first sample keeps that
    /// same test against the initial (0, 0) previous position, so a
    /// selection that starts at the image origin drops its first point.
    fn irregular_profile(&self, points: &[(i32, i32)]) -> Vec<f64> {
        let mut values = Vec::new();
        let n = points.len();
        if n < 2 {
            return values;
        }
        let inc = 0.01;
        let mut x2 = f64::from(points[0].0);
        let mut y2 = f64::from(points[0].1);
        let (mut lastx, mut lasty) = (0.0, 0.0);
        for i in 1..n {
            let (x1, y1) = (x2, y2);
            let (mut x, mut y) = (x1, y1);
            x2 = f64::from(points[i].0);
            y2 = f64::from(points[i].1);
            let dx = x2 - x1;
            let dy = y2 - y1;
            let distance = (dx * dx + dy * dy).sqrt();
            let xinc = dx * inc / distance;
            let yinc = dy * inc / distance;
            // (int)(distance/inc) truncates toward zero; Java's NaN cast
            // yields 0 for a zero-length segment, and f64 as i32 repeats it.
            let mut n2 = (distance / inc) as i32;
            if n == 2 {
                n2 += 1;
            }
            loop {
                // do { ... } while (--n2 > 0)
                let dx = x - lastx;
                let dy = y - lasty;
                let distance2 = (dx * dx + dy * dy).sqrt();
                if distance2 >= 1.0 - inc / 2.0 {
                    values.push(self.interpolated_value(x, y));
                    lastx = x;
                    lasty = y;
                }
                x += xinc;
                y += yinc;
                n2 -= 1;
                if n2 <= 0 {
                    break;
                }
            }
        }
        values
    }

    /// `ImageProcessor.getInterpolatedValue` (ImageProcessor.java 2005-2028).
    fn interpolated_value(&self, x: f64, y: f64) -> f64 {
        let width = self.width as f64;
        let height = self.height as f64;
        if x < 0.0 || x >= width - 1.0 || y < 0.0 || y >= height - 1.0 {
            if x < -1.0 || x >= width || y < -1.0 || y >= height {
                return 0.0;
            }
            return self.interpolated_edge_value(x, y);
        }
        let xbase = x as i32;
        let ybase = y as i32;
        let mut x_fraction = x - xbase as f64;
        let mut y_fraction = y - ybase as f64;
        if x_fraction < 0.0 {
            x_fraction = 0.0;
        }
        if y_fraction < 0.0 {
            y_fraction = 0.0;
        }
        let lower_left = self.pixel_value(xbase, ybase);
        let lower_right = self.pixel_value(xbase + 1, ybase);
        let upper_right = self.pixel_value(xbase + 1, ybase + 1);
        let upper_left = self.pixel_value(xbase, ybase + 1);
        let upper_average = upper_left + x_fraction * (upper_right - upper_left);
        let lower_average = lower_left + x_fraction * (lower_right - lower_left);
        lower_average + y_fraction * (upper_average - lower_average)
    }

    /// `ImageProcessor.getInterpolatedEdgeValue` (ImageProcessor.java
    /// 2083-2099), used for the one-pixel border outside the sample grid.
    fn interpolated_edge_value(&self, x: f64, y: f64) -> f64 {
        let xbase = x as i32;
        let ybase = y as i32;
        let mut x_fraction = x - xbase as f64;
        let mut y_fraction = y - ybase as f64;
        if x_fraction < 0.0 {
            x_fraction = 0.0;
        }
        if y_fraction < 0.0 {
            y_fraction = 0.0;
        }
        let lower_left = self.edge_value(xbase, ybase);
        let lower_right = self.edge_value(xbase + 1, ybase);
        let upper_right = self.edge_value(xbase + 1, ybase + 1);
        let upper_left = self.edge_value(xbase, ybase + 1);
        let upper_average = upper_left + x_fraction * (upper_right - upper_left);
        let lower_average = lower_left + x_fraction * (lower_right - lower_left);
        lower_average + y_fraction * (upper_average - lower_average)
    }

    fn edge_value(&self, x: i32, y: i32) -> f64 {
        let x = x.clamp(0, self.width as i32 - 1);
        let y = y.clamp(0, self.height as i32 - 1);
        self.pixel_value(x, y)
    }

    /// `ImageProcessor.getPixelValue` per plane type (ByteProcessor.java
    /// 313-319, ShortProcessor.java 396-402, FloatProcessor.java 395-400,
    /// ColorProcessor.java 402-414).
    fn pixel_value(&self, x: i32, y: i32) -> f64 {
        let index = (y as u32 * self.width + x as u32) as usize;
        match self.plane() {
            PixelPlane::ColorRgb(pixels) => {
                let c = pixels[index];
                let r = ((c >> 16) & 0xff) as f64;
                let g = ((c >> 8) & 0xff) as f64;
                let b = (c & 0xff) as f64;
                let weight = 1.0 / 3.0;
                ((r * weight + g * weight + b * weight) as f32) as f64
            }
            plane => self.density_value(plane.sample_f64(index)),
        }
    }

    fn finish_measurement(
        &self,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        raw: RawMeasurement,
    ) -> MeasurementSummary {
        let n = raw.pixel_count as f64;
        let area = n * self.calibration.pixel_width * self.calibration.pixel_height;
        let mean = raw.sum / n;
        let std_dev = calculate_std_dev(n, raw.sum, raw.sum2);

        MeasurementSummary {
            pixel_count: raw.pixel_count,
            area,
            mean,
            std_dev,
            min: raw.min,
            max: raw.max,
            // ByteStatistics.java lines 115-116 and 153-154 add +0.5 for the pixel center.
            x_centroid: self.calibration.transform_x(raw.x_centroid),
            y_centroid: self.calibration.transform_y(raw.y_centroid, self.height),
            x_center_of_mass: self.calibration.transform_x(raw.x_center_of_mass),
            y_center_of_mass: self
                .calibration
                .transform_y(raw.y_center_of_mass, self.height),
            roi_x: self.calibration.transform_x(rx as f64),
            roi_y: self.calibration.transform_y(ry as f64, self.height),
            roi_width: (rw as f64) * self.calibration.pixel_width,
            roi_height: (rh as f64) * self.calibration.pixel_height,
            perimeter: self.roi_perimeter(),
            major: 0.0,
            minor: 0.0,
            ellipse_angle: 0.0,
            circularity: 0.0,
            aspect_ratio: 0.0,
            roundness: 0.0,
            solidity: 0.0,
            threshold_range: None,
            int_den: area * mean,
            raw_int_den: raw.raw_sum,
            histogram: raw.histogram,
            mode: raw.mode,
            median: raw.median,
            skewness: raw.skewness,
            kurtosis: raw.kurtosis,
            area_fraction: raw.area_fraction,
            stack_position: self.stack_position(),
            line: None,
            point: None,
            angle: None,
            summary: None,
            label: String::new(),
            measurement_flags: None,
            cells: None,
        }
    }

    fn fit_ellipse(
        &self,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        roi_mask: Option<&RoiMask>,
        limit: Option<ThresholdLevels>,
    ) -> (f64, f64, f64, (f64, f64)) {
        let psize = if ((self.calibration.pixel_width - self.calibration.pixel_height).abs()
            / self.calibration.pixel_width)
            < 0.01
        {
            self.calibration.pixel_width
        } else {
            0.0
        };
        if roi_mask.is_none() && limit.is_none() {
            let mut major = 2.0 * f64::from(rw) / 1.772453851;
            let mut minor = 2.0 * f64::from(rh) / 1.772453851;
            let mut angle = 0.0;
            if major < minor {
                std::mem::swap(&mut major, &mut minor);
                angle = 90.0;
            }
            return (
                major * psize,
                minor * psize,
                angle,
                (f64::from(rx) + f64::from(rw) / 2.0, f64::from(ry) + f64::from(rh) / 2.0),
            );
        }

        // EllipseFitter.java 190-238: sum the ROI mask in local coordinates,
        // including its 1/12 pixel-area correction to the second moments.
        let mut count = 0.0;
        let (mut sx, mut sy, mut sx2, mut sy2, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for y in 0..rh {
            for x in 0..rw {
                let ix = rx + x;
                let iy = ry + y;
                if roi_mask.is_some_and(|m| !m.contains(ix, iy)) {
                    continue;
                }
                if limit.is_some_and(|t| {
                    let value = self.pixel_value(ix as i32, iy as i32);
                    value < t.lower || value > t.upper
                }) {
                    continue;
                }
                let x = f64::from(x);
                let y = f64::from(y);
                count += 1.0;
                sx += x;
                sy += y;
                sx2 += x * x;
                sy2 += y * y;
                sxy += x * y;
            }
        }
        if count == 0.0 {
            return (0.0, 0.0, 0.0, (f64::from(rx) + 0.5, f64::from(ry) + 0.5));
        }
        sx2 += 0.08333333 * count;
        sy2 += 0.08333333 * count;
        let xm = sx / count;
        let ym = sy / count;
        let u20 = sx2 / count - xm * xm;
        let u02 = sy2 / count - ym * ym;
        let u11 = sxy / count - xm * ym;
        let m4 = (4.0 * (u02 * u20 - u11 * u11).abs()).max(0.000001);
        let mut a11 = u02 / m4;
        let a12 = u11 / m4;
        let mut a22 = u20 / m4;
        let mut delta = a11 - a22;
        if delta == 0.0 {
            delta = 0.000001;
        }
        let mut theta = 0.5 * (2.0 * a12 / delta).atan();
        if theta < 0.0 {
            theta += 1.5707963267949;
        }
        if a12 > 0.0 {
            theta += 1.5707963267949;
        } else if a12 == 0.0 {
            if a22 > a11 {
                theta = 0.0;
                std::mem::swap(&mut a22, &mut a11);
            } else if a11 != a22 {
                theta = 1.5707963267949;
            }
        }
        let sin = if theta.sin() == 0.0 { 0.000001 } else { theta.sin() };
        let z = a12 * theta.cos() / sin;
        let mut major = (1.0 / (a22 + z).abs()).sqrt();
        let mut minor = (1.0 / (a11 - z).abs()).sqrt();
        let scale = (count / (std::f64::consts::PI * major * minor)).sqrt();
        major *= scale * 2.0;
        minor *= scale * 2.0;
        let mut angle = 180.0 * theta / std::f64::consts::PI;
        if angle == 180.0 {
            angle = 0.0;
        }
        if major < minor {
            std::mem::swap(&mut major, &mut minor);
        }
        (major * psize, minor * psize, angle, (f64::from(rx) + xm + 0.5, f64::from(ry) + ym + 0.5))
    }

    fn populate_shape_descriptors(&self, summary: &mut MeasurementSummary, config: MeasurementConfig) {
        if !config.contains(MeasurementFlags::SHAPE_DESCRIPTORS) {
            return;
        }
        let perimeter = summary.perimeter;
        summary.circularity = if perimeter == 0.0 {
            0.0
        } else {
            (4.0 * std::f64::consts::PI * summary.area / (perimeter * perimeter)).min(1.0)
        };
        if self.roi.as_ref().is_some_and(|roi| !roi.is_area()) {
            summary.solidity = f64::NAN;
            return;
        }
        summary.aspect_ratio = summary.major / summary.minor;
        summary.roundness = 4.0 * summary.area
            / (std::f64::consts::PI * summary.major * summary.major);
        let convex_area = match &self.roi {
            None => summary.pixel_count as f64,
            Some(Roi::Rect(rect)) => f64::from(rect.width) * f64::from(rect.height),
            Some(Roi::Shape(s)) => convex_hull_area(&s.contours.iter().flat_map(|p| p.xpoints.iter().copied().zip(p.ypoints.iter().copied())).collect::<Vec<_>>()),
            Some(Roi::Polygon(poly)) => {
                convex_hull_area(&poly.xpoints.iter().copied().zip(poly.ypoints.iter().copied()).collect::<Vec<_>>())
            }
            Some(Roi::Oval(oval)) => oval_convex_area(*oval),
            Some(Roi::Line(_) | Roi::Polyline(_) | Roi::Point(_) | Roi::Angle(_)) => unreachable!(),
        };
        summary.solidity = summary.pixel_count as f64 / convex_area;
    }

    fn measurement_threshold_range(&self, config: MeasurementConfig) -> Option<ThresholdLevels> {
        if !config.contains(MeasurementFlags::LIMIT) {
            return None;
        }
        let range = match self.plane() {
            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } => self.threshold.map_or(
                ThresholdLevels { lower: 0.0, upper: 255.0 },
                |levels| ThresholdLevels {
                    lower: (levels.lower as i64).clamp(0, 255) as f64,
                    upper: (levels.upper as i64).clamp(0, 255) as f64,
                },
            ),
            PixelPlane::Gray16(_) => self.threshold.map_or(
                ThresholdLevels { lower: 0.0, upper: 65535.0 },
                |levels| ThresholdLevels {
                    lower: (levels.lower as i64).clamp(0, 65535) as f64,
                    upper: (levels.upper as i64).clamp(0, 65535) as f64,
                },
            ),
            PixelPlane::Gray32(_) => self.threshold.unwrap_or(ThresholdLevels {
                lower: -f32::MAX as f64,
                upper: f32::MAX as f64,
            }),
            PixelPlane::ColorRgb(_) => return None,
        };
        Some(range)
    }

    /// `Analyzer.saveResults` uses `roi.getLength()` for selections and raw
    /// image dimensions when there is no ROI (Analyzer.java 556-562).
    fn roi_perimeter(&self) -> f64 {
        let pw = self.calibration.pixel_width;
        let ph = self.calibration.pixel_height;
        match &self.roi {
            None => 2.0 * f64::from(self.width) + 2.0 * f64::from(self.height),
            Some(Roi::Rect(rect)) => {
                2.0 * f64::from(rect.width) * pw + 2.0 * f64::from(rect.height) * ph
            }
            Some(Roi::Oval(oval)) => {
                // OvalRoi.getLength uses Ramanujan's approximation.
                let a = 0.5 * f64::from(oval.width) * pw;
                let b = 0.5 * f64::from(oval.height) * ph;
                std::f64::consts::PI
                    * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt())
            }
            Some(Roi::Shape(s)) => s.contours.iter().map(|p| polygon_perimeter(p,pw,ph)).sum(),
            Some(Roi::Polygon(poly)) => polygon_perimeter(poly, pw, ph),
            Some(Roi::Point(_)) => 0.0,
            Some(Roi::Angle(a)) => a
                .points
                .windows(2)
                .map(|p| {
                    ((f64::from(p[1].0) - f64::from(p[0].0)) * pw)
                        .hypot((f64::from(p[1].1) - f64::from(p[0].1)) * ph)
                })
                .sum(),
            Some(Roi::Line(line)) => {
                let dx = f64::from(line.x2 - line.x1) * pw;
                let dy = f64::from(line.y2 - line.y1) * ph;
                dx.hypot(dy)
            }
            Some(Roi::Polyline(poly)) => poly.length(pw, ph),
        }
    }

    /// `Analyzer.saveResults` stack-position branch (Analyzer.java 660-686).
    fn stack_position(&self) -> StackPosition {
        if self.is_hyperstack() {
            let [channel, slice, frame] = self
                .convert_index_to_position(self.current_slice as i32)
                .unwrap_or([1, 1, 1]);
            StackPosition {
                channel: (self.n_channels > 1).then_some(channel),
                slice: (self.n_slices > 1).then_some(slice),
                frame: (self.n_frames > 1).then_some(frame),
            }
        } else {
            // A plain stack (or a single image) reports the raw slice index.
            StackPosition {
                channel: None,
                slice: Some(self.current_slice),
                frame: None,
            }
        }
    }

    /// ByteStatistics.java: `ip.getHistogram()` is the 256-bin ROI histogram,
    /// and ImageStatistics.getRawStatistics reads mean, std dev, mode and
    /// median back out of that histogram.
    fn measure_byte_like(
        &self,
        pixels: &[u8],
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mask: Option<&RoiMask>,
        threshold: Option<ThresholdLevels>,
        limit: Option<ThresholdLevels>,
    ) -> RawMeasurement {
        let mut histogram = vec![0u64; 256];
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                histogram[pixels[base + offset] as usize] += 1;
            }
        }

        // ByteProcessor.setThreshold clamps the stored levels to 0..255
        // (ByteProcessor.java 480-486); ByteStatistics then truncates them
        // with `(int)` (ByteStatistics.java 28-29).
        let (min_bin, max_bin) = match limit {
            None => (0, 255),
            Some(levels) => (
                (levels.lower as i64).clamp(0, 255) as usize,
                (levels.upper as i64).clamp(0, 255) as usize,
            ),
        };
        let pixel_count: u64 = if min_bin <= max_bin {
            histogram[min_bin..=max_bin].iter().sum()
        } else {
            0
        };
        let (min, max) = if pixel_count == 0 {
            (f64::NAN, f64::NAN)
        } else {
            raw_min_max(&histogram, min_bin, max_bin)
        };
        let mode = mode_in_range(&histogram, min_bin, max_bin);
        let mut raw_sum = 0.0;
        let mut calibrated_range = (f64::INFINITY, f64::NEG_INFINITY);
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        if min_bin <= max_bin {
            for (i, &count) in histogram[min_bin..=max_bin].iter().enumerate() {
                if count == 0 { continue; }
                raw_sum += (min_bin + i) as f64 * count as f64;
                let value = self.density_value((min_bin + i) as f64);
                calibrated_range.0 = calibrated_range.0.min(value);
                calibrated_range.1 = calibrated_range.1.max(value);
                sum += value * count as f64;
                sum2 += (value * value) * count as f64;
            }
        }
        let mean = sum / pixel_count as f64;
        let median = median_from_hist(&histogram, min_bin, max_bin, pixel_count);
        let area_fraction = area_fraction_from_histogram(&histogram, threshold);
        let accept = |v: f64| v >= min_bin as f64 && v <= max_bin as f64;
        let (skewness, kurtosis, x_center_of_mass, y_center_of_mass) = self.raw_moments(
            rx,
            ry,
            rw,
            rh,
            mean,
            |idx| pixels[idx] as f64,
            true,
            |v| accept(v),
            mask,
        );
        let (x_centroid, y_centroid) =
            self.raw_centroid(rx, ry, rw, rh, |idx| pixels[idx] as f64, |v| accept(v), mask);

        let (min,max) = if self.density.is_some() && pixel_count > 0 {
            calibrated_range
        } else { (min,max) };
        RawMeasurement {
            raw_sum,
            histogram,
            pixel_count,
            sum,
            sum2,
            min,
            max,
            mode: self.density_value(mode as f64),
            median: self.density_value(median),
            skewness,
            kurtosis,
            x_centroid,
            y_centroid,
            x_center_of_mass,
            y_center_of_mass,
            area_fraction,
        }
    }

    /// ShortStatistics.java: min/max, median and the displayed mode come from
    /// the ROI histogram. For small selections ShortStatistics uses
    /// ShortProcessor.getHistogram2, whose length is max(256, bboxMax+1) and
    /// whose bbox scan ignores the mask (ShortProcessor.java lines 1069-1123).
    /// An all-false mask therefore reports min=length-1 rather than 65535.
    fn measure_short(
        &self,
        pixels: &[u16],
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mask: Option<&RoiMask>,
        threshold: Option<ThresholdLevels>,
        limit: Option<ThresholdLevels>,
    ) -> RawMeasurement {
        let mut histogram = vec![0u64; 65536];
        let mut bbox_max = 0u16;
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                let value = pixels[base + offset];
                if value > bbox_max {
                    bbox_max = value;
                }
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                histogram[value as usize] += 1;
            }
        }

        // ShortStatistics only takes the getHistogram2 shortcut for ROIs
        // smaller than 250,000 pixels (ShortStatistics.java lines 35-37).
        let hist_len = if (rw as u64) * (rh as u64) < 250_000 {
            (bbox_max as usize + 1).max(256)
        } else {
            65536
        };
        // ShortStatistics.java 30-39 truncates the threshold with `(int)` and
        // clips only the upper bound to the histogram length.
        let (min_threshold, max_threshold) = match limit {
            None => (0i64, hist_len as i64 - 1),
            Some(levels) => (
                levels.lower as i64,
                (levels.upper as i64).min(hist_len as i64 - 1),
            ),
        };
        let (min_bin, max_bin) = short_raw_min_max(
            &histogram,
            min_threshold,
            max_threshold,
            hist_len,
        );
        let in_range = min_bin <= max_bin;
        let pixel_count: u64 = if in_range {
            histogram[min_bin..=max_bin].iter().sum()
        } else {
            0
        };
        let mode = mode_in_range(&histogram, min_bin, max_bin);
        let mut calibrated_range = (f64::INFINITY, f64::NEG_INFINITY);
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        // ShortStatistics.getStatistics accumulates over the occupied raw range.
        if in_range {
            for (i, &count) in histogram[min_bin..=max_bin].iter().enumerate() {
                if count == 0 { continue; }
                let value = self.density_value((min_bin + i) as f64);
                calibrated_range.0 = calibrated_range.0.min(value);
                calibrated_range.1 = calibrated_range.1.max(value);
                sum += value * count as f64;
                sum2 += (value * value) * count as f64;
            }
        }
        let mean = sum / pixel_count as f64;
        let median = median_from_hist(
            &histogram,
            min_threshold.max(0) as usize,
            max_threshold.max(0) as usize,
            pixel_count,
        );
        let area_fraction = area_fraction_from_histogram(&histogram, threshold);
        let accept = |v: f64| {
            v >= min_threshold as f64 && v <= max_threshold as f64
        };
        let (skewness, kurtosis, x_center_of_mass, y_center_of_mass) = self.raw_moments(
            rx,
            ry,
            rw,
            rh,
            mean,
            |idx| pixels[idx] as f64,
            false,
            |v| accept(v),
            mask,
        );
        let (x_centroid, y_centroid) =
            self.raw_centroid(rx, ry, rw, rh, |idx| pixels[idx] as f64, |v| accept(v), mask);

        // ShortStatistics reports the raw bin indices from getRawMinAndMax even
        // when the threshold range is empty (min/max are not NaN there).
        let (min, max) = (min_bin as f64, max_bin as f64);
        let (min,max) = if self.density.is_some() && pixel_count > 0 {
            calibrated_range
        } else { (min,max) };
        RawMeasurement {
            // ShortStatistics.java:118 uses the calibrated mean for umean.
            raw_sum: pixel_count as f64 * mean,
            histogram,
            pixel_count,
            sum,
            sum2,
            min,
            max,
            mode: self.density_value(mode as f64),
            median: self.density_value(median),
            skewness,
            kurtosis,
            x_centroid,
            y_centroid,
            x_center_of_mass,
            y_center_of_mass,
            area_fraction,
        }
    }

    /// FloatStatistics.java: 256 bins spanning the ROI min..max. Pixels outside
    /// that range (including NaN) do not contribute to pixelCount or the bins.
    fn measure_float(
        &self,
        pixels: &[f32],
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mask: Option<&RoiMask>,
        threshold: Option<ThresholdLevels>,
        limit: Option<ThresholdLevels>,
    ) -> RawMeasurement {
        // FloatStatistics.java 25-31: with LIMIT the stored double threshold is
        // used verbatim; otherwise the full ±Float.MAX_VALUE range applies.
        let (min_threshold, max_threshold) = limit.map_or(
            (-(f32::MAX as f64), f32::MAX as f64),
            |levels| (levels.lower, levels.upper),
        );

        let mut roi_min = f64::MAX;
        let mut roi_max = -f64::MAX;
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let v = pixels[base + offset] as f64;
                if v >= min_threshold && v <= max_threshold {
                    if v < roi_min {
                        roi_min = v;
                    }
                    if v > roi_max {
                        roi_max = v;
                    }
                }
            }
        }

        let min = roi_min;
        let max = roi_max;
        let hist_min = min;
        let hist_max = max;
        let bin_size = (hist_max - hist_min) / 256.0;
        let scale = 256.0 / (hist_max - hist_min);

        let mut histogram = vec![0u64; 256];
        let mut pixel_count = 0u64;
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let v = pixels[base + offset] as f64;
                if v >= min_threshold && v <= max_threshold && v >= hist_min && v <= hist_max {
                    pixel_count += 1;
                    sum += v;
                    sum2 += v * v;
                    let mut index = (scale * (v - hist_min)) as i32;
                    if index >= 256 {
                        index = 255;
                    }
                    histogram[index as usize] += 1;
                }
            }
        }

        let mean = sum / pixel_count as f64;
        let (mode_index, _) = mode_from_hist(&histogram);
        let mut mode = hist_min + mode_index as f64 * bin_size;
        // FloatStatistics.getMode adds half a bin when the bins are not unit-sized.
        if bin_size != 1.0 {
            mode += bin_size / 2.0;
        }

        let mut sorted = Vec::with_capacity(pixel_count as usize);
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let v = pixels[base + offset];
                let vf = v as f64;
                if vf >= min_threshold && vf <= max_threshold {
                    sorted.push(v);
                }
            }
        }
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = if pixel_count == 0 {
            f64::NAN
        } else if sorted.len() % 2 == 0 {
            let middle = sorted.len() / 2;
            // FloatStatistics.getMedian averages in float, not double arithmetic.
            ((sorted[middle - 1] + sorted[middle]) / 2.0_f32) as f64
        } else {
            sorted[sorted.len() / 2] as f64
        };

        let (skewness, kurtosis, x_center_of_mass, y_center_of_mass) = self.raw_moments(
            rx,
            ry,
            rw,
            rh,
            mean,
            |idx| pixels[idx] as f64,
            true,
            |v| v >= min_threshold && v <= max_threshold,
            mask,
        );
        // FloatStatistics.getCentroid also skips NaN and infinities.
        let (x_centroid, y_centroid) = self.raw_centroid(
            rx,
            ry,
            rw,
            rh,
            |idx| pixels[idx] as f64,
            |v| v >= min_threshold && v <= max_threshold,
            mask,
        );
        let area_fraction = self.area_fraction_float(pixels, rx, ry, rw, rh, mask, threshold);

        RawMeasurement {
            raw_sum: sum,
            histogram,
            pixel_count,
            sum,
            sum2,
            min,
            max,
            mode,
            median,
            skewness,
            kurtosis,
            x_centroid,
            y_centroid,
            x_center_of_mass,
            y_center_of_mass,
            area_fraction,
        }
    }

    /// ColorStatistics.java: mean/min/max/mode/median come from the rounded
    /// luminance histogram, while moments use ColorProcessor.getPixelValue,
    /// which is an unrounded weighted average cast to float.
    fn measure_rgb(
        &self,
        pixels: &[u32],
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mask: Option<&RoiMask>,
    ) -> RawMeasurement {
        let mut histogram = vec![0u64; 256];
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                histogram[luminance_bin(pixels[base + offset])] += 1;
            }
        }

        let pixel_count: u64 = histogram.iter().sum();
        let (min, max) = raw_min_max(&histogram, 0, 255);
        let (mode, _) = mode_from_hist(&histogram);
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        for (i, &count) in histogram.iter().enumerate() {
            let value = i as f64;
            sum += value * count as f64;
            sum2 += (value * value) * count as f64;
        }
        let mean = sum / pixel_count as f64;
        let median = median_from_hist(&histogram, 0, 255, pixel_count);
        let (skewness, kurtosis, x_center_of_mass, y_center_of_mass) = self.raw_moments(
            rx,
            ry,
            rw,
            rh,
            mean,
            |idx| {
                let c = pixels[idx];
                let r = ((c >> 16) & 0xff) as f64;
                let g = ((c >> 8) & 0xff) as f64;
                let b = (c & 0xff) as f64;
                let weight = 1.0 / 3.0;
                ((r * weight + g * weight + b * weight) as f32) as f64
            },
            false,
            |_| true,
            mask,
        );
        let (x_centroid, y_centroid) =
            self.raw_centroid(rx, ry, rw, rh, |idx| pixels[idx] as f64, |_| true, mask);

        RawMeasurement {
            raw_sum: sum,
            histogram,
            pixel_count,
            sum,
            sum2,
            min,
            max,
            mode: mode as f64,
            median,
            skewness,
            kurtosis,
            x_centroid,
            y_centroid,
            x_center_of_mass,
            y_center_of_mass,
            // ColorStatistics never calls calculateAreaFraction.
            area_fraction: 0.0,
        }
    }

    /// `FloatStatistics.calculateAreaFraction` (FloatStatistics.java 200-226).
    /// The threshold comparison is done in float, and NaN samples count as
    /// non-zero because `NaN != 0f` is true in Java.
    fn area_fraction_float(
        &self,
        pixels: &[f32],
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mask: Option<&RoiMask>,
        threshold: Option<ThresholdLevels>,
    ) -> f64 {
        let (lower, upper) = threshold.map_or((0.0, 0.0), |levels| {
            (levels.lower as f32, levels.upper as f32)
        });
        let mut sum = 0u64;
        let mut total = 0u64;
        for y in ry..(ry + rh) {
            let base = (y * self.width + rx) as usize;
            for offset in 0..rw as usize {
                let x = rx + offset as u32;
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let value = pixels[base + offset];
                total += 1;
                let counted = match threshold {
                    None => value != 0.0,
                    Some(_) => value >= lower && value <= upper,
                };
                if counted {
                    sum += 1;
                }
            }
        }
        sum as f64 * 100.0 / total as f64
    }

    fn raw_centroid<F, P>(
        &self,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        value_at: F,
        accept: P,
        mask: Option<&RoiMask>,
    ) -> (f64, f64)
    where
        F: Fn(usize) -> f64,
        P: Fn(f64) -> bool,
    {
        let mut count = 0u64;
        let mut xsum = 0.0;
        let mut ysum = 0.0;
        for y in ry..(ry + rh) {
            for x in rx..(rx + rw) {
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let idx = (y * self.width + x) as usize;
                if accept(value_at(idx)) {
                    count += 1;
                    xsum += x as f64;
                    ysum += y as f64;
                }
            }
        }
        (xsum / count as f64 + 0.5, ysum / count as f64 + 0.5)
    }

    fn raw_moments<F, P>(
        &self,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        mean: f64,
        value_at: F,
        add_java_min: bool,
        accept: P,
        mask: Option<&RoiMask>,
    ) -> (f64, f64, f64, f64)
    where
        F: Fn(usize) -> f64,
        P: Fn(f64) -> bool,
    {
        let mut sum1 = 0.0;
        let mut sum2 = 0.0;
        let mut sum3 = 0.0;
        let mut sum4 = 0.0;
        let mut xsum = 0.0;
        let mut ysum = 0.0;
        let mut count = 0u64;
        for y in ry..(ry + rh) {
            for x in rx..(rx + rw) {
                if mask.is_some_and(|m| !m.contains(x, y)) {
                    continue;
                }
                let idx = (y * self.width + x) as usize;
                let mut v = value_at(idx);
                if self.density.is_some() {
                    if !accept(v) { continue; }
                    v = self.density_value(v);
                }
                if add_java_min {
                    // ByteStatistics.java line 135 / FloatStatistics.java line 145:
                    // Double.MIN_VALUE keeps a zero pixel's moment weight non-zero.
                    v += f64::from_bits(1);
                }
                if self.density.is_none() && !accept(v) {
                    continue;
                }
                count += 1;
                let v2 = v * v;
                sum1 += v;
                sum2 += v2;
                sum3 += v * v2;
                sum4 += v2 * v2;
                xsum += x as f64 * v;
                ysum += y as f64 * v;
            }
        }
        finish_moments(count as f64, mean, sum1, sum2, sum3, sum4, xsum, ysum)
    }
}

/// `ImageProcessor.flipHorizontal` (ImageProcessor.java 1659-1668): swap the
/// columns of the processor ROI, leaving the middle column of an odd-width ROI
/// in place.
fn flip_plane_horizontal(
    plane: &mut PixelPlane,
    width: u32,
    _height: u32,
    (rx, ry, rw, rh): (u32, u32, u32, u32),
) {
    let width = width as usize;
    let (rx, ry, rw, rh) = (rx as usize, ry as usize, rw as usize, rh as usize);
    let mut swap = |a: usize, b: usize| {
        for y in ry..ry + rh {
            let row = y * width;
            plane.swap_pixels(row + a, row + b);
        }
    };
    for x in 0..rw / 2 {
        swap(rx + x, rx + rw - x - 1);
    }
}

/// `flipVertical` on every processor type (ByteProcessor.java 1122-1134,
/// ShortProcessor.java 806-818, FloatProcessor.java 727-739,
/// ColorProcessor.java 1090-1102): swap the rows of the processor ROI.
fn flip_plane_vertical(
    plane: &mut PixelPlane,
    width: u32,
    _height: u32,
    (rx, ry, rw, rh): (u32, u32, u32, u32),
) {
    let width = width as usize;
    let (rx, ry, rw, rh) = (rx as usize, ry as usize, rw as usize, rh as usize);
    for y in 0..rh / 2 {
        let top = (ry + y) * width;
        let bottom = (ry + rh - y - 1) * width;
        for x in rx..rx + rw {
            plane.swap_pixels(top + x, bottom + x);
        }
    }
}

/// `ImageProcessor.rotateRight`/`rotateLeft` (ImageProcessor.java 1672-1699).
/// The rotation covers the whole processor, not the ROI, and returns a new
/// plane of size `height x width`.
fn rotate_plane_90(
    plane: &PixelPlane,
    width: u32,
    height: u32,
    clockwise: bool,
) -> PixelPlane {
    let (width, height) = (width as usize, height as usize);
    let mut out = plane.empty_like(height * width);
    for row in 0..height {
        for col in 0..width {
            // rotateRight puts row `row` into column `height-row-1`; rotateLeft
            // reverses the row into column `row`.
            let (x, y) = if clockwise {
                (height - row - 1, col)
            } else {
                (row, width - col - 1)
            };
            out.copy_pixel_from(plane, row * width + col, y * height + x);
        }
    }
    out
}

fn crop_rows<T: Copy>(
    src: &[T],
    source_width: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> Vec<T> {
    let mut out = Vec::with_capacity(width * height);
    for row in 0..height {
        let start = (y + row) * source_width + x;
        out.extend_from_slice(&src[start..start + width]);
    }
    out
}

fn crop_plane(
    plane: &PixelPlane,
    source_width: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> PixelPlane {
    let source_width = source_width as usize;
    let (x, y, width, height) = (x as usize, y as usize, width as usize, height as usize);
    match plane {
        PixelPlane::Gray8(pixels) => PixelPlane::Gray8(crop_rows(
            pixels,
            source_width,
            x,
            y,
            width,
            height,
        )),
        PixelPlane::Color256 { pixels, lut } => PixelPlane::Color256 {
            pixels: crop_rows(pixels, source_width, x, y, width, height),
            lut: lut.clone(),
        },
        PixelPlane::Gray16(pixels) => PixelPlane::Gray16(crop_rows(
            pixels,
            source_width,
            x,
            y,
            width,
            height,
        )),
        PixelPlane::Gray32(pixels) => PixelPlane::Gray32(crop_rows(
            pixels,
            source_width,
            x,
            y,
            width,
            height,
        )),
        PixelPlane::ColorRgb(pixels) => PixelPlane::ColorRgb(crop_rows(
            pixels,
            source_width,
            x,
            y,
            width,
            height,
        )),
    }
}

struct RawMeasurement {
    raw_sum: f64,
    histogram: Vec<u64>,
    pixel_count: u64,
    sum: f64,
    sum2: f64,
    min: f64,
    max: f64,
    mode: f64,
    median: f64,
    skewness: f64,
    kurtosis: f64,
    x_centroid: f64,
    y_centroid: f64,
    x_center_of_mass: f64,
    y_center_of_mass: f64,
    area_fraction: f64,
}

fn luminance_bin(pixel: u32) -> usize {
    let r = ((pixel >> 16) & 0xff) as f64;
    let g = ((pixel >> 8) & 0xff) as f64;
    let b = (pixel & 0xff) as f64;
    let weight = 1.0 / 3.0;
    // ColorProcessor.getHistogram casts the rounded weighted average to int.
    (r * weight + g * weight + b * weight + 0.5) as usize
}

fn raw_min_max(histogram: &[u64], min_threshold: usize, max_threshold: usize) -> (f64, f64) {
    let mut min = min_threshold;
    if min < histogram.len() {
        // ImageStatistics/ShortStatistics stop at the last usable bin index,
        // which is maxThreshold for the truncated getHistogram2 histogram.
        while histogram[min] == 0 && min < max_threshold {
            min += 1;
        }
    }
    let mut max = max_threshold;
    while histogram[max] == 0 && max > 0 {
        max -= 1;
    }
    (min as f64, max as f64)
}

/// `ShortStatistics.getRawMinAndMax` (ShortStatistics.java 66-77). The scan
/// starts at the truncated threshold and, unlike `raw_min_max`, may walk the
/// lower bound past the histogram length when the threshold excludes every
/// pixel (the caller then reports an empty range).
fn short_raw_min_max(
    histogram: &[u64],
    min_threshold: i64,
    max_threshold: i64,
    hist_len: usize,
) -> (usize, usize) {
    let hist_len = hist_len as i64;
    let mut min = min_threshold;
    if min >= 0 && min < hist_len {
        while histogram[min as usize] == 0 && min < hist_len - 1 {
            min += 1;
        }
    }
    let mut max = max_threshold;
    while max > 0 && histogram[max as usize] == 0 {
        max -= 1;
    }
    (min.max(0) as usize, max.max(0) as usize)
}

/// `dmode` from the restricted `ImageStatistics` accumulation loop: the first
/// value with the highest count, or 0 when the range is empty
/// (ImageStatistics.java 129-132, ShortStatistics.java 101-106).
fn mode_in_range(histogram: &[u64], min: usize, max: usize) -> usize {
    let mut max_count = 0u64;
    let mut mode = 0usize;
    if min <= max && max < histogram.len() {
        for (i, &count) in histogram[min..=max].iter().enumerate() {
            if count > max_count {
                max_count = count;
                mode = min + i;
            }
        }
    }
    mode
}

fn mode_from_hist(histogram: &[u64]) -> (usize, u64) {
    let mut max_count = 0u64;
    let mut mode = 0usize;
    for (i, &count) in histogram.iter().enumerate() {
        if count > max_count {
            max_count = count;
            mode = i;
        }
    }
    (mode, max_count)
}

fn median_from_hist(histogram: &[u64], first: usize, last: usize, pixel_count: u64) -> f64 {
    if pixel_count == 0 || last > histogram.len() {
        return f64::NAN;
    }
    let half_count = pixel_count as f64 / 2.0;
    let mut sum = 0u64;
    let mut i = first;
    loop {
        sum += histogram[i];
        if !((sum as f64) <= half_count && i < last) {
            break;
        }
        i += 1;
    }
    i as f64
}

fn calculate_std_dev(n: f64, sum: f64, sum2: f64) -> f64 {
    if n > 0.0 {
        let mut std_dev = (n * sum2 - sum * sum) / n;
        if std_dev > 0.0 {
            std_dev = (std_dev / (n - 1.0)).sqrt();
        } else {
            std_dev = 0.0;
        }
        std_dev
    } else {
        0.0
    }
}

/// Java's `Math.round(double)` is `floor(x+0.5)`, unlike Rust's
/// round-half-away-from-zero.
fn java_round(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

/// `ImageStatistics.calculateAreaFraction` (ImageStatistics.java 276-293) for
/// the 8-bit and 16-bit histogram paths. Without a threshold the numerator is
/// every non-zero bin; with one it is the bins inside `[round(min), round(max)]`.
fn area_fraction_from_histogram(histogram: &[u64], threshold: Option<ThresholdLevels>) -> f64 {
    let total: u64 = histogram.iter().sum();
    let sum = match threshold {
        None => total.saturating_sub(histogram.first().copied().unwrap_or(0)),
        Some(levels) => {
            let lower = java_round(levels.lower);
            let upper = java_round(levels.upper);
            histogram
                .iter()
                .enumerate()
                .filter(|(index, _)| {
                    let value = *index as i64;
                    value >= lower && value <= upper
                })
                .map(|(_, count)| *count)
                .sum()
        }
    };
    sum as f64 * 100.0 / total as f64
}

fn finish_moments(
    n: f64,
    mean: f64,
    sum1: f64,
    sum2: f64,
    sum3: f64,
    sum4: f64,
    xsum: f64,
    ysum: f64,
) -> (f64, f64, f64, f64) {
    let mean2 = mean * mean;
    let variance = sum2 / n - mean2;
    let s_deviation = variance.sqrt();
    let skewness = ((sum3 - 3.0 * mean * sum2) / n + 2.0 * mean * mean2) / (variance * s_deviation);
    let kurtosis = (((sum4 - 4.0 * mean * sum3 + 6.0 * mean2 * sum2) / n - 3.0 * mean2 * mean2)
        / (variance * variance))
        - 3.0;
    (skewness, kurtosis, xsum / sum1 + 0.5, ysum / sum1 + 0.5)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LineMeasurement {
    /// Calibrated endpoint distance (`Line.getLength`).
    pub length: f64,
    /// Degrees between the line and a horizontal axis (`Roi.getFloatAngle`).
    pub angle: f64,
    /// `true` only for straight lines: `Analyzer.saveResults` writes the
    /// Angle column for `Roi.LINE` alone (Analyzer.java 692-697), and no
    /// polyline row carries an Angle cell.
    #[serde(default = "default_true")]
    pub show_angle: bool,
}

fn default_true() -> bool {
    true
}

/// Bit flags from `ij.measure.Measurements` (original_imagej/ij/measure/
/// Measurements.java lines 4-10). `SHAPE_DESCRIPTORS` and `CIRCULARITY`
/// intentionally share the same bit, exactly as in ImageJ 1.54u.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasurementFlags;

impl MeasurementFlags {
    pub const AREA: u32 = 1;
    pub const MEAN: u32 = 2;
    pub const STD_DEV: u32 = 4;
    pub const MODE: u32 = 8;
    pub const MIN_MAX: u32 = 16;
    pub const CENTROID: u32 = 32;
    pub const CENTER_OF_MASS: u32 = 64;
    pub const PERIMETER: u32 = 128;
    pub const LIMIT: u32 = 256;
    pub const RECT: u32 = 512;
    pub const LABELS: u32 = 1024;
    pub const ELLIPSE: u32 = 2048;
    pub const INVERT_Y: u32 = 4096;
    pub const CIRCULARITY: u32 = 8192;
    pub const SHAPE_DESCRIPTORS: u32 = 8192;
    pub const FERET: u32 = 16384;
    pub const INTEGRATED_DENSITY: u32 = 0x8000;
    pub const MEDIAN: u32 = 0x10000;
    pub const SKEWNESS: u32 = 0x20000;
    pub const KURTOSIS: u32 = 0x40000;
    pub const AREA_FRACTION: u32 = 0x80000;
    pub const SLICE: u32 = 0x100000;
    pub const STACK_POSITION: u32 = 0x100000;
    pub const SCIENTIFIC_NOTATION: u32 = 0x200000;
    pub const ADD_TO_OVERLAY: u32 = 0x400000;
    pub const NAN_EMPTY_CELLS: u32 = 0x800000;

    /// `Measurements.ALL_STATS` (Measurements.java lines 16-19).
    pub const ALL_STATS: u32 = Self::AREA
        + Self::MEAN
        + Self::STD_DEV
        + Self::MODE
        + Self::MIN_MAX
        + Self::CENTROID
        + Self::CENTER_OF_MASS
        + Self::PERIMETER
        + Self::RECT
        + Self::ELLIPSE
        + Self::SHAPE_DESCRIPTORS
        + Self::FERET
        + Self::INTEGRATED_DENSITY
        + Self::MEDIAN
        + Self::SKEWNESS
        + Self::KURTOSIS
        + Self::AREA_FRACTION;
}

/// State of `Analyze > Set Measurements...`: the `Measurements` bit flags and
/// the decimal-place count. The default matches ImageJ's startup state
/// (Analyzer.java line 42: Area, Mean and Min/Max at three decimals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasurementConfig {
    pub flags: u32,
    pub precision: u8,
}

impl Default for MeasurementConfig {
    fn default() -> Self {
        Self {
            flags: MeasurementFlags::AREA | MeasurementFlags::MEAN | MeasurementFlags::MIN_MAX,
            precision: 3,
        }
    }
}

impl MeasurementConfig {
    pub fn contains(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

/// Values `Analyzer.saveResults` writes to the `Ch`, `Slice` and `Frame`
/// columns (Analyzer.java lines 660-686). `None` means ImageJ omits that
/// column for this row, either because the dimension is 1 or because the
/// image is not a hyperstack.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackPosition {
    pub channel: Option<u32>,
    pub slice: Option<u32>,
    pub frame: Option<u32>,
}

/// One row appended by `Analyze > Summarize` (Analyzer.java 888-927): the row
/// label and the explicit cells `ResultsTable.setValue` writes. Summary rows
/// are not image measurements, so they carry no pixel statistics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SummaryRow {
    /// `Mean`, `SD`, `Min` or `Max` (Analyzer.java 916-919). This is the row's
    /// identity and survives `disableRowLabels`; the label cell it shows lives
    /// in [`MeasurementSummary::label`].
    pub label: String,
    /// Cells indexed by [`RESULT_HEADINGS`]. `None` leaves a column that was
    /// not in the table when `summarize` ran.
    pub cells: Vec<Option<f64>>,
}

impl SummaryRow {
    /// The cell for `heading` in [`RESULT_HEADINGS`] order, or `None` when the
    /// column was absent from the table when `summarize` ran.
    pub fn cell(&self, heading: &str) -> Option<f64> {
        let column = RESULT_HEADINGS.iter().position(|name| *name == heading)?;
        self.cells.get(column).copied().flatten()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeasurementSummary {
    pub pixel_count: u64,
    pub area: f64,
    pub mean: f64,
    pub std_dev: f64,
    pub min: f64,
    pub max: f64,
    pub x_centroid: f64,
    pub y_centroid: f64,
    pub x_center_of_mass: f64,
    pub y_center_of_mass: f64,
    pub roi_x: f64,
    pub roi_y: f64,
    pub roi_width: f64,
    pub roi_height: f64,
    /// `Roi.getLength()` as written to the `Perim.` column.
    #[serde(default)]
    pub perimeter: f64,
    #[serde(default)]
    pub major: f64,
    #[serde(default)]
    pub minor: f64,
    #[serde(default)]
    pub ellipse_angle: f64,
    #[serde(default)]
    pub circularity: f64,
    #[serde(default)]
    pub aspect_ratio: f64,
    #[serde(default)]
    pub roundness: f64,
    #[serde(default)]
    pub solidity: f64,
    /// Threshold bounds written as `MinThr`/`MaxThr` when LIMIT is selected.
    #[serde(default)]
    pub threshold_range: Option<ThresholdLevels>,
    pub int_den: f64,
    pub raw_int_den: f64,
    /// ROI histogram: 256 bins for 8-bit, RGB and 32-bit planes and the full
    /// 65,536 bins for 16-bit planes.
    pub histogram: Vec<u64>,
    /// Displayed modal gray value (`ImageStatistics.dmode`), not the bin index
    /// reported by `ImageStatistics.mode`.
    pub mode: f64,
    /// Median gray value from the 256-bin or 65,536-bin ROI histogram.
    pub median: f64,
    pub skewness: f64,
    pub kurtosis: f64,
    /// `%Area` (`ImageStatistics.areaFraction`): percentage of ROI pixels
    /// inside the active threshold, or non-zero pixels when no threshold is
    /// active. RGB images leave this at 0 because `ColorStatistics` never
    /// calls `calculateAreaFraction`.
    pub area_fraction: f64,
    /// `Ch`/`Slice`/`Frame` values for the `STACK_POSITION` columns.
    pub stack_position: StackPosition,
    /// Results-table-only `Length`/`Angle` values for line measurements.
    /// Area measurements leave these cells unset, exactly like ImageJ's
    /// default Results table.
    pub line: Option<LineMeasurement>,
    #[serde(default)]
    pub point: Option<(f64, f64)>,
    #[serde(default)]
    pub angle: Option<f64>,
    /// Set only on the four rows `Analyze > Summarize` appends; measurement
    /// rows leave it `None` (Analyzer.java 916-925).
    #[serde(default)]
    pub summary: Option<SummaryRow>,
    /// `ResultsTable.rowLabels[row]`: the label cell this row shows while the
    /// Label column exists. `Analyzer.saveResults` writes the image name
    /// through `rt.addLabel("Label", getFileName())` when Display label is on
    /// (Analyzer.java 554-555), and `Analyzer.summarize` writes `Mean`, `SD`,
    /// `Min` or `Max` (Analyzer.java 916-919). Empty when the row has no
    /// label, which is what `getLabel` reports as null
    /// (ResultsTable.java 542-548).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The `Measurements` flags in force when this row was appended to a
    /// Results table. `None` means the row was built directly (tests, plugins)
    /// and its cells follow the table's current config. Java stores the values
    /// `Analyzer.saveResults` wrote, so a later `Set Measurements` never
    /// re-derives an existing row (ResultsTable.java 190-218).
    #[serde(default)]
    pub measurement_flags: Option<u32>,
    /// Stored measurement cells in [`RESULT_HEADINGS`] order. Tables capture
    /// these on append so removing and reallocating a column cannot restore
    /// old statistics (ResultsTable.java 1155-1163). Absent on legacy rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<Option<f64>>>,
}

/// One allocated Results table column (`ResultsTable.columns[i] != null`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultColumn {
    /// `ResultsTable.keep[i]`: set by the String `addValue` overload, so
    /// `update` never drops the column (ResultsTable.java 245, 263, 1162).
    pub kept: bool,
    /// `ResultsTable.NaNEmptyCells` when the column was allocated: cells the
    /// rows never wrote hold NaN instead of zero (ResultsTable.java 205-213).
    pub nan_empty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultsTable {
    pub rows: Vec<MeasurementSummary>,
    /// `Analyze > Set Measurements...` state applied to this table. Defaults
    /// to ImageJ's startup flags so `to_tsv()` stays byte-compatible with
    /// `to_tsv_basic()` (Analyzer.java line 40).
    #[serde(default)]
    pub config: MeasurementConfig,
    /// `ResultsTable.rowLabels != null`: whether the Label column is shown.
    /// `Analyzer.summarize` creates it through `setLabel`; `Set Measurements`
    /// with Display label off and `Clear Results` drop it
    /// (ResultsTable.java 291-305, 1019-1033).
    #[serde(default)]
    pub row_labels: bool,
    /// Allocated columns in [`RESULT_HEADINGS`] order. `update` adds and drops
    /// columns here and discards the removed column's stored cells
    /// (ResultsTable.java 1135-1170).
    #[serde(default = "no_result_columns")]
    pub columns: Vec<Option<ResultColumn>>,
    /// `ResultsTable.decimalPlaces[i] != AUTO_FORMAT`. Formatting survives
    /// removal and reallocation of the column's values (ResultsTable.java
    /// 214-217, 867-880, 1155-1163).
    #[serde(default)]
    pub fixed_columns: Vec<bool>,
    /// `ResultsTable.lastColumn`: the highest column index allocated since the
    /// last reset. `update` drops a column without lowering it, so a table
    /// whose last column was dropped still renders a trailing delimiter
    /// (ResultsTable.java 644-667, 700-733, 1150-1163).
    #[serde(default)]
    pub last_column: Option<usize>,
}

fn no_result_columns() -> Vec<Option<ResultColumn>> {
    vec![None; RESULT_HEADING_COUNT]
}

impl Default for ResultsTable {
    fn default() -> Self {
        Self::new()
    }
}

/// `ResultsTable.defaultHeadings` (ResultsTable.java 42-45) plus the
/// dynamically allocated `Length` column at index 38. `Angle` reserves index
/// 17, so it precedes `Length` in every table that has both.
pub const RESULT_HEADINGS: [&str; 40] = [
    "Area",
    "Mean",
    "StdDev",
    "Mode",
    "Min",
    "Max",
    "X",
    "Y",
    "XM",
    "YM",
    "Perim.",
    "BX",
    "BY",
    "Width",
    "Height",
    "Major",
    "Minor",
    "Angle",
    "Circ.",
    "Feret",
    "IntDen",
    "Median",
    "Skew",
    "Kurt",
    "%Area",
    "RawIntDen",
    "Ch",
    "Slice",
    "Frame",
    "FeretX",
    "FeretY",
    "FeretAngle",
    "MinFeret",
    "AR",
    "Round",
    "Solidity",
    "MinThr",
    "MaxThr",
    "Length",
    "Count",
];

const COLUMN_ANGLE: usize = 17;
const COLUMN_CIRCULARITY: usize = 18;
const COLUMN_ASPECT_RATIO: usize = 33;
const COLUMN_ROUNDNESS: usize = 34;
const COLUMN_SOLIDITY: usize = 35;
const COLUMN_LENGTH: usize = 38;
const COLUMN_X: usize = 6;
const COLUMN_Y: usize = 7;

const RESULT_HEADING_COUNT: usize = RESULT_HEADINGS.len();

/// Flags for which `Analyzer.measureLength` takes the full `saveResults` path.
/// When none is selected, only `Length` and `Angle` are written
/// (Analyzer.java 464-474).
const LINE_STAT_FLAGS: u32 = MeasurementFlags::AREA
    | MeasurementFlags::MEAN
    | MeasurementFlags::STD_DEV
    | MeasurementFlags::MODE
    | MeasurementFlags::MIN_MAX
    | MeasurementFlags::CENTROID
    | MeasurementFlags::MEDIAN;

impl ResultsTable {
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            config: MeasurementConfig::default(),
            row_labels: false,
            columns: no_result_columns(),
            fixed_columns: Vec::new(),
            last_column: None,
        }
    }

    /// Builds a table from rows that were not appended through [`Self::push`],
    /// recording the columns and flags each row writes.
    pub fn from_rows(rows: Vec<MeasurementSummary>, config: MeasurementConfig) -> Self {
        let mut table = Self::new();
        table.config = config;
        for row in rows {
            table.push(row);
        }
        table
    }

    pub fn push_maxima_point(&mut self, x: i32, y: i32) {
        self.push_maxima_row(&[(COLUMN_X, x as f64), (COLUMN_Y, y as f64)], None);
    }

    pub fn push_maxima_count(&mut self, count: usize, label: Option<String>) {
        self.push_maxima_row(&[(39, count as f64)], label);
    }

    fn push_maxima_row(&mut self, values: &[(usize, f64)], label: Option<String>) {
        let mut cells = vec![None; RESULT_HEADING_COUNT];
        for &(column, value) in values {
            cells[column] = Some(value);
        }
        self.row_labels |= label.is_some();
        self.push(MeasurementSummary {
            cells: Some(cells),
            label: label.unwrap_or_default(),
            ..MeasurementSummary::default()
        });
        for &(column, _) in values {
            self.column_state_mut(column).as_mut().unwrap().kept = true;
        }
    }

    /// Appends a measurement row the way `Analyzer.saveResults` does: the row
    /// keeps the flags in force now, and every cell it writes allocates its
    /// column (ResultsTable.java 190-218).
    pub fn push(&mut self, mut row: MeasurementSummary) {
        if row.measurement_flags.is_none() {
            row.measurement_flags = Some(self.config.flags);
        }
        let cells = row.table_cells(self.config);
        if row.summary.is_none() {
            row.cells = Some(cells.to_vec());
        }
        let string_api = row.string_api_columns();
        let nan_empty = self.config.contains(MeasurementFlags::NAN_EMPTY_CELLS);
        let row_index = self.rows.len();
        for (column, value) in cells.iter().enumerate() {
            let Some(value) = value else { continue };
            let state = self.column_state_mut(column).get_or_insert(ResultColumn {
                kept: false,
                nan_empty,
            });
            state.kept |= string_api[column];
            // addValue only fixes a column's decimal places while the counter
            // is below 25 (ResultsTable.java 214-217).
            if row_index < 24 && !value.is_nan() && !is_java_int(*value) {
                self.fix_column_precision(column);
            }
            self.last_column =
                Some(self.last_column.map_or(column, |last| last.max(column)));
        }
        self.rows.push(row);
    }

    /// `ResultsTable.reset` (ResultsTable.java 1019-1033): drops the rows, the
    /// allocated columns, the last-column mark and the row labels.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.row_labels = false;
        self.columns = no_result_columns();
        self.fixed_columns.clear();
        self.last_column = None;
    }

    /// `Analyzer.clearSummary` (Analyzer.java 726-732): deletes exactly the
    /// four trailing summary rows, and only when the last row is labelled
    /// `Max`. `getLabel` returns null once row labels are disabled
    /// (ResultsTable.java 542-548), so a disabled label column makes this a
    /// no-op.
    pub fn clear_summary(&mut self) {
        let last = self.rows.len().saturating_sub(1);
        if self.rows.len() >= 4 && self.row_label(last) == Some("Max") {
            self.rows.truncate(self.rows.len() - 4);
        }
    }

    /// `ResultsTable.disableRowLabels` (ResultsTable.java 302-305): the label
    /// array is dropped, so every stored label is lost and a later `setLabel`
    /// starts from an empty array. The summary rows keep their `Mean`/`SD`/
    /// `Min`/`Max` identity in [`SummaryRow::label`]; only the label cell goes.
    pub fn disable_row_labels(&mut self) {
        self.row_labels = false;
        for row in &mut self.rows {
            row.label.clear();
        }
    }

    fn column_state(&self, column: usize) -> Option<ResultColumn> {
        self.columns.get(column).copied().flatten()
    }

    fn fix_column_precision(&mut self, column: usize) {
        self.fixed_columns.resize(RESULT_HEADING_COUNT, false);
        self.fixed_columns[column] = true;
    }

    fn column_state_mut(&mut self, column: usize) -> &mut Option<ResultColumn> {
        if self.columns.len() < RESULT_HEADING_COUNT {
            self.columns.resize(RESULT_HEADING_COUNT, None);
        }
        &mut self.columns[column]
    }

    /// `ResultsTable.getLabel` (ResultsTable.java 542-548): the row's label, or
    /// `None` when the row has none or the label column is disabled.
    pub fn row_label(&self, row: usize) -> Option<&str> {
        if !self.row_labels {
            return None;
        }
        let label = self.rows.get(row)?.label.as_str();
        (!label.is_empty()).then_some(label)
    }

    /// `ResultsTable.update(measurements, imp, null)` (ResultsTable.java
    /// 1135-1170): adds the columns the new option set selects and drops the
    /// ones it no longer selects, discarding their stored values. New
    /// columns are allocated with the NaN-empty-cells option in force *before*
    /// the change, because `Analyzer.setOptions` runs on an Analyzer that was
    /// constructed with the previous options (Analyzer.java 57-64, 235-255).
    pub fn update_columns(&mut self, flags: u32, image: Option<&ImageDocument>) {
        let nan_empty = self.config.contains(MeasurementFlags::NAN_EMPTY_CELLS);
        let mut wanted = flag_columns(MeasurementConfig {
            flags,
            precision: self.config.precision,
        });
        // update builds its column template with the current image, so these
        // headings depend on its type and axes (Analyzer.java 660-703).
        if flags & MeasurementFlags::LIMIT != 0
            && image.is_some_and(|doc| doc.plane().bit_depth() != 24)
        {
            wanted.extend([36, 37]);
        }
        if flags & MeasurementFlags::STACK_POSITION != 0 {
            let position = image.map_or(
                StackPosition {
                    slice: Some(1),
                    ..StackPosition::default()
                },
                ImageDocument::stack_position,
            );
            for (column, value) in [
                (26, position.channel),
                (27, position.slice),
                (28, position.frame),
            ] {
                if value.is_some() {
                    wanted.push(column);
                }
            }
        }
        for column in 0..RESULT_HEADING_COUNT {
            let selected = wanted.contains(&column);
            match (selected, self.column_state(column)) {
                (true, None) => {
                    *self.column_state_mut(column) = Some(ResultColumn {
                        kept: false,
                        nan_empty,
                    });
                    // getFreeColumn raises lastColumn when it allocates
                    // (ResultsTable.java 444-453).
                    self.last_column =
                        Some(self.last_column.map_or(column, |last| last.max(column)));
                }
                (false, Some(state)) if !state.kept => {
                    *self.column_state_mut(column) = None;
                    for row in &mut self.rows {
                        if let Some(summary) = &mut row.summary {
                            if let Some(cell) = summary.cells.get_mut(column) {
                                *cell = None;
                            }
                        } else {
                            let cells = row.table_cells(self.config);
                            let stored = row.cells.get_or_insert_with(|| cells.to_vec());
                            if let Some(cell) = stored.get_mut(column) {
                                *cell = None;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // rt2 is built by saveResults with the new options, so it carries row
        // labels exactly when Display label is selected (ResultsTable.java
        // 1165-1170). Without labels the existing label array is dropped.
        if flags & MeasurementFlags::LABELS != 0 {
            self.row_labels = true;
        } else {
            self.disable_row_labels();
        }
    }

    /// The value a row shows in `column`: the cell it wrote, or the zero/NaN
    /// the column was allocated with (ResultsTable.java 470-480, 205-213).
    fn cell_value(&self, row: &MeasurementSummary, column: usize) -> f64 {
        if let Some(value) = row.table_cells(self.config)[column] {
            return value;
        }
        match self.column_state(column) {
            Some(state) if state.nan_empty => f64::NAN,
            _ => 0.0,
        }
    }

    /// Columns this table shows, in [`RESULT_HEADINGS`] order.
    fn present_columns(&self) -> [bool; RESULT_HEADING_COUNT] {
        let mut present = [false; RESULT_HEADING_COUNT];
        if self.rows.is_empty() {
            // An empty table still has default headings in Rust's slice-1
            // output, so derive the header from the flags.
            for column in flag_columns(self.config) {
                present[column] = true;
            }
        } else if (0..RESULT_HEADING_COUNT).all(|column| self.column_state(column).is_none())
            && self
                .rows
                .iter()
                .all(|row| row.measurement_flags.is_none())
        {
            // A table built as a bare struct literal (or deserialized without
            // column state) falls back to the columns its rows write.
            for row in &self.rows {
                for (column, value) in row.table_cells(self.config).iter().enumerate() {
                    if value.is_some() {
                        present[column] = true;
                    }
                }
            }
        } else {
            for (column, included) in present.iter_mut().enumerate() {
                *included = self.column_state(column).is_some();
            }
        }
        present
    }

    /// `Analyzer.summarize` (Analyzer.java 888-927): appends the `Mean`, `SD`,
    /// `Min` and `Max` rows for every column already in the table. The
    /// arithmetic order, the `Double.MAX_VALUE` bounds and the NaN behaviour
    /// are copied from the Java source rather than recomputed. Returns whether
    /// the four rows were appended; Java returns before `rt.show` otherwise.
    pub fn summarize(&mut self) -> Result<bool, CoreError> {
        // Analyzer.java 889 reads the last row label before the one-row guard,
        // so an empty table throws instead of doing nothing.
        if self.rows.is_empty() {
            return Err(CoreError::EmptyResults);
        }
        let last = self.rows.len() - 1;
        if self.row_label(last) == Some("Max") {
            return Ok(false);
        }
        let n = self.rows.len();
        if n < 2 {
            return Ok(false);
        }

        let present = self.present_columns();
        // Analyzer.java 896-897: a table with no columns at all is left alone.
        // Rust cannot reach Java's label-only table, so the label column is
        // not counted here.
        if !present.iter().any(|included| *included) {
            return Ok(false);
        }

        let mut min = [f64::MAX; RESULT_HEADING_COUNT];
        let mut max = [-f64::MAX; RESULT_HEADING_COUNT];
        let mut sum = [0.0; RESULT_HEADING_COUNT];
        let mut sum2 = [0.0; RESULT_HEADING_COUNT];
        for row in &self.rows {
            for (column, included) in present.iter().enumerate() {
                if !*included {
                    continue;
                }
                // ResultsTable.getValue returns the stored cell, so a column
                // allocated with NaN empty cells contributes NaN
                // (ResultsTable.java 470-480, 205-213).
                let value = self.cell_value(row, column);
                if value < min[column] {
                    min[column] = value;
                }
                if value > max[column] {
                    max[column] = value;
                }
                sum[column] += value;
                sum2[column] += value * value;
            }
        }

        let count = n as f64;
        let mut rows = Vec::with_capacity(4);
        for (label, kind) in [("Mean", 0), ("SD", 1), ("Min", 2), ("Max", 3)] {
            let mut cells = vec![None; RESULT_HEADING_COUNT];
            for (column, included) in present.iter().enumerate() {
                if !*included {
                    continue;
                }
                cells[column] = Some(match kind {
                    0 => sum[column] / count,
                    // Analyzer.java 922: sqrt((sum2 - sum*sum/n)/(n-1)).
                    1 => ((sum2[column] - sum[column] * sum[column] / count) / (count - 1.0))
                        .sqrt(),
                    2 => min[column],
                    _ => max[column],
                });
            }
            rows.push(MeasurementSummary {
                summary: Some(SummaryRow {
                    label: label.to_string(),
                    cells,
                }),
                // rt.setLabel writes the same text into rowLabels
                // (Analyzer.java 916-919).
                label: label.to_string(),
                ..MeasurementSummary::default()
            });
        }
        // setValue has no counter<25 guard, so a fractional summary cell fixes
        // its column's decimal places (ResultsTable.java 556-594).
        let mut fixed = [false; RESULT_HEADING_COUNT];
        for row in &rows {
            for (column, value) in row.table_cells(self.config).iter().enumerate() {
                let Some(value) = value else { continue };
                if !value.is_nan() && !is_java_int(*value) {
                    fixed[column] = true;
                }
            }
        }
        self.rows.extend(rows);
        // rt.setLabel creates rowLabels and the "Label" heading
        // (ResultsTable.java 291-300).
        self.row_labels = true;
        for (column, fixed) in fixed.iter().enumerate() {
            if *fixed {
                if self.column_state(column).is_some() {
                    self.fix_column_precision(column);
                }
            }
        }
        Ok(true)
    }

    /// Emits the selected columns in `ResultsTable.defaultHeadings` order with
    /// ImageJ's per-column formatting rules (ResultsTable.java 198-218,
    /// 644-667, 700-733 and 807-964; Analyzer.java 544-703).
    pub fn to_tsv(&self) -> String {
        let precision = i32::from(self.config.precision.min(9));
        // Analyzer.java 62 and 86 pass a negative precision to
        // ResultsTable.setPrecision when Scientific Notation is enabled.
        let table_precision = if self.config.contains(MeasurementFlags::SCIENTIFIC_NOTATION) {
            -precision
        } else {
            precision
        };

        let present = self.present_columns();
        let mut fixed_places: [Option<i32>; RESULT_HEADING_COUNT] = [None; RESULT_HEADING_COUNT];
        // decimalPlaces is column state, so a fix survives the row that set it
        // (ResultsTable.java 867-880).
        for (column, places) in fixed_places.iter_mut().enumerate() {
            if self.fixed_columns.get(column) == Some(&true) {
                *places = Some(table_precision);
            }
        }
        // ResultsTable.getHeadings prepends rowLabelHeading once rowLabels is
        // non-null (ResultsTable.java 670-690).
        let has_labels = self.row_labels;

        for (row_index, row) in self.rows.iter().enumerate() {
            let cells = row.table_cells(self.config);
            for (column, value) in cells.iter().enumerate() {
                let Some(value) = value else { continue };
                // addValue only fixes a column's decimal places while the
                // counter is below 25 (ResultsTable.java 214-217), but
                // setValue, which writes the summary rows, has no row limit
                // (ResultsTable.java 556-594).
                if (row.summary.is_some() || row_index < 24)
                    && !value.is_nan()
                    && !is_java_int(*value)
                {
                    fixed_places[column] = Some(table_precision);
                }
            }
            // Shape descriptor columns get the positive precision on the
            // first row regardless of their value (Analyzer.java 590-595).
            // A first line row that measured only Length/Angle never reaches
            // that branch (Analyzer.java 464-474).
            if row_index == 0
                && self.config.contains(MeasurementFlags::SHAPE_DESCRIPTORS)
                && !(row.line.is_some() && !row.has_line_stat_columns(self.config))
            {
                for column in [
                    COLUMN_CIRCULARITY,
                    COLUMN_ASPECT_RATIO,
                    COLUMN_ROUNDNESS,
                    COLUMN_SOLIDITY,
                ] {
                    fixed_places[column] = Some(precision);
                }
            }
            if row.point.is_some() && self.config.contains(MeasurementFlags::CENTROID) {
                fixed_places[6] = Some(table_precision);
                fixed_places[7] = Some(table_precision);
            }
        }

        let mut out = String::from(" \t");
        if has_labels {
            out.push_str("Label\t");
        }
        // getColumnHeadings appends the delimiter after a column whenever its
        // index is not lastColumn, and lastColumn is a high-water mark that
        // update never lowers (ResultsTable.java 644-667, 1150-1163).
        let last_column = self
            .last_column
            .or_else(|| present.iter().rposition(|included| *included));
        for (column, included) in present.iter().enumerate() {
            if !*included {
                continue;
            }
            out.push_str(RESULT_HEADINGS[column]);
            if Some(column) != last_column {
                out.push('\t');
            }
        }
        out.push('\n');

        for (row_index, row) in self.rows.iter().enumerate() {
            out.push_str(&(row_index + 1).to_string());
            out.push('\t');
            if has_labels {
                out.push_str(&row.label);
                out.push('\t');
            }
            for (column, included) in present.iter().enumerate() {
                if !*included {
                    continue;
                }
                let value = self.cell_value(row, column);
                out.push_str(&format_results_cell(
                    value,
                    fixed_places[column],
                    table_precision,
                ));
                if Some(column) != last_column {
                    out.push('\t');
                }
            }
            out.push('\n');
        }
        out
    }

    /// The Vertical Slice 1 evidence renderer: `Area`, `Mean`, `Min`, `Max`
    /// plus the line-only `Angle`/`Length` columns. A table that carries
    /// `Analyze > Summarize` rows has no such shape, so the documented contract
    /// is a full-renderer fallback instead of printing summary statistics as
    /// fake zeros. Ordinary slice-1 tables are unchanged.
    pub fn to_tsv_basic(&self) -> String {
        if self.rows.iter().any(|row| row.summary.is_some()) {
            return self.to_tsv();
        }
        let has_line = self.rows.iter().any(|row| row.line.is_some());
        // ResultsTable's default headings reserve indexes 0..36, so "Angle"
        // (17) is emitted before the dynamically allocated "Length" column
        // (ResultsTable.java 34-42).
        let columns: usize = if has_line { 6 } else { 4 };
        let mut out = String::from(" \tArea\tMean\tMin\tMax");
        if has_line {
            out.push_str("\tAngle\tLength");
        }
        out.push('\n');

        // ResultsTable.addValue switches a whole column to three decimals as
        // soon as one of its first 24 values is fractional
        // (ResultsTable.java 214-217). Area-only tables keep the historical
        // per-value AUTO_FORMAT so existing area output is unchanged.
        let mut fixed_places = [false; 6];
        if has_line {
            for row in self.rows.iter().take(24) {
                for (index, value) in row.tsv_values().iter().enumerate() {
                    if (*value as i32) as f64 != *value && !value.is_nan() {
                        fixed_places[index] = true;
                    }
                }
            }
        }

        for (i, row) in self.rows.iter().enumerate() {
            out.push_str(&(i + 1).to_string());
            for (index, value) in row.tsv_values().iter().take(columns).enumerate() {
                out.push('\t');
                if fixed_places[index] {
                    out.push_str(&format_ij_num_fixed(*value, 3));
                } else {
                    out.push_str(&format_ij_num(*value));
                }
            }
            out.push('\n');
        }
        out
    }
}

impl MeasurementSummary {
    /// Values in ResultsTable default-heading order: Area, Mean, Min, Max,
    /// Angle, Length. Area rows leave the line-only cells unset (zero), which
    /// is how ImageJ renders a column that a row never wrote
    /// (ResultsTable.java 720-731).
    fn tsv_values(&self) -> [f64; 6] {
        let (angle, length) = self
            .line
            .map_or((0.0, 0.0), |line| (line.angle, line.length));
        [self.area, self.mean, self.min, self.max, angle, length]
    }

    fn has_line_stat_columns(&self, config: MeasurementConfig) -> bool {
        config.flags & LINE_STAT_FLAGS != 0
    }

    /// Columns this row writes through the String `addValue` overload, which
    /// sets `ResultsTable.keep[]` so `update` never drops them
    /// (ResultsTable.java 245, 263; Analyzer.java 660-697, 748-800).
    fn string_api_columns(&self) -> [bool; RESULT_HEADING_COUNT] {
        let mut columns = [false; RESULT_HEADING_COUNT];
        if let Some(line) = self.line {
            columns[COLUMN_LENGTH] = true;
            if line.show_angle {
                columns[COLUMN_ANGLE] = true;
            }
        }
        if self.angle.is_some() {
            columns[COLUMN_ANGLE] = true;
        }
        if self.point.is_some() {
            columns[COLUMN_X] = true;
            columns[COLUMN_Y] = true;
        }
        if self.stack_position.channel.is_some() {
            columns[26] = true;
        }
        if self.stack_position.slice.is_some() {
            columns[27] = true;
        }
        if self.stack_position.frame.is_some() {
            columns[28] = true;
        }
        columns
    }

    /// Cells this row actually writes, indexed by `ResultsTable`'s default
    /// headings. Unwritten cells stay `None` and render as the zero that
    /// `ResultsTable.addValue` would leave in an all-zero column
    /// (ResultsTable.java 205-213, 720-731).
    fn table_cells(&self, config: MeasurementConfig) -> [Option<f64>; RESULT_HEADING_COUNT] {
        let mut cells = [None; RESULT_HEADING_COUNT];
        if let Some(stored) = &self.cells {
            for (column, value) in stored.iter().enumerate().take(RESULT_HEADING_COUNT) {
                cells[column] = *value;
            }
            return cells;
        }
        if let Some(summary) = &self.summary {
            // Summary rows carry the cells `ResultsTable.setValue` wrote, so
            // they do not depend on the current measurement options.
            for (column, value) in summary.cells.iter().enumerate().take(RESULT_HEADING_COUNT) {
                cells[column] = *value;
            }
            return cells;
        }
        // A row keeps the cells it wrote when it was appended; a later
        // Set Measurements never re-derives them (ResultsTable.java 190-218).
        let config = MeasurementConfig {
            flags: self.measurement_flags.unwrap_or(config.flags),
            precision: config.precision,
        };
        if self.line.is_some() && !self.has_line_stat_columns(config) {
            // Analyzer.measureLength's early return writes only these two cells
            // (Analyzer.java 464-474); the Angle cell is again a straight-line
            // only value.
            if let Some(line) = self.line {
                if line.show_angle {
                    cells[COLUMN_ANGLE] = Some(line.angle);
                }
                cells[COLUMN_LENGTH] = Some(line.length);
            }
            return cells;
        }

        if config.contains(MeasurementFlags::AREA) {
            cells[0] = Some(self.area);
        }
        if config.contains(MeasurementFlags::MEAN) {
            cells[1] = Some(self.mean);
        }
        if config.contains(MeasurementFlags::STD_DEV) {
            cells[2] = Some(self.std_dev);
        }
        if config.contains(MeasurementFlags::MODE) {
            cells[3] = Some(self.mode);
        }
        if config.contains(MeasurementFlags::MIN_MAX) {
            cells[4] = Some(self.min);
            cells[5] = Some(self.max);
        }
        if config.contains(MeasurementFlags::CENTROID) {
            cells[6] = Some(self.x_centroid);
            cells[7] = Some(self.y_centroid);
        }
        if config.contains(MeasurementFlags::CENTER_OF_MASS) {
            cells[8] = Some(self.x_center_of_mass);
            cells[9] = Some(self.y_center_of_mass);
        }
        if config.contains(MeasurementFlags::PERIMETER) {
            cells[10] = Some(self.perimeter);
        }
        if config.contains(MeasurementFlags::RECT) {
            cells[11] = Some(self.roi_x);
            cells[12] = Some(self.roi_y);
            cells[13] = Some(self.roi_width);
            cells[14] = Some(self.roi_height);
        }
        if config.contains(MeasurementFlags::ELLIPSE) {
            cells[15] = Some(self.major);
            cells[16] = Some(self.minor);
            cells[COLUMN_ANGLE] = Some(self.ellipse_angle);
        }
        if config.contains(MeasurementFlags::SHAPE_DESCRIPTORS) {
            cells[COLUMN_CIRCULARITY] = Some(self.circularity);
            cells[COLUMN_ASPECT_RATIO] = Some(self.aspect_ratio);
            cells[COLUMN_ROUNDNESS] = Some(self.roundness);
            cells[COLUMN_SOLIDITY] = Some(self.solidity);
        }
        if config.contains(MeasurementFlags::INTEGRATED_DENSITY) {
            cells[20] = Some(self.int_den);
            cells[25] = Some(self.raw_int_den);
        }
        if config.contains(MeasurementFlags::MEDIAN) {
            cells[21] = Some(self.median);
        }
        if config.contains(MeasurementFlags::SKEWNESS) {
            cells[22] = Some(self.skewness);
        }
        if config.contains(MeasurementFlags::KURTOSIS) {
            cells[23] = Some(self.kurtosis);
        }
        if config.contains(MeasurementFlags::AREA_FRACTION) {
            cells[24] = Some(self.area_fraction);
        }
        if config.contains(MeasurementFlags::STACK_POSITION) {
            // Ch/Slice/Frame are default headings 26-28 and only appear for
            // dimensions larger than one (Analyzer.java 660-686).
            if let Some(channel) = self.stack_position.channel {
                cells[26] = Some(f64::from(channel));
            }
            if let Some(slice) = self.stack_position.slice {
                cells[27] = Some(f64::from(slice));
            }
            if let Some(frame) = self.stack_position.frame {
                cells[28] = Some(f64::from(frame));
            }
        }
        if config.contains(MeasurementFlags::LIMIT) {
            if let Some(range) = self.threshold_range {
                cells[36] = Some(range.lower);
                cells[37] = Some(range.upper);
            }
        }
        if let Some(line) = self.line {
            // saveResults appends these after the statistics cells
            // (Analyzer.java 687-697): the line angle overwrites the ellipse
            // angle at index 17, but only for straight Lines — polylines
            // contribute the Length column alone.
            if line.show_angle {
                cells[COLUMN_ANGLE] = Some(line.angle);
            }
            cells[COLUMN_LENGTH] = Some(line.length);
        }
        if let Some((x, y)) = self.point {
            cells[6] = Some(x);
            cells[7] = Some(y);
        }
        if let Some(angle) = self.angle {
            cells[COLUMN_ANGLE] = Some(angle);
        }
        cells
    }
}

fn flag_columns(config: MeasurementConfig) -> Vec<usize> {
    let mut columns = Vec::new();
    let mut add = |flag: u32, column: usize| {
        if config.contains(flag) {
            columns.push(column);
        }
    };
    add(MeasurementFlags::AREA, 0);
    add(MeasurementFlags::MEAN, 1);
    add(MeasurementFlags::STD_DEV, 2);
    add(MeasurementFlags::MODE, 3);
    add(MeasurementFlags::MIN_MAX, 4);
    add(MeasurementFlags::MIN_MAX, 5);
    add(MeasurementFlags::CENTROID, 6);
    add(MeasurementFlags::CENTROID, 7);
    add(MeasurementFlags::CENTER_OF_MASS, 8);
    add(MeasurementFlags::CENTER_OF_MASS, 9);
    add(MeasurementFlags::PERIMETER, 10);
    add(MeasurementFlags::RECT, 11);
    add(MeasurementFlags::RECT, 12);
    add(MeasurementFlags::RECT, 13);
    add(MeasurementFlags::RECT, 14);
    add(MeasurementFlags::ELLIPSE, 15);
    add(MeasurementFlags::ELLIPSE, 16);
    add(MeasurementFlags::ELLIPSE, COLUMN_ANGLE);
    add(MeasurementFlags::SHAPE_DESCRIPTORS, COLUMN_CIRCULARITY);
    add(MeasurementFlags::INTEGRATED_DENSITY, 20);
    add(MeasurementFlags::MEDIAN, 21);
    add(MeasurementFlags::SKEWNESS, 22);
    add(MeasurementFlags::KURTOSIS, 23);
    add(MeasurementFlags::AREA_FRACTION, 24);
    add(MeasurementFlags::INTEGRATED_DENSITY, 25);
    add(MeasurementFlags::SHAPE_DESCRIPTORS, COLUMN_ASPECT_RATIO);
    add(MeasurementFlags::SHAPE_DESCRIPTORS, COLUMN_ROUNDNESS);
    add(MeasurementFlags::SHAPE_DESCRIPTORS, COLUMN_SOLIDITY);
    columns
}

/// Java's `(int)value` cast, including saturation at the int range, which is
/// what ResultsTable.addValue compares against the original double.
fn is_java_int(value: f64) -> bool {
    let cast = if value.is_nan() {
        0
    } else if value >= f64::from(i32::MAX) {
        i32::MAX
    } else if value <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        value as i32
    };
    f64::from(cast) == value
}

fn format_results_cell(value: f64, fixed_places: Option<i32>, table_precision: i32) -> String {
    let places = match fixed_places {
        Some(places) => places,
        // ResultsTable.n(): integers use d2s(n, 0) while the precision is
        // non-negative; everything else uses the table precision
        // (ResultsTable.java 832-839).
        None => {
            if table_precision >= 0 && is_java_int(value) {
                0
            } else {
                table_precision
            }
        }
    };
    format_results_d2s(value, places)
}

/// Port of `ResultsTable.d2s` (ResultsTable.java 917-964), including the
/// `DecimalFormat` patterns: the zero-decimal pattern is HALF_UP, while the
/// fixed and scientific patterns keep `DecimalFormat`'s default HALF_EVEN.
fn format_results_d2s(value: f64, mut places: i32) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if value == f32::MAX as f64 {
        return "3.4e38".to_string();
    }

    let magnitude = value.abs();
    if (magnitude != 0.0 && magnitude < 1.0 / 10f64.powi(places))
        || magnitude > 999_999_999_999.0
        || places < 0
    {
        if places < 0 {
            places = (-places).min(9);
        } else {
            places = 3;
        }
        return format!("{:.*e}", places as usize, value).replace('e', "E");
    }
    if places < 0 {
        places = 0;
    }
    if places > 9 {
        places = 9;
    }
    if places == 0 {
        // DecimalFormat("0") is the only pattern with HALF_UP
        // (ResultsTable.java 961).
        format!("{:.0}", value.round())
    } else {
        format!("{:.*}", places as usize, value)
    }
}

/// `Calibration.getUnits()` (Calibration.java 159-175): only "pixel",
/// "micron" and "inch" have a distinct plural form.
fn profile_units(unit: &str) -> String {
    match unit {
        "pixel" => "pixels".to_string(),
        "micron" => "microns".to_string(),
        "inch" => "inches".to_string(),
        other => other.to_string(),
    }
}

/// Formats one cell like `ResultsTable.d2s` at the default precision of 3.
///
/// Integer-valued columns keep ImageJ's `AUTO_FORMAT` behaviour and print
/// without decimals; fractional values print with exactly three decimals.
/// Values whose magnitude is in `(0, 1e-3)` or above `999999999999` switch to
/// the `0.000E0` pattern (ResultsTable.java lines 915-960).
pub fn format_ij_num(val: f64) -> String {
    if val.is_nan() {
        return "NaN".to_string();
    }
    if val.is_infinite() {
        return if val > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if val == f32::MAX as f64 {
        return "3.4e38".to_string();
    }

    let magnitude = val.abs();
    if (magnitude != 0.0 && magnitude < 1.0 / 1000.0) || magnitude > 999_999_999_999.0 {
        return format!("{:.3e}", val).replace('e', "E");
    }

    // ResultsTable.addValue only assigns the precision to columns whose first
    // value is fractional; the integer cast also saturates at the int range.
    if (val as i32) as f64 == val {
        format!("{:.0}", val)
    } else {
        format!("{:.3}", val)
    }
}

/// Formats one cell like `ResultsTable.d2s` with an explicit fixed precision.
fn format_ij_num_fixed(val: f64, places: usize) -> String {
    if val.is_nan() {
        return "NaN".to_string();
    }
    if val.is_infinite() {
        return if val > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if val == f32::MAX as f64 {
        return "3.4e38".to_string();
    }

    let magnitude = val.abs();
    let threshold = 1.0 / 10f64.powi(places as i32);
    if (magnitude != 0.0 && magnitude < threshold) || magnitude > 999_999_999_999.0 {
        return format!("{:.*e}", places, val).replace('e', "E");
    }
    format!("{:.*}", places, val)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_table_d2s_matches_java_decimal_format_rounding() {
        // Expected strings from ImageJ 1.54u's ResultsTable.d2s
        // (ResultsTable.java 917-964). "0" is the only pattern set to
        // HALF_UP; the fixed and scientific patterns use HALF_EVEN.
        for (value, places, expected) in [
            (2.5, 0, "3"),
            (-2.5, 0, "-3"),
            (0.125, 2, "0.12"),
            (0.375, 2, "0.38"),
            (0.005, 2, "5.000E-3"),
            (1.005, 2, "1.00"),
            (0.000_999_999_9, 3, "1.000E-3"),
            (1e-12, 3, "1.000E-12"),
            (999_999_999_999.0, 0, "999999999999"),
            (1e12, 0, "1.000E12"),
            (f64::NAN, 3, "NaN"),
            (f64::INFINITY, 3, "Infinity"),
            (f64::NEG_INFINITY, 3, "-Infinity"),
            (f32::MAX as f64, 3, "3.4e38"),
        ] {
            assert_eq!(format_results_d2s(value, places), expected);
        }
    }

    #[test]
    fn ramp_16x16_rect_measurement_matches_imagej_154u_oracle() {
        let mut doc = ImageDocument::new_ramp_8bit("test", 16, 16).unwrap();
        doc.set_rect_roi(2, 3, 8, 6).unwrap();
        let stats = doc.measure().unwrap();
        assert_eq!(stats.pixel_count, 48);
        assert_eq!(stats.area, 48.0);
        assert_eq!(stats.mean, 88.0);
        assert_eq!(stats.min, 32.0);
        assert_eq!(stats.max, 144.0);
        assert_eq!(stats.x_centroid, 6.0);
        assert_eq!(stats.y_centroid, 6.0);
    }

    #[test]
    fn results_label_matches_analyzer_get_file_name() {
        // Analyzer.getFileName (Analyzer.java 811-841) returns the image title
        // and appends ":" plus the slice label, or the slice number when the
        // slice has no label, for stacks. Rust ROIs are unnamed, so the
        // ":roiName" suffix Java adds for named ROIs never applies.
        let doc = ImageDocument::new_ramp_8bit("t", 16, 16).unwrap();
        assert_eq!(doc.results_label(), "t");

        let mut stack = ImageDocument::new_stack(
            "stack",
            4,
            4,
            vec![
                PixelPlane::Gray8(vec![0; 16]),
                PixelPlane::Gray8(vec![1; 16]),
            ],
        )
        .unwrap();
        stack.current_slice = 2;
        assert_eq!(stack.results_label(), "stack:2");

        stack.slice_labels = vec![None, Some("second".to_string())];
        assert_eq!(stack.results_label(), "stack:second");

        stack.slice_labels = vec![None, Some(String::new())];
        assert_eq!(
            stack.results_label(),
            "stack:2",
            "an empty slice label falls back to the slice number"
        );
    }

    #[test]
    fn undo_restores_previous_pixels_after_invert() {
        let mut doc = ImageDocument::new_ramp_8bit("test", 8, 8).unwrap();
        let original = doc.plane().clone();
        doc.invert();
        assert_ne!(doc.plane(), &original);
        assert!(doc.undo());
        assert_eq!(doc.plane(), &original);
    }

    #[test]
    fn convert_to_8bit_float_uses_create8bitimage_edge_cases() {
        // FloatProcessor.create8BitImage (FloatProcessor.java 190-208) clamps
        // negative values and relies on Java's (int) cast, which maps NaN to 0
        // and +Infinity to Integer.MAX_VALUE.
        let mut doc = ImageDocument::new(
            "float-edge",
            4,
            1,
            PixelPlane::Gray32(vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5]),
        )
        .unwrap();
        doc.display_range = DisplayRange {
            min: 0.0,
            max: 1.0,
        };
        doc.convert_to_8bit();
        assert_eq!(doc.plane(), &PixelPlane::Gray8(vec![0, 255, 0, 128]));

        // max == min makes scale infinite: pixels equal to min become
        // 0*Infinity = NaN (0), pixels above min become 255.
        let mut degenerate = ImageDocument::new(
            "float-degenerate",
            3,
            1,
            PixelPlane::Gray32(vec![4.0, 5.0, 6.0]),
        )
        .unwrap();
        degenerate.display_range = DisplayRange {
            min: 5.0,
            max: 5.0,
        };
        degenerate.convert_to_8bit();
        assert_eq!(degenerate.plane(), &PixelPlane::Gray8(vec![0, 0, 255]));
    }

    #[test]
    fn undo_after_8bit_conversion_restores_original_display_range() {
        // TYPE_CONVERSION saves the original processor, including its min/max
        // (Undo.java 149-160).
        let mut doc = ImageDocument::new(
            "conversion-undo",
            3,
            1,
            PixelPlane::Gray16(vec![100, 250, 500]),
        )
        .unwrap();
        let original = doc.plane().clone();
        doc.display_range = DisplayRange { min: 100.0, max: 500.0 };
        doc.convert_to_8bit();
        assert_eq!(doc.display_range, DisplayRange { min: 0.0, max: 255.0 });
        assert!(doc.undo());
        assert_eq!(doc.plane(), &original);
        assert_eq!(doc.display_range, DisplayRange { min: 100.0, max: 500.0 });
    }

    #[test]
    fn later_filter_replaces_type_conversion_undo_range() {
        let mut doc = ImageDocument::new(
            "conversion-then-filter",
            2,
            1,
            PixelPlane::Gray16(vec![100, 500]),
        )
        .unwrap();
        doc.display_range = DisplayRange { min: 100.0, max: 500.0 };
        doc.convert_to_8bit();
        let converted = doc.plane().clone();
        doc.invert();
        assert!(doc.undo());
        assert_eq!(doc.plane(), &converted);
        assert_eq!(doc.display_range, DisplayRange { min: 0.0, max: 255.0 });
    }

    #[test]
    fn undo_after_16bit_conversion_restores_original_display_range() {
        // Undo.TYPE_CONVERSION snapshots the processor before the swap
        // (Converter.java 100-101, Undo.java 149-160).
        let mut doc = ImageDocument::new(
            "conversion-16-undo",
            3,
            1,
            PixelPlane::Gray32(vec![0.25, 0.5, 0.75]),
        )
        .unwrap();
        let original = doc.plane().clone();
        doc.display_range = DisplayRange {
            min: 0.0,
            max: 1.0,
        };
        doc.convert_to_16bit().unwrap();
        assert_eq!(doc.plane(), &PixelPlane::Gray16(vec![16384, 32768, 49151]));
        assert_eq!(
            doc.display_range,
            DisplayRange {
                min: 16384.0,
                max: 49151.0
            }
        );
        assert!(doc.undo());
        assert_eq!(doc.plane(), &original);
        assert_eq!(
            doc.display_range,
            DisplayRange {
                min: 0.0,
                max: 1.0
            }
        );
    }

    #[test]
    fn undo_after_32bit_conversion_restores_original_display_range() {
        // TYPE_CONVERSION saves the original processor, including its min/max
        // (Undo.java 149-160, Converter.java 96-103).
        let mut doc8 = ImageDocument::new(
            "conversion-32-undo-8",
            3,
            1,
            PixelPlane::Gray8(vec![10, 50, 200]),
        )
        .unwrap();
        let original8 = doc8.plane().clone();
        doc8.display_range = DisplayRange { min: 10.0, max: 200.0 };
        doc8.convert_to_32bit().unwrap();
        assert_eq!(doc8.plane(), &PixelPlane::Gray32(vec![10.0, 50.0, 200.0]));
        assert_eq!(doc8.display_range, DisplayRange { min: 10.0, max: 200.0 });
        assert!(doc8.undo());
        assert_eq!(doc8.plane(), &original8);
        assert_eq!(doc8.display_range, DisplayRange { min: 10.0, max: 200.0 });

        let mut doc16 = ImageDocument::new(
            "conversion-32-undo-16",
            3,
            1,
            PixelPlane::Gray16(vec![100, 250, 500]),
        )
        .unwrap();
        let original16 = doc16.plane().clone();
        doc16.display_range = DisplayRange { min: 100.0, max: 500.0 };
        doc16.convert_to_32bit().unwrap();
        assert_eq!(doc16.plane(), &PixelPlane::Gray32(vec![100.0, 250.0, 500.0]));
        assert_eq!(doc16.display_range, DisplayRange { min: 100.0, max: 500.0 });
        assert!(doc16.undo());
        assert_eq!(doc16.plane(), &original16);
        assert_eq!(doc16.display_range, DisplayRange { min: 100.0, max: 500.0 });

        let mut doc_rgb = ImageDocument::new(
            "conversion-32-undo-rgb",
            2,
            1,
            PixelPlane::ColorRgb(vec![0x00ff_0000, 0x0000_ff00]),
        )
        .unwrap();
        let original_rgb = doc_rgb.plane().clone();
        doc_rgb.convert_to_32bit().unwrap();
        assert_eq!(doc_rgb.display_range, DisplayRange { min: 0.0, max: 255.0 });
        assert!(doc_rgb.undo());
        assert_eq!(doc_rgb.plane(), &original_rgb);
        assert_eq!(doc_rgb.display_range, DisplayRange { min: 0.0, max: 255.0 });

        let mut stack = ImageDocument::new_stack(
            "conversion-32-stack",
            2,
            1,
            vec![
                PixelPlane::Gray8(vec![10, 20]),
                PixelPlane::Gray8(vec![30, 40]),
            ],
        )
        .unwrap();
        stack.convert_to_32bit().unwrap();
        assert!(!stack.undo(), "stack type conversions have no undo");
    }

    #[test]
    fn undo_after_rgb_conversion_restores_original_display_range() {
        // TYPE_CONVERSION saves the original processor, including its min/max
        // (Undo.java 149-160, Converter.java 100-101).
        let mut doc = ImageDocument::new(
            "conversion-rgb-undo",
            3,
            1,
            PixelPlane::Gray16(vec![100, 250, 500]),
        )
        .unwrap();
        let original = doc.plane().clone();
        doc.display_range = DisplayRange { min: 100.0, max: 500.0 };
        doc.convert_to_rgb().unwrap();
        assert!(matches!(doc.plane(), PixelPlane::ColorRgb(_)));
        assert_eq!(doc.display_range, DisplayRange { min: 0.0, max: 255.0 });
        assert!(doc.undo());
        assert_eq!(doc.plane(), &original);
        assert_eq!(doc.display_range, DisplayRange { min: 100.0, max: 500.0 });

        let mut stack = ImageDocument::new_stack(
            "conversion-rgb-stack",
            2,
            1,
            vec![
                PixelPlane::Gray8(vec![10, 20]),
                PixelPlane::Gray8(vec![30, 40]),
            ],
        )
        .unwrap();
        stack.convert_to_rgb().unwrap();
        assert!(!stack.undo(), "stack type conversions have no undo");
    }

    #[test]
    fn rgb_conversion_expands_gray_and_indexed_planes_through_their_luts() {
        let mut gray = ImageDocument::new("rgb-gray", 2, 1, PixelPlane::Gray8(vec![0, 255])).unwrap();
        gray.convert_to_rgb().unwrap();
        assert_eq!(
            gray.plane(),
            &PixelPlane::ColorRgb(vec![0xff00_0000, 0xffff_ffff])
        );

        let mut lut = Lut256::default();
        lut.r.reverse();
        lut.g.reverse();
        lut.b.reverse();
        let mut inverted = ImageDocument::new(
            "rgb-inverted",
            2,
            1,
            PixelPlane::Color256 {
                pixels: vec![0, 255],
                lut: Box::new(lut),
            },
        )
        .unwrap();
        inverted.convert_to_rgb().unwrap();
        assert_eq!(
            inverted.plane(),
            &PixelPlane::ColorRgb(vec![0xffff_ffff, 0xff00_0000])
        );
    }

    #[test]
    fn undo_after_crop_restores_image_dimensions_with_pixels() {
        // Undo.TRANSFORM restores the duplicate image's stack, including its
        // dimensions (Undo.java 64-68, 161-163).
        let mut doc = ImageDocument::new_ramp_8bit("crop", 8, 6).unwrap();
        let original = doc.slices.clone();
        doc.set_rect_roi(2, 1, 4, 3).unwrap();
        doc.crop().unwrap();
        assert_eq!((doc.width, doc.height), (4, 3));
        assert!(doc.undo());
        assert_eq!((doc.width, doc.height), (8, 6));
        assert_eq!(doc.slices, original);
        assert_eq!(doc.plane().len(), (doc.width * doc.height) as usize);
    }

    #[test]
    fn a_later_pixel_edit_replaces_the_crop_undo_dimensions() {
        let mut doc = ImageDocument::new_ramp_8bit("crop", 8, 6).unwrap();
        doc.set_rect_roi(2, 1, 4, 3).unwrap();
        doc.crop().unwrap();
        let cropped = doc.slices.clone();
        doc.display_range = DisplayRange { min: 20.0, max: 200.0 };
        doc.apply_display_lut().unwrap();
        assert!(doc.undo());
        assert_eq!((doc.width, doc.height), (4, 3));
        assert_eq!(doc.slices, cropped);
    }

    #[test]
    fn crop_rejects_clipped_oval_until_shape_roi_is_representable() {
        // Resizer.java 51-60 intersects an out-of-bounds oval with the image,
        // producing ShapeRoi (oracle selectionType()==9). Our ROI model has
        // no ShapeRoi, so preserving the original oval would be misleading.
        let mut doc = ImageDocument::new_ramp_8bit("crop", 10, 8).unwrap();
        doc.set_oval_roi(-2, 1, 6, 4).unwrap();
        let before = doc.clone();
        assert_eq!(
            doc.crop(),
            Err(CoreError::InvalidOperation(
                "Crop of clipped non-rectangular ROI requires ShapeRoi"
            ))
        );
        assert_eq!(doc, before);
    }

    #[test]
    fn hyperstack_index_and_position_follow_imageplus_czt_order() {
        let slices = vec![PixelPlane::Gray8(vec![0u8; 6]); 12];
        let mut doc = ImageDocument::new_stack("hyper", 3, 2, slices).unwrap();
        // A plain 12-slice stack has (C,Z,T) = (1,12,1) (ImagePlus.java 1351-1364).
        assert_eq!(doc.get_dimensions(), [3, 2, 1, 12, 1]);

        doc.set_dimensions(2, 3, 2).unwrap();
        assert_eq!(doc.get_dimensions(), [3, 2, 2, 3, 2]);
        for t in 1..=2u32 {
            for z in 1..=3u32 {
                for c in 1..=2u32 {
                    doc.set_position(c as i32, z as i32, t as i32);
                    // ImagePlus.getStackIndex: channel varies fastest, then Z, then T.
                    let index = (t - 1) * 2 * 3 + (z - 1) * 2 + c;
                    assert_eq!(doc.get_slice_number(), index);
                    assert_eq!(doc.get_position(), (c, z, t));
                    assert_eq!(
                        doc.convert_index_to_position(index as i32).unwrap(),
                        [c, z, t]
                    );
                    assert_eq!(doc.get_stack_index(c as i32, z as i32, t as i32), index);
                }
            }
        }
    }

    #[test]
    fn set_position_zero_keeps_current_and_clamps_to_dimensions() {
        let slices = vec![PixelPlane::Gray8(vec![0u8; 6]); 6];
        let mut doc = ImageDocument::new_stack("hyper", 3, 2, slices).unwrap();
        doc.set_dimensions(2, 3, 1).unwrap();
        doc.set_position(2, 2, 1);
        assert_eq!(doc.get_position(), (2, 2, 1));

        // ImagePlus.setPosition treats zero as "keep current" and clamps to max
        // (ImagePlus.java 1850-1875).
        doc.set_position(0, 0, 0);
        assert_eq!(doc.get_position(), (2, 2, 1));
        doc.set_position(9, 9, 9);
        assert_eq!(doc.get_position(), (2, 3, 1));
    }

    #[test]
    fn set_slice_updates_position_for_one_dimensional_stacks_only() {
        let slices = vec![PixelPlane::Gray8(vec![0u8; 6]); 12];
        let mut doc = ImageDocument::new_stack("stack", 3, 2, slices.clone()).unwrap();
        doc.set_slice(4).unwrap();
        assert_eq!(doc.get_slice_number(), 4);
        assert_eq!(doc.get_position(), (1, 4, 1));

        // ImagePlus.setCurrentSlice only calls updatePosition when one dimension
        // equals the stack size (ImagePlus.java 1823-1829).
        let mut hyper = ImageDocument::new_stack("hyper", 3, 2, slices).unwrap();
        hyper.set_dimensions(2, 3, 2).unwrap();
        hyper.set_position(1, 2, 1);
        hyper.set_slice(9).unwrap();
        assert_eq!(hyper.get_slice_number(), 9);
        assert_eq!(hyper.get_position(), (1, 2, 1));
    }

    #[test]
    fn invert_stack_only_changes_the_requested_slices() {
        let mut slices = Vec::new();
        for s in 0..3u8 {
            slices.push(PixelPlane::Gray8(
                (0..12).map(|i| i + s * 20).collect::<Vec<_>>(),
            ));
        }
        let mut doc = ImageDocument::new_stack("stack", 4, 3, slices.clone()).unwrap();
        doc.set_slice(2).unwrap();
        doc.invert();
        assert_eq!(doc.slices[0], slices[0]);
        assert_ne!(doc.slices[1], slices[1]);
        assert_eq!(doc.slices[2], slices[2]);

        doc.invert_stack();
        // A stack invert after a per-slice invert leaves slice 2 at its original
        // values (double invert) while the other slices are inverted once.
        assert_ne!(doc.slices[0], slices[0]);
        assert_eq!(doc.slices[1], slices[1]);
        assert_ne!(doc.slices[2], slices[2]);
    }

    #[test]
    fn set_dimensions_leaves_position_and_current_slice_unchanged() {
        let slices = vec![PixelPlane::Gray8(vec![0u8; 12]); 12];
        let mut doc = ImageDocument::new_stack("stack", 4, 3, slices).unwrap();
        doc.set_slice(9).unwrap();
        assert_eq!(doc.get_position(), (1, 9, 1));
        assert_eq!(doc.get_slice_number(), 9);

        // ImagePlus.setDimensions without a StackWindow only replaces C/Z/T
        // (ImagePlus.java 1281-1288); currentSlice and position stay stale.
        doc.set_dimensions(2, 3, 2).unwrap();
        assert_eq!(doc.get_dimensions(), [4, 3, 2, 3, 2]);
        assert_eq!(doc.get_position(), (1, 9, 1));
        assert_eq!(doc.get_slice_number(), 9);

        // A mismatched product falls back to a plain Z-stack instead of
        // raising (ImagePlus.java 1266-1278).
        doc.set_dimensions(2, 2, 2).unwrap();
        assert_eq!(doc.get_dimensions(), [4, 3, 1, 12, 1]);
        assert_eq!(doc.get_position(), (1, 9, 1));
        assert_eq!(doc.get_slice_number(), 9);

        doc.set_dimensions(0, 0, 0).unwrap();
        assert_eq!(doc.get_dimensions(), [4, 3, 1, 12, 1]);
    }

    #[test]
    fn macro_set_slice_uses_set_position_for_hyperstacks() {
        let slices = vec![PixelPlane::Gray8(vec![0u8; 6]); 12];
        let mut doc = ImageDocument::new_stack("hyper", 3, 2, slices).unwrap();
        doc.set_dimensions(2, 3, 2).unwrap();
        doc.set_position(1, 2, 1);

        // ImagePlus.setSlice does not move C/Z/T when no dimension equals the
        // stack size (ImagePlus.java 1823-1829).
        doc.set_slice(9).unwrap();
        assert_eq!(doc.get_slice_number(), 9);
        assert_eq!(doc.get_position(), (1, 2, 1));

        // Functions.setSlice calls setPosition(n) for hyperstacks
        // (Functions.java 3550-3556).
        doc.set_slice_macro(9).unwrap();
        assert_eq!(doc.get_slice_number(), 9);
        assert_eq!(doc.get_position(), (1, 2, 2));
    }

    #[test]
    fn stack_nd_processing_clears_undo_but_single_image_keeps_it() {
        let mut doc =
            ImageDocument::new_stack("stack", 2, 2, vec![PixelPlane::Gray8(vec![0, 1, 2, 3]); 3])
                .unwrap();
        let original = doc.slices.clone();
        doc.invert_stack();
        // PlugInFilterRunner calls Undo.reset() for complete stacks
        // (PlugInFilterRunner.java 118-120).
        assert!(!doc.undo());
        assert_ne!(doc.slices, original);

        let mut single =
            ImageDocument::new("single", 2, 2, PixelPlane::Gray8(vec![0, 1, 2, 3])).unwrap();
        single.invert_stack();
        // With one slice the stack option still runs the single-image branch.
        assert!(single.undo());
        assert_eq!(single.slices[0], PixelPlane::Gray8(vec![0, 1, 2, 3]));
    }

    #[test]
    fn changing_stack_slices_discards_the_filter_snapshot() {
        let mut doc = ImageDocument::new_stack(
            "stack",
            2,
            2,
            vec![
                PixelPlane::Gray8(vec![0, 1, 2, 3]),
                PixelPlane::Gray8(vec![10, 11, 12, 13]),
                PixelPlane::Gray8(vec![20, 21, 22, 23]),
            ],
        )
        .unwrap();
        doc.set_slice(2).unwrap();
        doc.invert();
        assert!(doc.snapshot.is_some());

        // ImagePlus.setSlice calls ip.setSnapshotPixels(null) when it swaps
        // processors (ImagePlus.java 1997-1999).
        doc.set_slice(3).unwrap();
        assert!(doc.snapshot.is_none());
        assert!(!doc.undo());
        doc.set_slice(2).unwrap();
        assert_eq!(doc.plane(), &PixelPlane::Gray8(vec![245, 244, 243, 242]));
    }
}

/// Pure pixel payload for the session's internal clipboard.
#[derive(Debug, Clone)]
pub struct ClipboardBuffer {
    pub roi: Option<Roi>,
    pub width: u32,
    pub height: u32,
    pub plane: PixelPlane,
    pub mask: Option<RoiMask>,
}

impl ImageDocument {
    pub fn copy_selection(&self) -> Result<ClipboardBuffer, CoreError> {
        let (x,y,width,height) = match self.roi.as_ref().filter(|r| r.is_area()) {
            Some(r) => r.clipped_bounds(self.width,self.height)?,
            None => (0,0,self.width,self.height),
        };
        let mut mask = self.roi_mask()?;
        if let Some(m) = &mut mask { m.x -= x; m.y -= y; }
        Ok(ClipboardBuffer { roi: self.roi.clone().filter(|r| r.is_area()), width, height, plane: crop_plane(self.plane(),self.width,x,y,width,height), mask })
    }

    pub fn paste_selection(&mut self, buffer: &ClipboardBuffer) -> Result<(), CoreError> {
        if std::mem::discriminant(self.plane()) != std::mem::discriminant(&buffer.plane) {
            return Err(CoreError::InvalidOperation("clipboard pixel type differs from destination"));
        }
        let existing = self.roi.as_ref().filter(|r| { let (_,_,w,h)=r.bounds(); w==buffer.width as i32 && h==buffer.height as i32 });
        let (x,y,mask) = if let Some(r)=existing {
            let (x,y,_,_)=r.bounds(); (x,y,self.roi_mask()?.map(|mut m| { m.x=m.x.saturating_sub(x.max(0) as u32); m.y=m.y.saturating_sub(y.max(0) as u32); m }))
        } else {
            let x=self.width as i32/2-buffer.width as i32/2;
            let y=self.height as i32/2-buffer.height as i32/2;
            self.roi=Some(if let Some(mut roi)=buffer.roi.clone() { roi.set_location(x,y); roi } else { Roi::Rect(RectRoi::new(x,y,buffer.width as i32,buffer.height as i32)?) });
            let mask=buffer.mask.clone();
            (x,y,mask)
        };
        self.save_snapshot();
        let dw=self.width; let dh=self.height;
        for sy in 0..buffer.height { for sx in 0..buffer.width {
            let dx=x+sx as i32; let dy=y+sy as i32;
            if dx<0 || dy<0 || dx>=dw as i32 || dy>=dh as i32 || mask.as_ref().is_some_and(|m| !m.contains(sx,sy)) {continue;}
            let si=(sy*buffer.width+sx) as usize; let di=(dy as u32*dw+dx as u32) as usize;
            match (self.plane_mut(), &buffer.plane) {
                (PixelPlane::Gray8(d),PixelPlane::Gray8(s)) => d[di]=s[si],
                (PixelPlane::Gray16(d),PixelPlane::Gray16(s)) => d[di]=s[si],
                (PixelPlane::Gray32(d),PixelPlane::Gray32(s)) => d[di]=s[si],
                (PixelPlane::ColorRgb(d),PixelPlane::ColorRgb(s)) => d[di]=s[si],
                (PixelPlane::Color256{pixels:d,..},PixelPlane::Color256{pixels:s,..}) => d[di]=s[si],
                _ => unreachable!(),
            }
        }}
        Ok(())
    }
}
