pub mod generated_commands;

use generated_commands::{COMMAND_SPECS, CommandSpec, ExecutionTier};
pub use ij_bridge::plugin::{
    PluginBridge, PluginBridgeError, PluginFilterInputError, PluginFilterRequest, PluginFilterRun,
};
pub use ij_core::maxima::MaximaOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaximaOutput {
    SinglePoints,
    WithinTolerance,
    Segmented,
    PointSelection,
    Count,
    List,
}

use ij_core::{
    default_duplicate_title, display_histogram, CoreError, DisplayRange, ImageDocument,
    MeasurementConfig, MeasurementFlags, MeasurementSummary, NewImageFill, NewImageType,
    PixelPlane, ProfileData, ResultsTable,
    AnalyzedParticle, AngleRoi, ParticleAnalysisOptions, PointRoi, Roi, StackBinaryOptions,
    ThresholdLevels,
};
use ij_io::{ImageFileFormat, IoError, detect_image_format, load_image, save_bmp, save_gif, save_jpeg, save_png, save_tiff};
use ij_plugin_api::{PluginContext, RustImagePlugin};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ImageId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeChannelsOptions {
    pub sources: [Option<ImageId>; 7],
    pub create_composite: bool,
    pub keep: bool,
    pub ignore_luts: bool,
}

impl Default for MergeChannelsOptions {
    fn default() -> Self {
        Self {
            sources: [None; 7],
            create_composite: true,
            keep: false,
            ignore_luts: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedRoi {
    pub name: String,
    pub roi: Roi,
    pub source_image: ImageId,
    pub slice: u32,
    #[serde(default)]
    pub stack_positioned: bool,
    #[serde(default)]
    pub hyperstack_position: Option<[u32; 3]>,
}

impl NamedRoi {
    fn restore_position(&self, doc: &mut ImageDocument) -> Result<(), CoreError> {
        let position = if self.stack_positioned && self.hyperstack_position.is_none() {
            self.slice as i32
        } else {
            0
        };
        if doc.is_hyperstack() {
            if let Some([c, z, t]) = self.hyperstack_position {
                doc.set_position(c as i32, z as i32, t as i32);
            } else if doc.n_slices == 1 {
                doc.set_position(doc.position[0] as i32, 1, position);
            } else {
                let channel = doc.position[0] as i32;
                // RoiManager.java 714 uses the current channel for both C and T.
                doc.set_position(channel, position, channel);
            }
        } else if let Some([_, z, _]) = self.hyperstack_position {
            if z > 0 && doc.n_slices as usize == doc.stack_size() {
                doc.set_slice(z as i32)?;
            }
        } else if position > 0 {
            doc.set_slice(position)?;
        }
        Ok(())
    }
}

/// One row of ImageJ's separate Analyze Particles `Summary` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticleSummary {
    pub slice: String,
    pub count: usize,
    pub total_area: f64,
    pub average_size: f64,
    pub area_percent: f64,
    pub means: BTreeMap<String, f64>,
}

fn summarize_particles(
    doc: &ImageDocument,
    particles: &[AnalyzedParticle],
    config: MeasurementConfig,
) -> Result<ParticleSummary, CoreError> {
    let total_pixels = match doc.roi.as_ref().filter(|roi| roi.is_area()) {
        Some(roi) => match roi.raster_mask(doc.width, doc.height)? {
            Some(mask) => mask.pixels.iter().filter(|&&inside| inside).count() as f64,
            None => {
                let (_, _, width, height) = roi.clipped_bounds(doc.width, doc.height)?;
                f64::from(width) * f64::from(height)
            }
        },
        None => f64::from(doc.width) * f64::from(doc.height),
    };
    let image_area = total_pixels * doc.calibration.pixel_width * doc.calibration.pixel_height;
    let total_area: f64 = particles.iter().map(|particle| particle.measurement.area).sum();
    let count = particles.len();
    let mut means = BTreeMap::new();
    let mut add_mean = |flag: u32, heading: &str, field: fn(&MeasurementSummary) -> f64| {
        if config.contains(flag) {
            let value = if count == 0 { f64::NAN } else {
                particles.iter().map(|particle| field(&particle.measurement)).sum::<f64>()
                    / count as f64
            };
            means.insert(heading.to_string(), value);
        }
    };
    add_mean(MeasurementFlags::MEAN, "Mean", |row| row.mean);
    add_mean(MeasurementFlags::MODE, "Mode", |row| row.mode);
    add_mean(MeasurementFlags::PERIMETER, "Perim.", |row| row.perimeter);
    add_mean(MeasurementFlags::ELLIPSE, "Major", |row| row.major);
    add_mean(MeasurementFlags::ELLIPSE, "Minor", |row| row.minor);
    add_mean(MeasurementFlags::ELLIPSE, "Angle", |row| row.ellipse_angle);
    add_mean(MeasurementFlags::SHAPE_DESCRIPTORS, "Circ.", |row| row.circularity);
    add_mean(MeasurementFlags::SHAPE_DESCRIPTORS, "Solidity", |row| row.solidity);
    add_mean(MeasurementFlags::INTEGRATED_DENSITY, "IntDen", |row| row.int_den);
    add_mean(MeasurementFlags::MEDIAN, "Median", |row| row.median);
    add_mean(MeasurementFlags::SKEWNESS, "Skew", |row| row.skewness);
    add_mean(MeasurementFlags::KURTOSIS, "Kurt", |row| row.kurtosis);
    let slice = if doc.stack_size() > 1 {
        doc.slice_labels.get((doc.current_slice - 1) as usize)
            .and_then(|label| label.clone())
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| doc.current_slice.to_string())
    } else {
        doc.title.clone()
    };
    Ok(ParticleSummary {
        slice,
        count,
        total_area,
        average_size: total_area / count as f64,
        area_percent: total_area * 100.0 / image_area,
        means,
    })
}

// PlugInFilter.NO_CHANGES, NO_UNDO, DOES_STACKS and NO_UNDO_RESET
// (original_imagej/ij/plugin/filter/PlugInFilter.java lines 31-79).
const PLUGIN_NO_CHANGES: i32 = 128;
const PLUGIN_NO_UNDO: i32 = 256;
const PLUGIN_DOES_STACKS: i32 = 32;
const PLUGIN_NO_UNDO_RESET: i32 = 524_288;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("Frequency domain image required")]
    MissingFht,
    #[error("core error: {0}")]
    Core(#[from] CoreError),
    #[error("I/O error: {0}")]
    Io(#[from] IoError),
    #[error("file error: {0}")]
    File(#[from] std::io::Error),
    #[error("no active image in session")]
    NoActiveImage,
    #[error("active image has no selection")]
    NoActiveRoi,
    #[error("active image has no saved file path")]
    NoSavedTiffPath,
    #[error("unknown command label: {0}")]
    UnknownCommand(String),
    #[error("plugin bridge error: {0}")]
    Plugin(#[from] ij_bridge::plugin::PluginBridgeError),
    #[error("no plugin bridge is configured in this session")]
    PluginBridgeUnavailable,
    #[error("unsupported document state for the narrow PlugInFilter subset: {0}")]
    UnsupportedPluginFilterState(String),
    #[error("invalid PlugInFilter request: {0}")]
    InvalidPluginFilterRequest(String),
    #[error("plugin filter result is stale: image {id} changed during execution ({reason})")]
    StalePluginFilterResult { id: u32, reason: String },
    #[error("plugin filter output does not match the validated run ticket: {0}")]
    InvalidPluginFilterOutput(String),
    #[error("Rust plugin failed: {0}")]
    RustPlugin(String),
    #[error("Width and height must be >0")]
    InvalidNewImageDimensions,
    #[error("unsupported newImage type: {0}")]
    UnsupportedNewImageType(String),
    #[error("{0}")]
    StackConvert(#[from] ij_core::StackConvertError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    NewRamp8Bit {
        title: String,
        width: u32,
        height: u32,
    },
    /// `File > New > Image...` and the `newImage` macro function. `type_name`
    /// is the Java type string ("8-bit", "16-bit", "32-bit" or "RGB",
    /// optionally followed by a fill keyword) parsed exactly like
    /// `IJ.createImage` (original_imagej/ij/IJ.java 2293-2318).
    NewImage {
        title: String,
        type_name: String,
        width: u32,
        height: u32,
        slices: u32,
    },
    OpenTiff {
        path: PathBuf,
    },
    ImportRaw { path: PathBuf, options: ij_io::RawOptions },
    ImportTextImage { path: PathBuf },
    SaveRaw { path: PathBuf, little_endian: bool },
    SaveTextImage { path: PathBuf },
    OpenImage {
        path: PathBuf,
    },
    /// `File > Revert`: reloads the active image from its last opened/saved
    /// TIFF path (ImagePlus.revert, original_imagej/ij/ImagePlus.java
    /// 2293-2333). The current ROI is restored after the pixels and metadata
    /// are reloaded, matching ImagePlus.revert's saveRoi/setRoi sequence.
    Revert,
    SaveTiff {
        path: PathBuf,
    },
    SavePng {
        path: PathBuf,
    },
    SaveJpeg {
        path: PathBuf,
    },
    SaveGif {
        path: PathBuf,
    },
    SaveBmp {
        path: PathBuf,
    },
    SetDisplayRange {
        min: f64,
        max: f64,
    },
    PreviewDisplayRange {
        min: f64,
        max: f64,
    },
    EnhanceContrast {
        options: ij_core::enhance::EnhanceOptions,
    },
    AutoDisplayRange {
        min: f64,
        max: f64,
    },
    ResetDisplayRange {
        min: f64,
        max: f64,
    },
    ApplyDisplayLut,
    /// `Image > Lookup Tables > Invert LUT` (`LutLoader.invertLut`,
    /// LutLoader.java 162-182). Display-only: pixels and display range are
    /// unchanged and the command does not set `ImagePlus.changes`.
    InvertLut,
    /// `Image > Color > Invert LUTs` (`InvertAllLuts.txt`).
    InvertLuts,
    /// Alt retains the input only for RGB images (ChannelSplitter.java 34-41).
    SplitChannels { keep_source: bool },
    MergeChannels { options: MergeChannelsOptions },
    MakeRectRoi {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    MakeOvalRoi {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    MakePointRoi {
        points: Vec<(i32, i32)>,
    },
    MakeAngleRoi {
        points: [(i32, i32); 3],
    },
    MakePolygonRoi {
        points: Vec<(i32, i32)>,
    },
    /// User-drawn freehand selection. It shares polygon geometry, but ImageJ
    /// does not record FREEROI construction (PolygonRoi.java:594-596).
    MakeFreehandRoi {
        points: Vec<(i32, i32)>,
    },
    /// Wand shares polygon geometry but records the original click command.
    MakeWandRoi {
        x: i32,
        y: i32,
        points: Vec<(i32, i32)>,
    },
    MakeLineRoi {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
    },
    /// Segmented Line tool / multi-point `makeLine`: a `POLYLINE` selection
    /// (`Functions.makeLine` routes more than four arguments to
    /// PolygonRoi, Functions.java 819-843). Recorded as `makeLine(...)`
    /// (Recorder.recordRoi 397-424).
    MakePolylineRoi {
        points: Vec<(i32, i32)>,
    },
    /// Freehand Line tool: a `FREELINE` selection built by `FreehandRoi`.
    /// `finishPolygon` records no macro for freehand shapes
    /// (PolygonRoi.java 594-596).
    MakeFreelineRoi {
        points: Vec<(i32, i32)>,
    },
    SelectAll,
    ClearRoi,
    RestoreSelection,
    RoiManagerAdd,
    RoiManagerSelect { index: usize },
    RoiManagerDelete { indices: Vec<usize> },
    RoiManagerMeasure { indices: Vec<usize> },
    /// `setForegroundColor(r, g, b)` (Functions.java 4014-4027): sets the
    /// toolbar foreground color used by Edit > Fill / Draw. Recorded as the
    /// macro statement; pixels are unchanged.
    SetForegroundColor {
        color: [u8; 3],
    },
    /// `setBackgroundColor(r, g, b)`: sets the toolbar background color used
    /// by Edit > Clear.
    SetBackgroundColor {
        color: [u8; 3],
    },
    /// `run("Fill")` — Filler("fill") fills the current slice's selection
    /// interior with the foreground color (Filler.java 97-113).
    Fill,
    Copy,
    Cut,
    Paste,
    /// `run("Clear")` — Filler("clear") fills the selection interior with the
    /// background color (Filler.java 79-95).
    Clear,
    /// `run("Clear Outside")` — Filler("outside") fills everything outside
    /// the selection with the background color (Filler.java 210-219).
    ClearOutside {
        #[serde(default)]
        whole_stack: bool,
    },
    /// `run("Create Mask")` — Selection("mask") creates an 8-bit binary mask
    /// from the active ROI or active threshold (Selection.java 584-648).
    CreateMask,
    /// `run("Create Selection")` — Selection("from") creates a selection from
    /// a binary mask or thresholded image (Selection.java 650-672, ThresholdToSelection.java).
    CreateSelection,
    /// `run("Draw")` — Filler("draw") draws the selection outline with the
    /// foreground color (Filler.java 116-121).
    Draw,
    SetDimensions {
        channels: u32,
        slices: u32,
        frames: u32,
    },
    SetPosition {
        channel: i32,
        slice: i32,
        frame: i32,
    },
    /// The macro function `setSlice(n)` (original_imagej/ij/macro/
    /// Functions.java 3544-3560). It is recorded as `setSlice(n);`.
    SetSlice {
        index: i32,
    },
    /// Interactive stack navigation from the slice slider or keyboard. This
    /// mirrors `ImagePlus.setSlice(n)` and, like ImageJ, is never recorded:
    /// only the explicit Image > Stack > Set Slice... command is recorded
    /// (original_imagej/ij/plugin/frame/Recorder.java 603-604).
    NavigateSlice {
        index: i32,
    },
    /// Interactive hyperstack navigation from the C/Z/T sliders. This
    /// mirrors `ImagePlus.setPosition(c, z, t)` and, like ImageJ, is never recorded:
    /// only the explicit macro command `setPosition(c, z, t)` is recorded
    /// (original_imagej/ij/plugin/frame/Recorder.java 603-604,
    /// original_imagej/ij/gui/StackWindow.java 294-306).
    NavigatePosition {
        channel: i32,
        slice: i32,
        frame: i32,
    },
    Invert,
    Math {
        operation: ij_core::math::MathOperation,
        whole_stack: bool,
    },
    /// `Process > Image Calculator...` (ImageCalculator.java 19-220). The
    /// operation is `img1 op img2` (e.g. Subtract means `img1 - img2`).
    /// `create_window` selects a new "Result of ..." image; `float_result`
    /// is the "32-bit (float) result" checkbox; `process_stack` is the
    /// positive answer to ImageJ's "Process Stack?" question or the macro
    /// `stack` option.
    ImageCalculator {
        title1: String,
        title2: String,
        operation: ij_core::math::CalculatorOperation,
        create_window: bool,
        float_result: bool,
        process_stack: bool,
    },
    /// `Image > Transform > Flip Horizontally` (Transformer.java 26-33).
    /// `whole_stack` is the "Process Stack?" answer or the macro `stack`
    /// option; without it only the current slice is flipped.
    FlipHorizontal {
        whole_stack: bool,
    },
    /// `Image > Transform > Flip Vertically` (Transformer.java 34-40).
    FlipVertical {
        whole_stack: bool,
    },
    /// `Image > Transform > Rotate 90 Degrees Right`
    /// (Transformer.java 41-60).
    Rotate90Right,
    /// `Image > Transform > Rotate 90 Degrees Left`
    /// (Transformer.java 41-60).
    Rotate90Left,
    /// Arbitrary-angle Image > Transform > Rotate... (Rotator.java).
    Rotate {
        options: ij_core::transform::RotateOptions,
    },
    /// `Image > Adjust > Size...` (Resizer.java).
    Size {
        width: u32,
        height: u32,
        depth: Option<u32>,
        #[serde(default)]
        time: Option<u32>,
        constrain: bool,
        average_when_downsizing: bool,
        interpolation: ij_core::transform::Interpolation,
    },
    /// `run("Crop")` (Resizer.java crop branch). Crops every slice to the
    /// clipped area-selection bounds and records `run("Crop");`.
    Crop,
    /// `Image > Stacks > Add Slice` (`ij.plugin.StackEditor("add")`,
    /// StackEditor.java 30-49). `insert_before_current` is `IJ.altKeyDown()`:
    /// the blank slice goes in front of the current slice instead of after it.
    /// Hyperstacks use the default dialog axis and ignore Alt.
    AddSlice {
        insert_before_current: bool,
    },
    /// `Image > Stacks > Delete Slice` (`ij.plugin.StackEditor("delete")`,
    /// StackEditor.java 51-71). Deleting the last remaining slice is an error.
    DeleteSlice,
    EditStackAxis {
        axis: ij_core::stack_edit::StackAxis,
        delete: bool,
        prepend: bool,
    },
    /// `Image > Duplicate...` (Duplicator.java 36-135). `title: None` asks
    /// for a `WindowManager.getUniqueName`-style title; an explicit title is
    /// used verbatim. `duplicate_stack` copies the whole stack or the
    /// `first_slice`..=`last_slice` range (inclusive), otherwise only the
    /// current slice is copied.
    Duplicate {
        title: Option<String>,
        duplicate_stack: bool,
        first_slice: Option<u32>,
        last_slice: Option<u32>,
    },
    /// `run("8-bit")` (Converter.java 38-39). Converts every slice to 8-bit
    /// grayscale with scaling enabled and records `run("8-bit");`.
    ConvertTo8Bit,
    /// The `Process > Binary > Make Binary` command
    /// (`ij.plugin.Thresholder`, single-image path, Thresholder.java 38-40).
    /// Converts the active image to an 8-bit 0/255 mask and records
    /// `run("Make Binary");`. Undo.setup runs first (Thresholder.java 39)
    /// and deleteRoi removes the selection.
    MakeBinary {
        /// ImageJ's `Prefs.blackBackground`; only inverts the display LUT
        /// and never changes pixel values.
        black_background: bool,
        /// Thresholder's "Convert Stack to Binary" dialog options, used only
        /// by multi-slice images ("Convert Stack to Binary",
        /// Thresholder.java 54-147). `None` matches an option-less
        /// `run("Make Binary")` macro: checkbox defaults false, which forces
        /// the whole-stack fixed path (Thresholder.java 66). Ignored for
        /// single-slice images.
        stack_options: Option<ij_core::StackBinaryOptions>,
    },
    /// The `Process > Binary > Convert to Mask` command
    /// (`Thresholder("mask")`) and the Threshold palette's `Apply` button
    /// (ThresholdAdjuster.runThresholdCommand). Same conversion as
    /// [`Command::MakeBinary`] (the stack dialog included); records
    /// `run("Convert to Mask");`.
    ConvertToMask {
        /// ImageJ's `Prefs.blackBackground`; only inverts the display LUT
        /// and never changes pixel values.
        black_background: bool,
        /// Stack-dialog options; see [`Command::MakeBinary`].
        stack_options: Option<ij_core::StackBinaryOptions>,
    },
    /// The four `Process > Binary` morphology commands
    /// (`ij.plugin.filter.Binary`): Erode, Dilate, Open and Close. Each runs
    /// `iterations` single `ByteProcessor.filter(ERODE/DILATE)` passes
    /// (Open erode-then-dilate, Close dilate-then-erode) and `count` is the
    /// neighbour vote threshold. `black_background` mirrors
    /// `Prefs.blackBackground`, whose 1.54u default is true
    /// (Prefs.java 551-553 puts BLACK_BACKGROUND in defaultOptions).
    BinaryErode {
        iterations: u32,
        count: u32,
        black_background: bool,
        // `IJ.setupDialog` adds DOES_STACKS for `stack ` macro options
        // (IJ.java lines 1257-1267).
        whole_stack: bool,
    },
    BinaryDilate {
        iterations: u32,
        count: u32,
        black_background: bool,
        whole_stack: bool,
    },
    BinaryOpen {
        iterations: u32,
        count: u32,
        black_background: bool,
        whole_stack: bool,
    },
    BinaryClose {
        iterations: u32,
        count: u32,
        black_background: bool,
        whole_stack: bool,
    },
    /// `run("16-bit")` (Converter.java 38-39). Converts every slice to 16-bit
    /// grayscale with scaling enabled and records `run("16-bit");`.
    ConvertTo16Bit,
    /// `run("32-bit")` (Converter.java 38-39). Converts every slice to 32-bit
    /// grayscale with scaling enabled and records `run("32-bit");`.
    ConvertTo32Bit,
    /// `run("RGB Color")` (Converter.java 38-39). Converts every slice to RGB
    /// through the displayed 8-bit image and records `run("RGB Color");`.
    ConvertToRgb,
    Smooth,
    Sharpen,
    Fft,
    InverseFft,
    FindEdges,
    SubtractBackground { options: ij_core::BackgroundOptions, whole_stack: bool },
    GaussianBlur {
        sigma: f64,
    },
    /// `run("Median...", "radius=N")`; 8-bit grayscale only.
    Median {
        radius: f64,
    },
    /// `run("Minimum...", "radius=N")`; 8-bit grayscale only.
    Minimum {
        radius: f64,
    },
    /// `run("Maximum...", "radius=N")`; 8-bit grayscale only.
    Maximum {
        radius: f64,
    },
    /// `run("Despeckle")`, i.e. the median filter with radius 1; 8-bit
    /// grayscale only.
    Despeckle,
    /// `ImageProcessor.setAutoThreshold(String)`; only "IsoData" and "Otsu"
    /// are implemented, for 8-bit, 16-bit and 32-bit grayscale images.
    /// `histogram_16` is ImageJ's "16" keyword (the ThresholdAdjuster's
    /// 16-bit histogram checkbox) and is rejected for 8-bit images.
    /// `stack` is the "stack" keyword (ThresholdAdjuster's "Stack histogram"
    /// checkbox), which aggregates the whole stack through
    /// `IJ.setStackThreshold` (original_imagej/ij/IJ.java 1505-1547); without
    /// it only the current slice is thresholded.
    AutoThreshold {
        method: String,
        dark_background: bool,
        histogram_16: bool,
        stack: bool,
    },
    /// Interactive threshold slider update; never recorded as a macro command.
    PreviewThreshold {
        lower: f64,
        upper: f64,
    },
    /// Numeric Set button in the threshold palette.
    SetThreshold {
        lower: f64,
        upper: f64,
    },
    /// `resetThreshold()` / ThresholdAdjuster's Reset button. Clears the
    /// active threshold without touching pixels.
    ResetThreshold,
    InvertStack,
    /// `Image > Stacks > Z Project...` (`ij.plugin.ZProjector`). Projects a
    /// stack over `start_slice..=stop_slice` (one-based) into a new
    /// image. `start_slice`/`stop_slice` are the raw dialog numbers cast like
    /// `(int)gd.getNextNumber()`; out-of-range values are ignored exactly
    /// like `ZProjector.setStartSlice/setStopSlice` (ZProjector.java
    /// 110-120). Projects all frames by default.
    ZProject {
        options: ij_core::ZProjectionOptions,
    },
    /// Raw GenericDialog numeric fields retain smart-recording text semantics.
    ZProjectFromDialog {
        #[serde(default)]
        all_frames: Option<bool>,
        method: ij_core::ZProjectionMethod,
        start: String,
        stop: String,
    },
    /// `Image > Stacks > Images to Stack` with explicit dialog options
    /// (`ij.plugin.ImagesToStack.convertImagesToStack`,
    /// original_imagej/ij/plugin/ImagesToStack.java 36-116). Every open 2D
    /// image (optionally filtered by title) becomes one slice of a new stack;
    /// the sources are closed unless `keep` is set.
    ImagesToStack {
        options: ij_core::ImagesToStackOptions,
    },
    /// `run("Images to Stack")` with no options: Java skips the dialog, forces
    /// `keep=false` and rejects differing image sizes
    /// (ImagesToStack.java 64-75, 114-115).
    ImagesToStackMacro,
    /// `Image > Stacks > Stack to Images`
    /// (`ij.plugin.StackEditor.convertStackToImages`,
    /// original_imagej/ij/plugin/StackEditor.java 240-310). Every slice of the
    /// active stack becomes its own window and the source stack is closed.
    StackToImages,
    /// Whole-stack answers to the "Process Stack?" prompt for the grayscale
    /// filters. Each one records ImageJ's `stack` option
    /// (original_imagej/ij/IJ.java 1287).
    SmoothStack,
    SharpenStack,
    FindEdgesStack,
    GaussianBlurStack {
        sigma: f64,
    },
    MedianStack {
        radius: f64,
    },
    MinimumStack {
        radius: f64,
    },
    MaximumStack {
        radius: f64,
    },
    DespeckleStack,
    Undo,
    /// `Analyze > Set Measurements...` updates session measurement options.
    SetMeasurements { flags: u32, precision: u8 },
    FindMaxima { options: MaximaOptions, output: MaximaOutput },
    AnalyzeParticles {
        options: ParticleAnalysisOptions,
        clear_results: bool,
        add_to_manager: bool,
        summarize: bool,
    },
    /// `Analyze > Set Scale...` (ScaleDialog.java 80-108). The dialog fields
    /// become `Calibration.pixelWidth = known/distance`,
    /// `pixelHeight = pixelWidth*aspect` and `unit`; a non-positive distance or
    /// known distance resets the calibration to pixels.
    SetScale {
        distance: f64,
        known: f64,
        aspect: f64,
        unit: String,
    },
    /// The Set Scale dialog's "Click to Remove Scale" button and the macro
    /// statement `Image.removeScale` (ImagePlus.java 2206-2216).
    RemoveScale,
    Measure,
    Histogram,
    /// `Analyze > Plot Profile` (`K`). The document is unchanged; only the
    /// profile data is returned and `run("Plot Profile");` is recorded.
    PlotProfile,
    ClearResults,
    /// `Analyze > Summarize` (`Analyzer.summarize`, Analyzer.java 888-927).
    /// Appends the Mean/SD/Min/Max rows to the existing Results table; the
    /// active image is not read.
    Summarize,
    SaveResultsTsv {
        path: PathBuf,
    },
    /// Runs a legacy filter with dialog macro options, separate from setup's
    /// `arg`. Accepts transferable 8/16/32-bit grayscale and RGB documents,
    /// including plain Z-stacks, with an optional in-bounds rectangular ROI.
    RunPluginFilterWithOptions {
        class_name: String,
        classpath: Vec<PathBuf>,
        arg: String,
        options: String,
    },
    /// Executes a filter or returns DialogRequired with its parameter schema.
    RunPluginFilter {
        class_name: String,
        classpath: Vec<PathBuf>,
        arg: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CommandOutcome {
    ImageOpened(ImageId),
    /// Several windows were opened at once, in creation order
    /// (`StackEditor.convertStackToImages`).
    ImagesOpened(Vec<ImageId>),
    Saved(PathBuf),
    Updated,
    Measured(MeasurementSummary),
    HistogramComputed(HistogramSummary),
    ProfileComputed(ProfileData),
    ResultsCleared,
    /// `Analyze > Summarize` appended the four summary rows. `appended` is
    /// false when `Analyzer.summarize` returned before `rt.show`
    /// (Analyzer.java 889-897).
    Summarized { appended: bool },
    /// New `minThreshold`/`maxThreshold` state; pixels are unchanged.
    Thresholded(ThresholdLevels),
    /// `resetThreshold()` succeeded; threshold state was cleared and pixels
    /// were untouched.
    ThresholdReset,
    /// `Undo` restored a snapshot.
    Undone,
    /// `Undo` had no snapshot (or the active image is not undoable), so the
    /// image and its dirty state are unchanged.
    NothingToUndo,
    PluginFiltered(PluginFilterOutcome),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistogramSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<ij_core::DensityCalibration>,
    pub counts: Vec<u64>,
    pub hmin: f64,
    pub hmax: f64,
    pub bin_size: f64,
    pub count: u64,
    pub mean: f64,
    pub std_dev: f64,
    pub min: f64,
    pub max: f64,
    pub mode: f64,
}

/// Recorder.addQuotes (original_imagej/ij/plugin/frame/Recorder.java 773-780)
/// wraps option values containing spaces in square brackets.
fn macro_option_value(value: &str) -> String {
    if value.contains(' ') {
        format!("[{value}]")
    } else {
        value.to_string()
    }
}

/// The options string GenericDialog's smart recording emits for
/// Thresholder's "Convert Stack to Binary" dialog, read in dialog order
/// (Thresholder.java 124-133): the Method and Background choices with smart
/// suppression of their "Default" values (GenericDialog.java 1420-1437) and
/// the checked checkboxes by their label's first word, lowercased
/// (GenericDialog.java 1261-1271: "Calculate threshold for each image" →
/// "calculate", "Only convert current image" → "only",
/// "Black background (of binary masks)" → "black").
fn stack_binary_macro_options(
    stack: &StackBinaryOptions,
    black_background: bool,
) -> String {
    let mut parts = Vec::new();
    if stack.method != "Default" {
        parts.push(format!("method={}", stack.method));
    }
    if stack.background != "Default" {
        parts.push(format!("background={}", stack.background));
    }
    if stack.calculate {
        parts.push("calculate".to_string());
    }
    if stack.only_current {
        parts.push("only".to_string());
    }
    if black_background {
        parts.push("black".to_string());
    }
    parts.join(" ")
}

/// Numeric dialog text as Recorder records it: GenericDialog.trim removes a
/// trailing ".0"/".00" from the field text (GenericDialog.java 1238-1242).
fn format_scale_number(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1.0e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn roi_manager_label(doc: &ImageDocument, roi: &Roi) -> String {
    let (x, y, width, height) = roi.bounds();
    let center_x = (x + width / 2).max(0);
    let center_y = (y + height / 2).max(0);
    let digits = 4_usize
        .max(center_x.to_string().len())
        .max(center_y.to_string().len())
        .max(usize::from(doc.stack_size() >= 10_000 || doc.height >= 10_000) * 5);
    let location = format!("{center_y:0digits$}-{center_x:0digits$}");
    if doc.stack_size() > 1 {
        format!("{:0digits$}-{location}", doc.current_slice)
    } else {
        location
    }
}

fn measurement_macro_options(config: MeasurementConfig) -> String {
    // Analyzer.java 28-33: checkbox order in the Set Measurements dialog.
    const CHECKBOXES: &[(u32, &str)] = &[
        (MeasurementFlags::AREA, "area"),
        (MeasurementFlags::MEAN, "mean"),
        (MeasurementFlags::STD_DEV, "standard"),
        (MeasurementFlags::MODE, "modal"),
        (MeasurementFlags::MIN_MAX, "min"),
        (MeasurementFlags::CENTROID, "centroid"),
        (MeasurementFlags::CENTER_OF_MASS, "center"),
        (MeasurementFlags::PERIMETER, "perimeter"),
        (MeasurementFlags::RECT, "bounding"),
        (MeasurementFlags::ELLIPSE, "fit"),
        (MeasurementFlags::SHAPE_DESCRIPTORS, "shape"),
        (MeasurementFlags::FERET, "feret's"),
        (MeasurementFlags::INTEGRATED_DENSITY, "integrated"),
        (MeasurementFlags::MEDIAN, "median"),
        (MeasurementFlags::SKEWNESS, "skewness"),
        (MeasurementFlags::KURTOSIS, "kurtosis"),
        (MeasurementFlags::AREA_FRACTION, "area_fraction"),
        (MeasurementFlags::STACK_POSITION, "stack"),
        (MeasurementFlags::LIMIT, "limit"),
        (MeasurementFlags::LABELS, "display"),
        (MeasurementFlags::INVERT_Y, "invert"),
        (MeasurementFlags::SCIENTIFIC_NOTATION, "scientific"),
        (MeasurementFlags::ADD_TO_OVERLAY, "add"),
        (MeasurementFlags::NAN_EMPTY_CELLS, "nan"),
    ];
    let mut options: Vec<&str> = CHECKBOXES
        .iter()
        .filter_map(|(flag, name)| config.contains(*flag).then_some(*name))
        .collect();
    options.push("redirect=None");
    let mut result = options.join(" ");
    result.push_str(&format!(" decimal={}", config.precision));
    result
}

/// Reported result of a successful narrow `PlugInFilter` run. The processed
/// pixels live in the session document; this records what the Java host did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginFilterOutcome {
    pub class_name: String,
    pub arg: String,
    /// Flags returned by the filter's `setup`, as observed by the host.
    pub filter_flags: i32,
    pub run_invocations: u32,
    pub final_setup_called: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Opaque proof that a plugin run was prepared against one exact image state.
///
/// The ticket binds the target [`ImageId`], the per-image revision, the full
/// pre-run document snapshot (pixels, ROI, display range, threshold,
/// dimensions, position and undo snapshot), and the pre-run planes used for
/// Undo. It is produced only by [`Session::prepare_plugin_filter`] so callers
/// cannot stage an inconsistent caller-supplied snapshot.
#[derive(Debug, Clone)]
pub struct PluginFilterTicket {
    target: ImageId,
    revision: u64,
    expected: ImageDocument,
    pre_slices: Vec<PixelPlane>,
    class_name: String,
    arg: String,
    macro_options: Option<String>,
    command: String,
}

impl PluginFilterTicket {
    pub fn target(&self) -> ImageId {
        self.target
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn class_name(&self) -> &str {
        &self.class_name
    }
}

/// A request paired with the ticket that must be used to apply its result.
#[derive(Debug, Clone)]
pub struct PreparedPluginFilter {
    pub ticket: PluginFilterTicket,
    pub request: PluginFilterRequest,
}

impl PreparedPluginFilter {
    pub fn with_macro_options(mut self, options: String) -> Self {
        self.ticket.macro_options = Some(options.clone());
        self.ticket.command = self.request.command.clone();
        self.request.macro_options = Some(options);
        self
    }
}

#[derive(Clone, Copy)]
enum RasterSaveFormat {
    Tiff,
    Png,
    Jpeg,
    Gif,
    Bmp,
}

impl RasterSaveFormat {
    fn for_path(path: &std::path::Path) -> Self {
        let extension = path
            .extension()
            .map(|value| value.to_string_lossy().to_ascii_lowercase());
        match detect_image_format(path) {
            Ok(ImageFileFormat::Png) => RasterSaveFormat::Png,
            Ok(ImageFileFormat::Jpeg) => RasterSaveFormat::Jpeg,
            Ok(ImageFileFormat::Gif) => RasterSaveFormat::Gif,
            Ok(ImageFileFormat::Bmp) => RasterSaveFormat::Bmp,
            Ok(ImageFileFormat::Tiff) => RasterSaveFormat::Tiff,
            Err(_) => match extension.as_deref() {
                Some("png") => RasterSaveFormat::Png,
                Some("jpg" | "jpeg") => RasterSaveFormat::Jpeg,
                Some("gif") => RasterSaveFormat::Gif,
                Some("bmp") => RasterSaveFormat::Bmp,
                _ => RasterSaveFormat::Tiff,
            },
        }
    }

    fn saves_all_planes(self, doc: &ImageDocument) -> bool {
        doc.stack_size() == 1 || matches!(self, Self::Tiff | Self::Gif)
    }

    fn macro_label(self) -> &'static str {
        match self {
            Self::Tiff => "Tiff",
            Self::Png => "PNG",
            Self::Jpeg => "Jpeg",
            Self::Gif => "Gif",
            Self::Bmp => "BMP",
        }
    }
}

#[derive(Default)]
pub struct Session {
    next_id: u32,
    images: BTreeMap<ImageId, ImageDocument>,
    transforms: BTreeMap<ImageId, ij_core::fft::Fht>,
    active_image: Option<ImageId>,
    pub results: ResultsTable,
    pub macro_recorder: Vec<String>,
    dirty_images: BTreeSet<ImageId>,
    // ContrastEnhancer.java:20-41 leaves ImagePlus.changes untouched.
    unsaved_contrast: BTreeSet<ImageId>,
    preview_display_ranges: BTreeMap<ImageId, DisplayRange>,
    /// Last image path this document was opened from or successfully saved to.
    /// `FileSaver.save()` re-saves an image opened from disk at this path instead
    /// of showing a Save dialog (original_imagej/ij/io/FileSaver.java 42-69).
    saved_image_paths: BTreeMap<ImageId, PathBuf>,
    /// Per-image change counter. Any mutable access or session mutation bumps
    /// it, so a result prepared before the change is rejected as stale.
    image_revisions: BTreeMap<ImageId, u64>,
    /// Configured explicitly by the caller; plugin execution is never enabled
    /// implicitly by a repository checkout.
    plugin_bridge: Option<Arc<PluginBridge>>,
    pub previous_roi: Option<Roi>,
    pub roi_manager: Vec<NamedRoi>,
    pub roi_manager_selected: Vec<usize>,
    pub particle_summaries: Vec<ParticleSummary>,
    /// Toolbar foreground color (default black), used by Edit > Fill / Draw
    /// (Editor.setColor / Toolbar.setForegroundColor).
    pub foreground_color: [u8; 3],
    /// Toolbar background color (default black), used by Edit > Clear.
    pub background_color: [u8; 3],
    pub clipboard: Option<ij_core::ClipboardBuffer>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn run_rust_plugin<P: RustImagePlugin + ?Sized>(
        &mut self,
        plugin: &P,
    ) -> Result<(), SessionError> {
        let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
        let original = self.images.get(&id).ok_or(SessionError::NoActiveImage)?;
        let mut context = PluginContext::from_document(original)
            .map_err(SessionError::RustPlugin)?;
        plugin
            .supports(context.metadata())
            .map_err(|reason| SessionError::RustPlugin(format!("{}: {reason}", plugin.name())))?;
        plugin
            .run(&mut context)
            .map_err(|reason| SessionError::RustPlugin(format!("{}: {reason}", plugin.name())))?;
        context.validate_output().map_err(SessionError::RustPlugin)?;

        let (slices, rows) = context.into_output();
        let pixels_changed = slices != original.slices;
        if pixels_changed {
            let doc = self.images.get_mut(&id).ok_or(SessionError::NoActiveImage)?;
            doc.save_snapshot();
            doc.slices = slices;
            self.bump_image_revision(id);
            self.dirty_images.insert(id);
        }
        for row in rows {
            self.results.push(row);
        }
        Ok(())
    }

    /// Enables explicit Java `PlugInFilter` execution for this session.
    /// Plugin execution is opt-in so a plain `Session` never starts a JVM.
    pub fn with_plugin_bridge(mut self, bridge: PluginBridge) -> Self {
        self.plugin_bridge = Some(Arc::new(bridge));
        self
    }

    pub fn set_plugin_bridge(&mut self, bridge: PluginBridge) {
        self.plugin_bridge = Some(Arc::new(bridge));
    }

    pub fn plugin_bridge(&self) -> Option<&PluginBridge> {
        self.plugin_bridge.as_deref()
    }

    pub fn clone_plugin_bridge(&self) -> Option<Arc<PluginBridge>> {
        self.plugin_bridge.clone()
    }

    /// Saves the active document's current ROI to `previous_roi` if it has width > 0 or height > 0
    /// (ImagePlus.saveRoi, ImagePlus.java lines 2245-2258).
    pub fn save_roi(&mut self) {
        if let Ok(doc) = self.active_doc() {
            if let Some(ref roi) = doc.roi {
                let (_, _, w, h) = roi.bounds();
                if w > 0 || h > 0 {
                    self.previous_roi = Some(roi.clone());
                }
            }
        }
    }

    /// Runs the bridge's single preflight validator against one document.
    ///
    /// The UI uses this for compatibility status, and `prepare_plugin_filter`
    /// uses it before starting a worker, so neither path can drift from the
    /// bridge's actual supported subset (including overflow-safe ROI bounds).
    pub fn plugin_filter_preflight(&self, id: ImageId) -> Result<(), SessionError> {
        let doc = self.images.get(&id).ok_or(SessionError::NoActiveImage)?;
        if let Some(levels) = &doc.threshold {
            return Err(SessionError::UnsupportedPluginFilterState(format!(
                "active threshold {}..{} cannot be preserved by the narrow \
                 PlugInFilter subset",
                levels.lower, levels.upper
            )));
        }
        ij_bridge::plugin::validate_filter_request(doc)
            .map_err(|error| SessionError::Plugin(PluginBridgeError::UnsupportedFilterInput(error)))
    }

    /// Pre-validates an image and returns the request plus an opaque ticket
    /// that binds the eventual result to this exact pre-run state.
    pub fn prepare_plugin_filter(
        &self,
        id: ImageId,
        class_name: &str,
        classpath: &[PathBuf],
        arg: &str,
    ) -> Result<PreparedPluginFilter, SessionError> {
        if class_name.trim().is_empty() {
            return Err(SessionError::InvalidPluginFilterRequest(
                "class name must not be empty".to_string(),
            ));
        }
        self.plugin_filter_preflight(id)?;
        let doc = self.images.get(&id).ok_or(SessionError::NoActiveImage)?;

        let request = PluginFilterRequest::new(class_name, arg, doc.clone())
            .with_classpath_entries(classpath.iter());
        let ticket = PluginFilterTicket {
            target: id,
            revision: self.image_revision(id),
            expected: doc.clone(),
            pre_slices: doc.slices.clone(),
            class_name: class_name.to_string(),
            arg: arg.to_string(),
            macro_options: None,
            command: String::new(),
        };
        Ok(PreparedPluginFilter { ticket, request })
    }

    /// Applies a successful `PluginFilterRun` only when its ticket still
    /// matches the target image. Identity, output shape/type/metadata and the
    /// snapshot/revision are all validated before any mutation.
    pub fn apply_plugin_filter_run(
        &mut self,
        ticket: PluginFilterTicket,
        run: PluginFilterRun,
    ) -> Result<PluginFilterOutcome, SessionError> {
        let PluginFilterRun {
            image,
            class_name: run_class,
            arg: run_arg,
            filter_flags,
            run_invocations,
            final_setup_called,
            stdout,
            stderr,
            ..
        } = run;

        validate_plugin_filter_output(&ticket, &run_class, &run_arg, run_invocations, &image)?;

        let doc = self.images.get(&ticket.target).ok_or_else(|| {
            SessionError::StalePluginFilterResult {
                id: ticket.target.0,
                reason: "target image was closed during the run".to_string(),
            }
        })?;
        if self.image_revision(ticket.target) != ticket.revision {
            return Err(SessionError::StalePluginFilterResult {
                id: ticket.target.0,
                reason: "image revision changed during the run".to_string(),
            });
        }
        if doc != &ticket.expected {
            return Err(SessionError::StalePluginFilterResult {
                id: ticket.target.0,
                reason: "pixels, ROI, display range, threshold, dimensions, position or undo state changed during the run"
                    .to_string(),
            });
        }

        let doc = self
            .images
            .get_mut(&ticket.target)
            .ok_or(SessionError::NoActiveImage)?;
        doc.slices = image.slices;
        let (snapshot, mark_dirty) = plugin_undo_policy(
            filter_flags,
            ticket.pre_slices,
            ticket.expected.slices.len(),
            doc.snapshot.take(),
        );
        if mark_dirty {
            doc.clear_snapshot();
            self.dirty_images.insert(ticket.target);
        }
        doc.snapshot = snapshot;
        self.bump_image_revision(ticket.target);

        let safe_class = run_class.replace(['\n', '\r'], " ");
        if let Some(options) = &ticket.macro_options {
            let command = if ticket.command.is_empty() {
                &run_class
            } else {
                &ticket.command
            };
            self.macro_recorder.push(format!(
                "run(\"{}\", \"{}\");",
                macro_string(command),
                macro_string(options)
            ));
        } else {
            self.macro_recorder.push(format!(
                "// Java plugin filter {safe_class}: macro replay is not supported"
            ));
        }

        Ok(PluginFilterOutcome {
            class_name: run_class,
            arg: run_arg,
            filter_flags,
            run_invocations,
            final_setup_called,
            stdout,
            stderr,
        })
    }

    pub fn lookup_command_spec(label: &str) -> Option<&'static CommandSpec> {
        COMMAND_SPECS.iter().find(|spec| spec.label == label)
    }

    pub fn active_doc(&self) -> Result<&ImageDocument, SessionError> {
        let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
        self.images.get(&id).ok_or(SessionError::NoActiveImage)
    }

    pub fn active_doc_mut(&mut self) -> Result<&mut ImageDocument, SessionError> {
        let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
        self.bump_image_revision(id);
        self.images.get_mut(&id).ok_or(SessionError::NoActiveImage)
    }

    fn dispatch_zproject(
        &mut self,
        options: ij_core::ZProjectionOptions,
        dialog_fields: Option<[String; 2]>,
        all_frames: bool,
    ) -> Result<CommandOutcome, SessionError> {
        let (stack_size, record_all, new_doc) = {
            let doc = self.active_doc()?;
            let base = format!("{}{}", options.method.title_prefix(), doc.title);
            // WindowManager.makeUniqueName (WindowManager.java
            // 385-387): the prefixed title is kept unless another
            // image already uses it.
            let titles: Vec<&str> = self.images.values().map(|doc| doc.title.as_str()).collect();
            let title = if titles.iter().any(|title| *title == base) {
                default_duplicate_title(&titles, &base)
            } else {
                base
            };
            (
                ij_core::zproject::projection_depth(doc),
                all_frames && doc.n_slices > 1 && doc.n_frames > 1,
                ij_core::zproject::project_frames(doc, &options, title, all_frames)?,
            )
        };
        let new_id = self.insert_doc(new_doc);
        self.dirty_images.insert(new_id);
        // GenericDialog smart recording only emits the Start/Stop
        // slice fields when the typed text differs from the defaults
        // (ZProjector.java 164-172, GenericDialog.java 1203-1205);
        // the Projection type choice is recorded unconditionally
        // after smart recording is switched off
        // (ZProjector.java 172-173).
        let mut parts = Vec::new();
        let fields = dialog_fields.unwrap_or_else(|| {
            [
                format_scale_number(options.start_slice),
                format_scale_number(options.stop_slice),
            ]
        });
        for (key, text, default) in [
            ("start", &fields[0], "1".to_string()),
            ("stop", &fields[1], stack_size.to_string()),
        ] {
            if *text != default {
                let mut recorded = text.as_str();
                if let Some(value) = recorded.strip_suffix(".0") {
                    recorded = value;
                }
                if let Some(value) = recorded.strip_suffix(".00") {
                    recorded = value;
                }
                parts.push(format!(
                    "{key}={}",
                    if recorded.is_empty() {
                        "[]".into()
                    } else {
                        macro_option_value(recorded)
                    }
                ));
            }
        }
        parts.push(format!(
            "projection={}",
            macro_option_value(options.method.label())
        ));
        if record_all {
            parts.push("all".into());
        }
        self.macro_recorder.push(format!(
            "run(\"Z Project...\", \"{}\");",
            macro_string(&parts.join(" "))
        ));
        Ok(CommandOutcome::ImageOpened(new_id))
    }

    /// `ImagesToStack.convertImagesToStack` (ImagesToStack.java 36-116) plus
    /// `convert` (118-253). `macro_without_options` selects the branch where
    /// Java skips the dialog, forces `keep=false` and rejects differing sizes.
    fn dispatch_images_to_stack(
        &mut self,
        options: ij_core::ImagesToStackOptions,
        macro_without_options: bool,
    ) -> Result<CommandOutcome, SessionError> {
        let ids = self.image_ids();
        // `ImagesToStackPlan::included` indexes the eligible 2D windows, i.e.
        // `WindowManager.getIDList` with the stacks removed
        // (ImagesToStack.java 60-66), so the ids used to close the sources must
        // be built from that same filter. Using the full id list here would
        // close a stack window and leave a merged 2D image open.
        let eligible_ids: Vec<ImageId> = ids
            .iter()
            .copied()
            .filter(|id| {
                self.images
                    .get(id)
                    .is_some_and(|doc| doc.stack_size() == 1)
            })
            .collect();
        let (output, sizes_differ) = {
            let docs: Vec<&ImageDocument> =
                ids.iter().filter_map(|id| self.images.get(id)).collect();
            // `sizesDiffer` is computed before the "Title contains" filter is
            // applied (ImagesToStack.java 78-79 vs 108-113), so it decides
            // whether the dialog shows the Method choice and Bicubic checkbox
            // and therefore whether the recorder writes them.
            let unfiltered = ij_core::images_to_stack_plan(
                &docs,
                &ij_core::ImagesToStackOptions {
                    title_filter: String::new(),
                    ..options.clone()
                },
            )?;
            if macro_without_options && unfiltered.sizes_differ() {
                return Err(ij_core::StackConvertError::SizeMismatch.into());
            }
            let output = ij_core::images_to_stack(&docs, &options, options.name.clone())?;
            (output, unfiltered.sizes_differ())
        };
        let doc = output.document;
        // ImagesToStack.java 208-211: the sources are closed inside the
        // conversion loop, before the new window is created. `included` holds
        // positions in `eligible_ids`, not in `ids`.
        if !options.keep {
            for &index in &output.included {
                self.close_image(eligible_ids[index]);
            }
        }
        // ImagesToStack never calls WindowManager.checkForDuplicateName, so a
        // new stack may share a title with an existing window
        // (ImagesToStack.java 240-252 creates the ImagePlus directly).
        let new_id = self.insert_doc(doc);
        self.dirty_images.insert(new_id);
        // GenericDialog smart recording (GenericDialog.java 1327-1336,
        // 1261-1271): string fields only when they differ from their default,
        // and checkboxes by their label's first word lowercased. The getters
        // run in dialog order (ImagesToStack.java 107-115), and
        // `Recorder.commandOptions` is a state machine: an unchanged field or
        // unchecked box only seeds the single-space placeholder when nothing
        // has been recorded yet (Recorder.java 521-531), while a changed field
        // appends to it verbatim (Recorder.java 472-482), which is why a
        // changed "Fill color:" after an unchanged "Name:" yields two spaces.
        let mut recorded: Option<String> = None;
        let record_option = |recorded: &mut Option<String>, key: &str, value: &str| {
            match recorded {
                Some(existing) => {
                    existing.push(' ');
                    existing.push_str(key);
                    existing.push('=');
                    existing.push_str(value);
                }
                None => *recorded = Some(format!("{key}={value}")),
            }
        };
        let record_flag = |recorded: &mut Option<String>, key: &str| match recorded {
            Some(existing) if existing != " " => {
                existing.push(' ');
                existing.push_str(key);
            }
            _ => *recorded = Some(key.to_string()),
        };
        // GenericDialog.getNextChoiceIndex records the choice only when it
        // differs from the dialog's initial index (GenericDialog.java
        // 1428-1436), and the choice only exists when the sizes differ.
        if sizes_differ && options.method != options.method_default {
            record_option(
                &mut recorded,
                "method",
                &format!("[{}]", options.method.label()),
            );
        }
        for (key, text, default) in [
            ("name", options.name.as_str(), "Stack"),
            ("title", options.title_filter.as_str(), ""),
            ("fill", options.fill.as_str(), ""),
        ] {
            if text != default {
                record_option(
                    &mut recorded,
                    key,
                    &if text.is_empty() {
                        "[]".to_string()
                    } else {
                        macro_option_value(text)
                    },
                );
            } else if recorded.is_none() {
                recorded = Some(" ".to_string());
            }
        }
        if sizes_differ {
            if options.bicubic {
                record_flag(&mut recorded, "bicubic");
            } else if recorded.is_none() {
                recorded = Some(" ".to_string());
            }
        }
        for (key, checked) in [
            ("use", options.titles_as_labels),
            ("keep", options.keep),
        ] {
            if checked {
                record_flag(&mut recorded, key);
            } else if recorded.is_none() {
                recorded = Some(" ".to_string());
            }
        }
        // `Recorder.saveCommand` writes `run("Images to Stack");` when the
        // dialog never ran, which is the macro-without-options branch
        // (ImagesToStack.java 80-86; Recorder.java 547-556).
        let line = if macro_without_options {
            "run(\"Images to Stack\");".to_string()
        } else {
            format!(
                "run(\"Images to Stack\", \"{}\");",
                macro_string(recorded.as_deref().unwrap_or(""))
            )
        };
        self.macro_recorder.push(line);
        Ok(CommandOutcome::ImageOpened(new_id))
    }

    /// `StackEditor.convertStackToImages` (StackEditor.java 240-310): every
    /// slice becomes its own window and the source stack is closed.
    fn dispatch_stack_to_images(&mut self) -> Result<CommandOutcome, SessionError> {
        let source_id = self.active_image.ok_or(SessionError::NoActiveImage)?;
        let images = {
            let source = self.images.get(&source_id).ok_or(SessionError::NoActiveImage)?;
            ij_core::stack_to_images(source)?
        };
        // StackEditor.java 291-297: the source is closed after the new windows
        // exist, so its title is still taken when the outputs are named.
        self.close_image(source_id);
        let mut ids = Vec::with_capacity(images.len());
        for doc in images {
            // StackEditor.convertStackToImages never calls
            // WindowManager.checkForDuplicateName, so two slices with the same
            // label produce two windows with the same title
            // (StackEditor.java 272-290).
            let id = self.insert_doc(doc);
            self.dirty_images.insert(id);
            ids.push(id);
        }
        self.macro_recorder.push("run(\"Stack to Images\");".into());
        Ok(CommandOutcome::ImagesOpened(ids))
    }

    fn dispatch_merge_channels(
        &mut self,
        options: MergeChannelsOptions,
    ) -> Result<CommandOutcome, SessionError> {
        let mut inputs = [None; 7];
        let mut args = Vec::new();
        for (slot, id) in options.sources.iter().enumerate() {
            if let Some(id) = id {
                let doc = self.get_image(*id).ok_or(SessionError::NoActiveImage)?;
                inputs[slot] = Some(doc);
                args.push(format!("c{}={}", slot + 1, macro_option_value(&doc.title)));
            }
        }
        for (enabled, flag) in [
            (options.create_composite, "create"),
            (options.keep, "keep"),
            (options.ignore_luts, "ignore"),
        ] {
            if enabled {
                args.push(flag.to_owned());
            }
        }
        let result = ij_core::merge_channels(inputs, options.create_composite, options.ignore_luts)?;
        let outcome = match result {
            ij_core::ChannelMerge::Image(doc) => {
                let output = self.insert_doc(doc);
                if !options.keep {
                    for id in options.sources.into_iter().flatten() {
                        self.close_image(id);
                    }
                }
                CommandOutcome::ImageOpened(output)
            }
            ij_core::ChannelMerge::ShowComposite(slot) => {
                let id = options.sources[slot].ok_or(SessionError::NoActiveImage)?;
                if let Some(display) = self
                    .get_image_mut(id)
                    .and_then(|doc| doc.composite_display.as_mut())
                {
                    display.hidden.fill(false);
                    display.mode = ij_core::CompositeDisplayMode::Composite;
                }
                CommandOutcome::Updated
            }
            ij_core::ChannelMerge::NoOutput => CommandOutcome::Updated,
        };
        self.macro_recorder
            .push(format!("run(\"Merge Channels...\", \"{}\");", args.join(" ")));
        Ok(outcome)
    }

    fn append_measurements(
        &mut self,
        roi_name: Option<&str>,
    ) -> Result<MeasurementSummary, SessionError> {
        let mut rows = self
            .active_doc()?
            .measure_rows_with_config(self.results.config)?;
        let stats = rows.last().cloned().ok_or(CoreError::EmptySelection)?;
        // Analyzer.saveResults writes the image name into the Label
        // column when Display label is on (Analyzer.java 554-555).
        if self.results.config.contains(MeasurementFlags::LABELS) {
            let label = self.active_doc()?.results_label_with_roi(roi_name);
            self.results.row_labels = true;
            for row in &mut rows {
                row.label = label.clone();
            }
        }
        // Analyzer.saveResults clears the trailing summary rows before
        // it appends (Analyzer.java 544-548, 726-732).
        self.results.clear_summary();
        for row in rows {
            self.results.push(row);
        }
        Ok(stats)
    }

    pub fn dispatch(&mut self, cmd: Command) -> Result<CommandOutcome, SessionError> {
        match cmd {
            Command::NewRamp8Bit {
                title,
                width,
                height,
            } => {
                self.save_roi();
                let doc = ImageDocument::new_ramp_8bit(&title, width, height)?;
                self.macro_recorder.push(format!(
                    "newImage(\"{title}\", \"8-bit ramp\", {width}, {height}, 1);"
                ));
                let id = self.insert_doc(doc);
                self.dirty_images.insert(id);
                Ok(CommandOutcome::ImageOpened(id))
            }
            Command::NewImage {
                title,
                type_name,
                width,
                height,
                slices,
            } => {
                // NewImage.showDialog: slices clamp to >=1 and width/height
                // <1 abort with "Width and height must be >0"
                // (original_imagej/ij/gui/NewImage.java 429-433).
                if width < 1 || height < 1 {
                    return Err(SessionError::InvalidNewImageDimensions);
                }
                let (image_type, fill) = parse_new_image_type(&type_name)?;
                self.save_roi();
                let doc = ImageDocument::new_image(
                    &title,
                    image_type,
                    fill,
                    width,
                    height,
                    slices,
                    u64::from(self.next_id).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
                )?;
                // Recorder.appendNewImage writes the type plus lowercase fill
                // keyword (original_imagej/ij/plugin/frame/Recorder.java
                // 726-753); the recorded string replays identically through
                // the same parse.
                self.macro_recorder.push(format!(
                    "newImage(\"{}\", \"{}\", {width}, {height}, {});",
                    macro_string(&title),
                    macro_string(&type_name),
                    slices.max(1),
                ));
                let id = self.insert_doc(doc);
                self.dirty_images.insert(id);
                Ok(CommandOutcome::ImageOpened(id))
            }
            Command::ImportRaw { path, options } => {
                let doc = ij_io::load_raw(&path, options)?;
                use ij_io::RawType::*;
                let kind = match options.kind {
                    U8 => "8-bit",
                    I16 => "16-bit Signed",
                    U16 => "16-bit Unsigned",
                    I32 => "32-bit Signed",
                    U32 => "32-bit Unsigned",
                    F32 => "32-bit Real",
                    F64 => "64-bit Real",
                    Rgb => "24-bit RGB",
                    Bgr => "24-bit BGR",
                };
                self.macro_recorder.push(format!(
                    "run(\"Raw...\", \"open=[{}] image=[{kind}] width={} height={} offset={} number={} gap={}{}\");",
                    macro_string(&path.to_string_lossy()), options.width, options.height,
                    options.offset, options.images, options.gap,
                    if options.little_endian { " little-endian" } else { "" }
                ));
                self.save_roi();
                Ok(CommandOutcome::ImageOpened(self.insert_doc(doc)))
            }
            Command::ImportTextImage { path } => {
                let doc = ij_io::load_text_image(&path)?;
                self.macro_recorder.push(format!(
                    "run(\"Text Image... \", \"open=[{}]\");", macro_string(&path.to_string_lossy())
                ));
                self.save_roi();
                Ok(CommandOutcome::ImageOpened(self.insert_doc(doc)))
            }
            Command::SaveRaw { path, little_endian } => {
                ij_io::save_raw(&path, self.active_doc()?, little_endian)?;
                let order = if little_endian { "save" } else { " " };
                self.macro_recorder.push(format!(r#"run("Input/Output...", "{order}");"#));
                self.macro_recorder.push(format!(
                    r#"saveAs("Raw", "{}");"#, macro_string(&path.to_string_lossy())
                ));
                Ok(CommandOutcome::Saved(path))
            }
            Command::SaveTextImage { path } => {
                let config = &self.results.config;
                let mut precision = i32::from(config.precision);
                if config.contains(MeasurementFlags::SCIENTIFIC_NOTATION) {
                    precision = -precision;
                }
                ij_io::save_text_image(&path, self.active_doc()?, precision)?;
                self.macro_recorder.push(format!(
                    r#"run("Set Measurements...", "{}");"#,
                    measurement_macro_options(*config)
                ));
                self.macro_recorder.push(format!(
                    r#"saveAs("Text Image", "{}");"#,
                    macro_string(&path.to_string_lossy())
                ));
                Ok(CommandOutcome::Saved(path))
            }
            Command::OpenTiff { path } | Command::OpenImage { path } => {
                self.save_roi();
                let remembered_path = std::path::absolute(&path)?;
                let doc = load_image(&path)?;
                self.macro_recorder
                    .push(format!("open(\"{}\");", macro_string(&path.to_string_lossy())));
                let id = self.insert_doc(doc);
                self.set_dirty(id, false);
                self.saved_image_paths.insert(id, remembered_path);
                Ok(CommandOutcome::ImageOpened(id))
            }
            Command::Revert => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let path = self
                    .saved_image_paths
                    .get(&id)
                    .cloned()
                    .ok_or(SessionError::NoSavedTiffPath)?;
                let saved_roi = self
                    .images
                    .get(&id)
                    .ok_or(SessionError::NoActiveImage)?
                    .roi
                    .clone();
                let mut reverted = load_image(&path)?;
                reverted.roi = saved_roi;
                self.images.insert(id, reverted);
                self.preview_display_ranges.remove(&id);
                self.set_dirty(id, false);
                self.bump_image_revision(id);
                self.macro_recorder.push("run(\"Revert\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::SaveTiff { path } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                self.save_image_as(id, &path, RasterSaveFormat::Tiff)?;
                Ok(CommandOutcome::Saved(path))
            }
            Command::SavePng { path } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                self.save_image_as(id, &path, RasterSaveFormat::Png)?;
                Ok(CommandOutcome::Saved(path))
            }
            Command::SaveJpeg { path } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                self.save_image_as(id, &path, RasterSaveFormat::Jpeg)?;
                Ok(CommandOutcome::Saved(path))
            }
            Command::SaveGif { path } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                self.save_image_as(id, &path, RasterSaveFormat::Gif)?;
                Ok(CommandOutcome::Saved(path))
            }
            Command::SaveBmp { path } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                self.save_image_as(id, &path, RasterSaveFormat::Bmp)?;
                Ok(CommandOutcome::Saved(path))
            }
            Command::SetDisplayRange { min, max } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let preview_original = self.preview_display_ranges.remove(&id);
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let range = DisplayRange { min, max };
                    let changed = preview_original.unwrap_or(doc.display_range) != range;
                    doc.set_display_range(range);
                    changed
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder
                    .push(format!("setMinAndMax({min}, {max});"));
                Ok(CommandOutcome::Updated)
            }
            Command::PreviewDisplayRange { min, max } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let original = self.images.get(&id).ok_or(SessionError::NoActiveImage)?.display_range;
                self.preview_display_ranges.entry(id).or_insert(original);
                self.active_doc_mut()?.set_display_range(DisplayRange { min, max });
                Ok(CommandOutcome::Updated)
            }
            Command::ApplyDisplayLut => {
                if let Some(id) = self.active_image {
                    self.preview_display_ranges.remove(&id);
                }
                self.active_doc_mut()?.apply_display_lut()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Apply LUT\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::InvertLut => {
                self.active_doc_mut()?.invert_lut()?;
                self.macro_recorder.push("run(\"Invert LUT\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::InvertLuts => {
                self.active_doc_mut()?.invert_luts()?;
                self.macro_recorder.push("run(\"Invert LUTs\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::EnhanceContrast { options } => {
                let options = options.for_image(self.active_doc()?);
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let was_unsaved = self.unsaved_contrast.contains(&id);
                let doc = self.active_doc_mut()?;
                let changed = doc.enhance_contrast(options)?;
                doc.snapshot_contrast_unsaved = doc.snapshot.is_some().then_some(was_unsaved);
                if changed {
                    self.unsaved_contrast.insert(id);
                }
                let mut args = format!("saturated={}", format_scale_number(options.saturated));
                for (enabled, key) in [
                    (options.normalize, "normalize"),
                    (options.update, "update"),
                    (options.equalize, "equalize"),
                    (options.process_all, "process_all"),
                    (options.use_stack_histogram, "use"),
                ] {
                    if enabled {
                        args.push(' ');
                        args.push_str(key);
                    }
                }
                self.macro_recorder.push(format!(r#"run("Enhance Contrast...", "{args}");"#));
                Ok(CommandOutcome::Updated)
            }
            Command::AutoDisplayRange { min, max } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let preview_original = self.preview_display_ranges.remove(&id);
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let range = DisplayRange { min, max };
                    let changed = preview_original.unwrap_or(doc.display_range) != range;
                    doc.set_display_range(range);
                    changed
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("run(\"Enhance Contrast\", \"saturated=0.35\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ResetDisplayRange { min, max } => {
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let preview_original = self.preview_display_ranges.remove(&id);
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let range = DisplayRange { min, max };
                    let changed = preview_original.unwrap_or(doc.display_range) != range;
                    doc.set_display_range(range);
                    changed
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("resetMinAndMax();".into());
                Ok(CommandOutcome::Updated)
            }
            Command::MakeRectRoi {
                x,
                y,
                width,
                height,
            } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_rect_roi(x, y, width, height)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder
                    .push(format!("makeRectangle({x}, {y}, {width}, {height});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakeOvalRoi {
                x,
                y,
                width,
                height,
            } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_oval_roi(x, y, width, height)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder
                    .push(format!("makeOval({x}, {y}, {width}, {height});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakePointRoi { points } => {
                if points.is_empty() {
                    return Err(CoreError::EmptySelection.into());
                }
                self.active_doc_mut()?.roi = Some(Roi::Point(PointRoi {
                    points: points.clone(),
                }));
                self.mark_active_dirty();
                if points.len() == 1 {
                    self.macro_recorder
                        .push(format!("makePoint({}, {});", points[0].0, points[0].1));
                } else {
                    let xs = points
                        .iter()
                        .map(|p| p.0.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let ys = points
                        .iter()
                        .map(|p| p.1.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.macro_recorder.push(format!(
                        "makeSelection(\"point\", newArray({xs}), newArray({ys}));"
                    ));
                }
                Ok(CommandOutcome::Updated)
            }
            Command::MakeAngleRoi { points } => {
                self.active_doc_mut()?.roi = Some(Roi::Angle(AngleRoi { points }));
                self.mark_active_dirty();
                let xs = points
                    .iter()
                    .map(|p| p.0.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let ys = points
                    .iter()
                    .map(|p| p.1.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.macro_recorder.push(format!(
                    "makeSelection(\"angle\", newArray({xs}), newArray({ys}));"
                ));
                Ok(CommandOutcome::Updated)
            }
            Command::MakePolygonRoi { points } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_polygon_roi(&points)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                let coords = points
                    .iter()
                    .map(|(x, y)| format!("{x}, {y}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.macro_recorder.push(format!("makePolygon({coords});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakeFreehandRoi { points } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_polygon_roi(&points)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                Ok(CommandOutcome::Updated)
            }
            Command::MakeWandRoi { x, y, points } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_polygon_roi(&points)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push(format!("doWand({x}, {y});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakeLineRoi { x1, y1, x2, y2 } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_line_roi(x1, y1, x2, y2);
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder
                    .push(format!("makeLine({x1}, {y1}, {x2}, {y2});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakePolylineRoi { points } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_polyline_roi(&points, false)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                // Recorder.recordRoi emits multi-point makeLine for POLYLINE
                // (Recorder.java 397-424).
                let coords = points
                    .iter()
                    .map(|(x, y)| format!("{x}, {y}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.macro_recorder.push(format!("makeLine({coords});"));
                Ok(CommandOutcome::Updated)
            }
            Command::MakeFreelineRoi { points } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.set_polyline_roi(&points, true)?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                Ok(CommandOutcome::Updated)
            }
            Command::SelectAll => {
                self.save_roi();
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    doc.select_all()?;
                    doc.roi != before
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("run(\"Select All\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ClearRoi => {
                self.save_roi();
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let changed = doc.roi.is_some();
                    doc.clear_roi();
                    changed
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("run(\"Select None\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::RestoreSelection => {
                let changed = if let Some(prev) = self.previous_roi.clone() {
                    let doc = self.active_doc_mut()?;
                    let before = doc.roi.clone();
                    let restored = doc.restore_roi(&prev);
                    restored && doc.roi != before
                } else {
                    false
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("run(\"Restore Selection\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::RoiManagerAdd => {
                let image_id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let doc = self.active_doc()?;
                let roi = doc.roi.clone().ok_or(SessionError::NoActiveRoi)?;
                let entry = NamedRoi {
                    name: roi_manager_label(doc, &roi),
                    roi,
                    source_image: image_id,
                    slice: doc.current_slice,
                    stack_positioned: doc.stack_size() > 1,
                    hyperstack_position: doc.is_hyperstack().then_some(doc.position),
                };
                self.roi_manager.push(entry);
                self.roi_manager_selected.clear();
                self.macro_recorder.push("roiManager(\"Add\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::RoiManagerSelect { index } => {
                let Some(entry) = self.roi_manager.get(index).cloned() else {
                    return Ok(CommandOutcome::Updated);
                };
                let doc = self.active_doc_mut()?;
                entry.restore_position(doc)?;
                let mut roi = entry.roi;
                let (x, y, width, height) = roi.bounds();
                if x >= doc.width as i32
                    || y >= doc.height as i32
                    || x.saturating_add(width) < 0
                    || y.saturating_add(height) < 0
                {
                    roi.set_location((doc.width as i32 - width) / 2, (doc.height as i32 - height) / 2);
                }
                let changed = doc.roi.as_ref() != Some(&roi);
                doc.roi = Some(roi);
                if changed {
                    self.mark_active_dirty();
                }
                self.roi_manager_selected = vec![index];
                self.macro_recorder
                    .push(format!("roiManager(\"Select\", {index});"));
                Ok(CommandOutcome::Updated)
            }
            Command::RoiManagerDelete { indices } => {
                let mut selected = if indices.is_empty() {
                    (0..self.roi_manager.len()).collect::<Vec<_>>()
                } else {
                    indices
                };
                selected.sort_unstable();
                selected.dedup();
                for index in selected.into_iter().rev() {
                    if index < self.roi_manager.len() {
                        self.roi_manager.remove(index);
                    }
                }
                self.roi_manager_selected.clear();
                self.macro_recorder.push("roiManager(\"Delete\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::RoiManagerMeasure { indices } => {
                let selected = if indices.is_empty() {
                    (0..self.roi_manager.len()).collect::<Vec<_>>()
                } else {
                    indices
                };
                let entries = selected
                    .into_iter()
                    .filter_map(|index| self.roi_manager.get(index).cloned())
                    .collect::<Vec<_>>();
                let doc = self.active_doc()?;
                let current_slice = doc.current_slice;
                let change_slices = doc.stack_size() > 1
                    && entries.iter().any(|entry| entry.hyperstack_position.is_some()
                        || (entry.stack_positioned && entry.slice > 1));
                for entry in &entries {
                    {
                        let doc = self.active_doc_mut()?;
                        if change_slices {
                            entry.restore_position(doc)?;
                        }
                        doc.roi = Some(entry.roi.clone());
                    }
                    self.append_measurements(Some(&entry.name))?;
                }
                if !entries.is_empty() {
                    self.active_doc_mut()?.set_slice(current_slice as i32)?;
                }
                if entries.len() > 1 {
                    self.active_doc_mut()?.clear_roi();
                }
                if !entries.is_empty() {
                    self.macro_recorder.push("roiManager(\"Measure\");".into());
                }
                Ok(CommandOutcome::Updated)
            }
            Command::SetForegroundColor { color } => {
                self.foreground_color = color;
                self.macro_recorder
                    .push(format!("setForegroundColor({}, {}, {});", color[0], color[1], color[2]));
                Ok(CommandOutcome::Updated)
            }
            Command::SetBackgroundColor { color } => {
                self.background_color = color;
                self.macro_recorder
                    .push(format!("setBackgroundColor({}, {}, {});", color[0], color[1], color[2]));
                Ok(CommandOutcome::Updated)
            }
            Command::Copy | Command::Cut => {
                let cut = matches!(cmd, Command::Cut);
                if cut && !self.active_doc()?.roi.as_ref().is_some_and(|r| r.is_area()) {
                    return Err(ij_core::CoreError::InvalidOperation("Cut requires an area selection").into());
                }
                self.clipboard = Some(self.active_doc()?.copy_selection()?);
                if cut {
                    let color = self.background_color;
                    self.active_doc_mut()?.clear_roi_or_plane(color)?;
                    self.mark_active_dirty();
                }
                self.macro_recorder.push(format!("run(\"{}\");", if cut {"Cut"} else {"Copy"}));
                Ok(CommandOutcome::Updated)
            }
            Command::Paste => {
                if let Some(buffer) = self.clipboard.clone() {
                    self.active_doc_mut()?.paste_selection(&buffer)?;
                    self.mark_active_dirty();
                }
                self.macro_recorder.push("run(\"Paste\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Fill => {
                let color = self.foreground_color;
                self.active_doc_mut()?.fill_roi_or_plane(color)?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Fill\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Clear => {
                let color = self.background_color;
                self.active_doc_mut()?.clear_roi_or_plane(color)?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Clear\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ClearOutside { whole_stack } => {
                let is_stack;
                {
                    let color = self.background_color;
                    let doc = self.active_doc_mut()?;
                    doc.clear_outside_stack(color, whole_stack)?;
                    is_stack = doc.stack_size() > 1;
                }
                self.mark_active_dirty();
                if is_stack {
                    if whole_stack {
                        self.macro_recorder
                            .push("run(\"Clear Outside\", \"stack\");".into());
                    } else {
                        self.macro_recorder
                            .push("run(\"Clear Outside\", \"slice\");".into());
                    }
                } else {
                    self.macro_recorder
                        .push("run(\"Clear Outside\");".into());
                }
                Ok(CommandOutcome::Updated)
            }
            Command::CreateMask => {
                let (mask_doc, from_threshold) = {
                    let doc = self.active_doc()?;
                    let is_select_all_rect = matches!(
                        &doc.roi,
                        Some(Roi::Rect(r))
                            if r.x <= 0
                                && r.y <= 0
                                && r.width >= doc.width as i32
                                && r.height >= doc.height as i32
                    );
                    let from_thresh = (doc.roi.is_none() || is_select_all_rect) && doc.threshold.is_some();
                    (doc.create_mask()?, from_thresh)
                };

                // Selection.java 605-612: if ROI mask and a "Mask" window already
                // exists with 8-bit depth and same dimensions, OR into it.
                if !from_threshold {
                    if let Some(existing_id) = self.image_id_by_title("Mask") {
                        let existing = self.images.get_mut(&existing_id).unwrap();
                        if existing.stack_size() == 1
                            && existing.width == mask_doc.width
                            && existing.height == mask_doc.height
                        {
                            if let (PixelPlane::Gray8(dest), PixelPlane::Gray8(src)) =
                                (&mut existing.slices[0], &mask_doc.slices[0])
                            {
                                for (d, s) in dest.iter_mut().zip(src.iter()) {
                                    *d |= *s;
                                }
                                self.active_image = Some(existing_id);
                                self.mark_active_dirty();
                                self.macro_recorder.push("run(\"Create Mask\");".into());
                                return Ok(CommandOutcome::ImageOpened(existing_id));
                            }
                        }
                    }
                }

                let id = self.insert_doc(mask_doc);
                self.macro_recorder.push("run(\"Create Mask\");".into());
                Ok(CommandOutcome::ImageOpened(id))
            }
            Command::CreateSelection => {
                let doc = self.active_doc_mut()?;
                doc.create_selection(true)?;
                self.mark_active_dirty();
                self.macro_recorder
                    .push("run(\"Create Selection\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Draw => {
                let color = self.foreground_color;
                self.active_doc_mut()?.draw_roi(color)?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Draw\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::SetDimensions {
                channels,
                slices,
                frames,
            } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let before = (doc.n_channels, doc.n_slices, doc.n_frames);
                    doc.set_dimensions(channels, slices, frames)?;
                    before != (doc.n_channels, doc.n_slices, doc.n_frames)
                };
                if changed {
                    self.mark_active_dirty();
                }
                self.macro_recorder
                    .push(format!("setDimensions({channels}, {slices}, {frames});"));
                Ok(CommandOutcome::Updated)
            }
            Command::SetPosition {
                channel,
                slice,
                frame,
            } => {
                let doc = self.active_doc_mut()?;
                doc.set_position(channel, slice, frame);
                self.macro_recorder
                    .push(format!("setPosition({channel}, {slice}, {frame});"));
                Ok(CommandOutcome::Updated)
            }
            Command::SetSlice { index } => {
                let doc = self.active_doc_mut()?;
                // The macro function setSlice, not ImagePlus.setSlice: on a
                // hyperstack it moves to the C/Z/T position for that index
                // (Functions.java 3544-3560).
                doc.set_slice_macro(index)?;
                self.macro_recorder.push(format!("setSlice({index});"));
                Ok(CommandOutcome::Updated)
            }
            Command::NavigateSlice { index } => {
                let doc = self.active_doc_mut()?;
                // ImagePlus.setSlice is the interactive display path; it
                // discards the processor snapshot but records no macro.
                doc.set_slice(index)?;
                Ok(CommandOutcome::Updated)
            }
            Command::NavigatePosition {
                channel,
                slice,
                frame,
            } => {
                let doc = self.active_doc_mut()?;
                // ImagePlus.setPosition is the interactive hyperstack display path;
                // discards the processor snapshot but records no macro.
                doc.set_position(channel, slice, frame);
                Ok(CommandOutcome::Updated)
            }
            Command::ImageCalculator {
                title1,
                title2,
                operation,
                create_window,
                float_result,
                process_stack,
            } => {
                let id1 = self
                    .image_id_by_title(&title1)
                    .ok_or_else(|| SessionError::UnknownCommand(format!(
                        "Image Calculator: no image titled {title1:?}"
                    )))?;
                let id2 = self
                    .image_id_by_title(&title2)
                    .ok_or_else(|| SessionError::UnknownCommand(format!(
                        "Image Calculator: no image titled {title2:?}"
                    )))?;
                // calculate() only reads image2, but the blit routes through
                // its TypeConverter conversions with image2 metadata intact.
                let other = self
                    .images
                    .get(&id2)
                    .ok_or(SessionError::NoActiveImage)?
                    .clone();
                let stack_size1 = self
                    .images
                    .get(&id1)
                    .map(|doc| doc.stack_size())
                    .unwrap_or(1);
                // ImageCalculator.java 148-149: a float result forces a new
                // window unless both images are 32-bit. The recorded `create`
                // and `32-bit` options are these effective values (the static
                // fields hold them by the time Recorder runs, 176-179).
                let (effective_create, float_result) = self.images[&id1]
                    .calculator_options(&other, create_window, float_result);
                let outcome = {
                    let doc = self
                        .images
                        .get_mut(&id1)
                        .ok_or(SessionError::NoActiveImage)?;
                    doc.image_calculate(
                        &other,
                        operation,
                        create_window,
                        float_result,
                        process_stack,
                    )?
                };
                let result_id = match outcome {
                    Some(new_doc) => {
                        let new_id = self.insert_doc(new_doc);
                        self.dirty_images.insert(new_id);
                        Some(new_id)
                    }
                    None => {
                        // doOperation/doStackOperation select img1's window
                        // when the result stays in it (248-253, 211-215).
                        self.set_active_image(id1)?;
                        self.dirty_images.insert(id1);
                        self.bump_image_revision(id1);
                        None
                    }
                };
                let mut options = operation.java_name().to_string();
                if effective_create {
                    options.push_str(" create");
                }
                if float_result {
                    options.push_str(" 32-bit");
                }
                // calculate() sets stackOp only for a whole-stack dialog run
                // (161-172); both stacks equal, image2 may be a single slice.
                if process_stack && stack_size1 > 1 {
                    options.push_str(" stack");
                }
                self.macro_recorder.push(format!(
                    "imageCalculator(\"{options}\", \"{}\",\"{}\");",
                    macro_string(&title1),
                    macro_string(&title2)
                ));
                match result_id {
                    Some(new_id) => Ok(CommandOutcome::ImageOpened(new_id)),
                    None => Ok(CommandOutcome::Updated),
                }
            }
            Command::Math {
                operation,
                whole_stack,
            } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.apply_math(operation, whole_stack)?;
                let mut options = operation
                    .value()
                    .map(|v| {
                        let value = if v == f64::INFINITY {
                            "Infinity".to_string()
                        } else if v == f64::NEG_INFINITY {
                            "-Infinity".to_string()
                        } else {
                            v.to_string()
                        };
                        format!("value={value}")
                    })
                    .unwrap_or_default();
                if is_stack {
                    if !options.is_empty() {
                        options.push(' ');
                    }
                    options.push_str(if whole_stack { "stack" } else { "slice" });
                }
                let suffix = if operation.value().is_some() {
                    "..."
                } else {
                    ""
                };
                let name = operation.name();
                let recorded = if options.is_empty() {
                    format!("run(\"{name}{suffix}\");")
                } else {
                    format!("run(\"{name}{suffix}\", \"{options}\");")
                };
                self.macro_recorder.push(recorded);
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Invert => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.invert();
                // Running Invert on a stack asks "Process Stack?"; the
                // slice-only answer is recorded as the `slice` option
                // (IJ.java 1287-1291). A single image records no options.
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Invert\", \"slice\");".into());
                } else {
                    self.macro_recorder.push("run(\"Invert\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::FlipHorizontal { whole_stack } => {
                self.active_doc_mut()?.flip_horizontal(whole_stack);
                self.record_transform("Flip Horizontally", whole_stack);
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::FlipVertical { whole_stack } => {
                self.active_doc_mut()?.flip_vertical(whole_stack);
                self.record_transform("Flip Vertically", whole_stack);
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Rotate90Right => {
                self.active_doc_mut()?.rotate_90_right();
                self.macro_recorder.push("run(\"Rotate 90 Degrees Right\");".into());
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Rotate90Left => {
                self.active_doc_mut()?.rotate_90_left();
                self.macro_recorder.push("run(\"Rotate 90 Degrees Left\");".into());
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Rotate { options } => {
                let background_color = self.background_color;
                self.active_doc_mut()?.rotate_arbitrary(options, background_color)?;
                let mut macro_options = format!(
                    "angle={} grid={} interpolation={}",
                    options.angle,
                    options.grid_lines,
                    options.interpolation.java_name()
                );
                if options.fill_with_background {
                    macro_options.push_str(" fill");
                }
                if options.enlarge {
                    macro_options.push_str(" enlarge");
                }
                if self.active_doc()?.stack_size() > 1 {
                    macro_options.push_str(if options.whole_stack { " stack" } else { " slice" });
                }
                self.macro_recorder.push(format!("run(\"Rotate... \", \"{macro_options}\");"));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Size {
                width,
                height,
                depth,
                time,
                constrain,
                average_when_downsizing,
                interpolation,
            } => {
                let source = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let doc = self.active_doc()?;
                let (src_width, src_height) = doc
                    .roi
                    .as_ref()
                    .filter(|roi| roi.is_area())
                    .and_then(|roi| roi.clipped_bounds(doc.width, doc.height).ok())
                    .map(|(_, _, w, h)| (w, h))
                    .unwrap_or((doc.width, doc.height));
                let width = if width == 0 && constrain {
                    ((height as f64 * src_width as f64 / src_height as f64).round() as u32).max(1)
                } else {
                    width
                };
                let height = if constrain {
                    ((width as f64 * src_height as f64 / src_width as f64).round() as u32).max(1)
                } else {
                    height
                };
                if width
                    .checked_mul(height)
                    .is_none_or(|n| n == 0 || n > i32::MAX as u32)
                {
                    return Err(ij_core::CoreError::InvalidOperation(
                        "Width or height are invalid.",
                    )
                    .into());
                }
                let hyper = doc.is_hyperstack();
                let old_depth = if hyper {
                    doc.n_slices
                } else {
                    doc.stack_size() as u32
                };
                let change_z =
                    depth.filter(|&d| d > 0 && d != old_depth && (!hyper || old_depth > 1));
                let change_t =
                    time.filter(|&t| hyper && doc.n_frames > 1 && t > 0 && t != doc.n_frames);
                let xy = width != doc.width || height != doc.height || doc.roi.is_some();
                let outcome = if change_z.is_some() || change_t.is_some() {
                    // Resizer.java 197-206 closes the original only after both passes succeed.
                    let mut resized = doc.clone();
                    if xy {
                        resized.resize_image(
                            width,
                            height,
                            interpolation,
                            average_when_downsizing,
                        )?;
                    }
                    if let Some(z) = change_z {
                        resized.resize_depth(z, interpolation, average_when_downsizing)?;
                    }
                    if let Some(t) = change_t {
                        resized.resize_stack_axis(
                            t,
                            true,
                            interpolation,
                            average_when_downsizing,
                        )?;
                    }
                    self.close_image(source);
                    CommandOutcome::ImageOpened(self.insert_doc(resized))
                } else {
                    if xy {
                        self.active_doc_mut()?.resize_image(
                            width,
                            height,
                            interpolation,
                            average_when_downsizing,
                        )?;
                        self.mark_active_dirty();
                    }
                    CommandOutcome::Updated
                };
                let mut options = format!("width={width} height={height}");
                if let Some(d) = depth {
                    options.push_str(&format!(" depth={d}"));
                }
                if let Some(t) = time {
                    options.push_str(&format!(" time={t}"));
                }
                if constrain {
                    options.push_str(" constrain");
                }
                if average_when_downsizing {
                    options.push_str(" average");
                }
                options.push_str(&format!(" interpolation={}", interpolation.java_name()));
                self.macro_recorder
                    .push(format!("run(\"Size...\", \"{options}\");"));
                Ok(outcome)
            }
            Command::Crop => {
                self.active_doc_mut()?.crop()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Crop\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::EditStackAxis {
                axis,
                delete,
                prepend,
            } => {
                self.active_doc_mut()?
                    .edit_stack_axis(axis, delete, prepend)?;
                self.mark_active_dirty();
                let (name, key) = if delete {
                    ("Delete", "delete")
                } else {
                    ("Add", "add")
                };
                let suffix = if prepend && !delete { " prepend" } else { "" };
                self.macro_recorder.push(format!(
                    r#"run("{name} Slice", "{key}={}{suffix}");"#,
                    axis.label()
                ));
                Ok(CommandOutcome::Updated)
            }
            Command::AddSlice {
                insert_before_current,
            } => {
                if self.active_doc()?.axis_dialog_required(false) {
                    let axis = ij_core::stack_edit::StackAxis::default_for(self.active_doc()?);
                    return self.dispatch(Command::EditStackAxis {
                        axis,
                        delete: false,
                        prepend: false,
                    });
                }
                self.active_doc_mut()?.add_slice(insert_before_current)?;
                self.mark_active_dirty();
                // StackEditor records no options, and Recorder.saveCommand
                // only emits setKeyDown("alt") for Open Next and Plot Profile
                // (Recorder.java 675-676), so Alt is not part of the macro.
                self.macro_recorder.push("run(\"Add Slice\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::DeleteSlice => {
                if self.active_doc()?.axis_dialog_required(true) {
                    let axis = ij_core::stack_edit::StackAxis::default_for(self.active_doc()?);
                    return self.dispatch(Command::EditStackAxis {
                        axis,
                        delete: true,
                        prepend: false,
                    });
                }
                self.active_doc_mut()?.delete_slice()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"Delete Slice\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Duplicate {
                title,
                duplicate_stack,
                first_slice,
                last_slice,
            } => {
                let source_id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let (new_doc, options) = {
                    let source = self
                        .images
                        .get(&source_id)
                        .ok_or(SessionError::NoActiveImage)?;
                    let existing_titles: Vec<&str> =
                        self.images.values().map(|doc| doc.title.as_str()).collect();
                    let resolved = title
                        .unwrap_or_else(|| default_duplicate_title(&existing_titles, &source.title));
                    let stack_size = source.stack_size() as u32;
                    // Duplicator.showDialog defaults an empty Range field to
                    // 1..stackSize and clamps typed values (Duplicator.java
                    // 530-558).
                    let range = if duplicate_stack {
                        let mut first = first_slice.unwrap_or(1).max(1);
                        let mut last = last_slice.unwrap_or(stack_size).min(stack_size);
                        if first > last {
                            first = 1;
                            last = stack_size;
                        }
                        Some((first, last))
                    } else {
                        None
                    };
                    let new_doc = source.duplicate(resolved.clone(), duplicate_stack, range)?;
                    // GenericDialog records Title, then the "Duplicate stack"
                    // checkbox key ("duplicate"), then Range (Recorder.java
                    // 472-480, trimKey at 545-553). A full-stack range equals
                    // the unchanged Range default, so smart recording omits it.
                    let mut options = format!("title={}", macro_option_value(&resolved));
                    if duplicate_stack && stack_size > 1 {
                        options.push_str(" duplicate");
                        if let Some((first, last)) = range {
                            if first != 1 || last != stack_size {
                                options.push_str(&format!(" range={first}-{last}"));
                            }
                        }
                    }
                    (new_doc, options)
                };
                let new_id = self.insert_doc(new_doc);
                self.dirty_images.insert(new_id);
                self.macro_recorder
                    .push(format!("run(\"Duplicate...\", \"{options}\");"));
                Ok(CommandOutcome::ImageOpened(new_id))
            }
            Command::ConvertTo8Bit => {
                self.active_doc_mut()?.convert_to_8bit();
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"8-bit\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ConvertTo16Bit => {
                self.active_doc_mut()?.convert_to_16bit()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"16-bit\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ConvertTo32Bit => {
                self.active_doc_mut()?.convert_to_32bit()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"32-bit\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::ConvertToRgb => {
                self.active_doc_mut()?.convert_to_rgb()?;
                self.mark_active_dirty();
                self.macro_recorder.push("run(\"RGB Color\");".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Smooth => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                // Smooth only touches the current slice: that is the "slice"
                // answer to the Process Stack? dialog, which the recorder saves
                // as the `slice` option (IJ.java 1287-1291).
                doc.smooth()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Smooth\", \"slice\");".into());
                } else {
                    self.macro_recorder.push("run(\"Smooth\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Sharpen => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                // Sharpen only touches the current slice: that is the "slice"
                // answer to the Process Stack? dialog, which the recorder saves
                // as the `slice` option (IJ.java 1287-1291).
                doc.sharpen()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Sharpen\", \"slice\");".into());
                } else {
                    self.macro_recorder.push("run(\"Sharpen\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Fft | Command::InverseFft => {
                let id = self.active_image_id().ok_or(SessionError::NoActiveImage)?;
                let doc = self.active_doc()?;
                let output = if let Some(fht) = self.transforms.get(&id) {
                    let inverse = fht.inverse_menu(doc)?;
                    self.active_doc_mut()?.clear_roi();
                    self.insert_doc(inverse)
                } else if matches!(cmd, Command::InverseFft) {
                    return Err(SessionError::MissingFht);
                } else {
                    let fht = ij_core::fft::Fht::forward(doc)?;
                    let mut spectrum = fht.spectrum()?;
                    spectrum.title = format!("FFT of {}", doc.title);
                    let output = self.insert_doc(spectrum);
                    self.transforms.insert(output, fht);
                    output
                };
                let label = if matches!(cmd, Command::InverseFft) { "Inverse FFT" } else { "FFT" };
                self.macro_recorder.push(format!(r#"run("{label}");"#));
                Ok(CommandOutcome::ImageOpened(output))
            }
            Command::FindEdges => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                // Find Edges only touches the current slice: that is the
                // "slice" answer to the Process Stack? dialog, which the
                // recorder saves as the `slice` option (IJ.java 1287-1291).
                doc.find_edges()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Find Edges\", \"slice\");".into());
                } else {
                    self.macro_recorder.push("run(\"Find Edges\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::SubtractBackground { options, whole_stack } => {
                let doc = self.active_doc_mut()?;
                let stack = doc.stack_size() > 1;
                let rgb = matches!(doc.plane(), PixelPlane::ColorRgb(_));
                doc.subtract_background(options, whole_stack)?;
                let mut args = format!("rolling={}", options.radius);
                for (enabled, flag) in [
                    (options.light, " light"), (rgb && options.separate, " separate"),
                    (options.create, " create"), (options.sliding, " sliding"),
                    (options.disable_smoothing, " disable"),
                ] {
                    if enabled { args.push_str(flag); }
                }
                if stack { args.push_str(if whole_stack { " stack" } else { " slice" }); }
                self.macro_recorder.push(format!(r#"run("Subtract Background...", "{args}");"#));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::GaussianBlur { sigma } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                // GaussianBlur only touches the current slice: that is the
                // "slice" answer to the Process Stack? dialog, which the
                // recorder appends as the `slice` option (IJ.java 1287-1291).
                doc.gaussian_blur(sigma)?;
                // Recorder.recordOption("sigma", value) uses the dialog field
                // text, and GenericDialog.trim strips trailing ".0"/".00"
                // (Recorder.java 472-480, GenericDialog.java 1243-1249).
                let sigma = format!("{sigma}");
                if is_stack {
                    self.macro_recorder.push(format!(
                        "run(\"Gaussian Blur...\", \"sigma={sigma} slice\");"
                    ));
                } else {
                    self.macro_recorder
                        .push(format!("run(\"Gaussian Blur...\", \"sigma={sigma}\");"));
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Median { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                // Only the current slice is filtered: that is the "slice"
                // answer to the Process Stack? dialog, which IJ.setupDialog
                // records as the `slice` option (IJ.java lines 1287-1291).
                doc.rank_filter(ij_core::RankFilterKind::Median, radius)?;
                // RankFilters.setup calls IJ.setupDialog before showDialog
                // records the Radius field (RankFilters.java 160, 116-145), so
                // the stack answer comes first: "slice radius=2".
                let prefix = if is_stack { "slice " } else { "" };
                self.macro_recorder
                    .push(format!("run(\"Median...\", \"{prefix}radius={radius}\");"));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Minimum { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.rank_filter(ij_core::RankFilterKind::Minimum, radius)?;
                let prefix = if is_stack { "slice " } else { "" };
                self.macro_recorder
                    .push(format!("run(\"Minimum...\", \"{prefix}radius={radius}\");"));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Maximum { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.rank_filter(ij_core::RankFilterKind::Maximum, radius)?;
                let prefix = if is_stack { "slice " } else { "" };
                self.macro_recorder
                    .push(format!("run(\"Maximum...\", \"{prefix}radius={radius}\");"));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Despeckle => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.despeckle()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Despeckle\", \"slice\");".into());
                } else {
                    self.macro_recorder.push("run(\"Despeckle\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::PreviewThreshold { lower, upper } => {
                let levels = self.active_doc_mut()?.set_threshold(ThresholdLevels { lower, upper });
                Ok(CommandOutcome::Thresholded(levels))
            }
            Command::SetThreshold { lower, upper } => {
                let upper = upper.max(lower);
                let is_float = matches!(self.active_doc()?.plane(), PixelPlane::Gray32(_));
                let levels = self.active_doc_mut()?.set_threshold(ThresholdLevels { lower, upper });
                let ThresholdLevels { lower, upper } = levels;
                // ThresholdAdjuster.java 800-819 records floating thresholds
                // through Recorder.record(double,double), and integer ones as raw.
                let recorded = if is_float {
                    let places = if lower.abs() < 0.0001 || upper.abs() < 0.0001 { 9 } else { 4 };
                    format!("setThreshold({lower:.places$}, {upper:.places$});")
                } else {
                    format!(
                        "setThreshold({}, {}, \"raw\");",
                        ij_core::format_ij_num(lower),
                        ij_core::format_ij_num(upper)
                    )
                };
                self.macro_recorder.push(recorded);
                Ok(CommandOutcome::Thresholded(levels))
            }
            Command::MakeBinary { black_background, stack_options } => {
                self.run_binary_conversion(black_background, stack_options, "Make Binary")
            }
            Command::ConvertToMask { black_background, stack_options } => {
                self.run_binary_conversion(black_background, stack_options, "Convert to Mask")
            }
            Command::BinaryErode {
                iterations,
                count,
                black_background,
                whole_stack,
            } => self.run_binary_morphology(
                ij_core::binary_morphology::BinaryMorphology::Erode,
                iterations,
                count,
                black_background,
                whole_stack,
            ),
            Command::BinaryDilate {
                iterations,
                count,
                black_background,
                whole_stack,
            } => self.run_binary_morphology(
                ij_core::binary_morphology::BinaryMorphology::Dilate,
                iterations,
                count,
                black_background,
                whole_stack,
            ),
            Command::BinaryOpen {
                iterations,
                count,
                black_background,
                whole_stack,
            } => self.run_binary_morphology(
                ij_core::binary_morphology::BinaryMorphology::Open,
                iterations,
                count,
                black_background,
                whole_stack,
            ),
            Command::BinaryClose {
                iterations,
                count,
                black_background,
                whole_stack,
            } => self.run_binary_morphology(
                ij_core::binary_morphology::BinaryMorphology::Close,
                iterations,
                count,
                black_background,
                whole_stack,
            ),
            Command::AutoThreshold {
                method,
                dark_background,
                histogram_16,
                stack,
            } => {
                let parsed = ij_core::AutoThresholdMethod::parse(&method)?;
                let (levels, display_range_changed) = {
                    let doc = self.active_doc_mut()?;
                    let display_range_before = doc.display_range;
                    let levels = doc.set_auto_threshold_with_options(
                        parsed,
                        dark_background,
                        histogram_16,
                        stack,
                    )?;
                    (levels, doc.display_range != display_range_before)
                };
                // resetMinAndMax() / ip.setMinAndMax(stackMin, stackMax)
                // change the display range that FileSaver persists
                // (ImageProcessor.java lines 642-647, IJ.java 1545).
                // Threshold state itself is not saved.
                if display_range_changed {
                    self.mark_active_dirty();
                }
                // ThresholdAdjuster.autoSetLevels builds
                // `method + (dark?" dark":"") + (hist16?" 16-bit":"")
                // + (stack?" stack":"")` and records it with
                // Recorder.record("setAutoThreshold", ...)
                // (ThresholdAdjuster.java lines 502-528).
                let mut options = parsed.as_str().to_string();
                if dark_background {
                    options.push_str(" dark");
                }
                if histogram_16 {
                    options.push_str(" 16-bit");
                }
                if stack {
                    options.push_str(" stack");
                }
                self.macro_recorder
                    .push(format!("setAutoThreshold(\"{options}\");"));
                Ok(CommandOutcome::Thresholded(levels))
            }
            Command::ResetThreshold => {
                let doc = self.active_doc_mut()?;
                doc.reset_threshold();
                // ThresholdAdjuster.reset calls Recorder.record("resetThreshold")
                // (ThresholdAdjuster.java 740-745).
                self.macro_recorder.push("resetThreshold();".into());
                Ok(CommandOutcome::ThresholdReset)
            }
            Command::InvertStack => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.invert_stack();
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Invert\", \"stack\");".into());
                } else {
                    self.macro_recorder.push("run(\"Invert\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::ZProject { options } => self.dispatch_zproject(options, None, true),
            Command::ZProjectFromDialog { method, start, stop, all_frames } => {
                let options = ij_core::ZProjectionOptions {
                    method, start_slice: zproject_dialog_number(&start), stop_slice: zproject_dialog_number(&stop),
                };
                self.dispatch_zproject(options, Some([start,stop]), all_frames.unwrap_or(true))
            }
            Command::ImagesToStack { options } => self.dispatch_images_to_stack(options, false),
            Command::ImagesToStackMacro => {
                self.dispatch_images_to_stack(ij_core::ImagesToStackOptions::default(), true)
            }
            Command::StackToImages => self.dispatch_stack_to_images(),
            Command::MergeChannels { options } => self.dispatch_merge_channels(options),
            Command::SplitChannels { keep_source } => {
                let source_id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let source = self.images.get(&source_id).ok_or(SessionError::NoActiveImage)?;
                let outputs = source.split_channels()?;
                if !keep_source || !matches!(source.plane(), PixelPlane::ColorRgb(_)) {
                    self.close_image(source_id);
                }
                let ids = outputs.into_iter().map(|doc| self.insert_doc(doc)).collect();
                self.macro_recorder.push("run(\"Split Channels\");".into());
                Ok(CommandOutcome::ImagesOpened(ids))
            }
            Command::SmoothStack => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.smooth_stack()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Smooth\", \"stack\");".into());
                } else {
                    self.macro_recorder.push("run(\"Smooth\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::SharpenStack => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.sharpen_stack()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Sharpen\", \"stack\");".into());
                } else {
                    self.macro_recorder.push("run(\"Sharpen\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::FindEdgesStack => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.find_edges_stack()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Find Edges\", \"stack\");".into());
                } else {
                    self.macro_recorder.push("run(\"Find Edges\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::GaussianBlurStack { sigma } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.gaussian_blur_stack(sigma)?;
                // GaussianBlur.showDialog records sigma before IJ.setupDialog
                // records the stack answer (GaussianBlur.java 96-104).
                let sigma = format!("{sigma}");
                if is_stack {
                    self.macro_recorder.push(format!(
                        "run(\"Gaussian Blur...\", \"sigma={sigma} stack\");"
                    ));
                } else {
                    self.macro_recorder
                        .push(format!("run(\"Gaussian Blur...\", \"sigma={sigma}\");"));
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::MedianStack { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.median_stack(radius)?;
                let prefix = if is_stack { "stack " } else { "" };
                self.macro_recorder.push(format!(
                    "run(\"Median...\", \"{prefix}radius={radius}\");"
                ));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::MinimumStack { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.minimum_stack(radius)?;
                let prefix = if is_stack { "stack " } else { "" };
                self.macro_recorder.push(format!(
                    "run(\"Minimum...\", \"{prefix}radius={radius}\");"
                ));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::MaximumStack { radius } => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.maximum_stack(radius)?;
                let prefix = if is_stack { "stack " } else { "" };
                self.macro_recorder.push(format!(
                    "run(\"Maximum...\", \"{prefix}radius={radius}\");"
                ));
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::DespeckleStack => {
                let doc = self.active_doc_mut()?;
                let is_stack = doc.stack_size() > 1;
                doc.despeckle_stack()?;
                if is_stack {
                    self.macro_recorder
                        .push("run(\"Despeckle\", \"stack\");".into());
                } else {
                    self.macro_recorder.push("run(\"Despeckle\");".into());
                }
                self.mark_active_dirty();
                Ok(CommandOutcome::Updated)
            }
            Command::Undo => {
                let doc = self.active_doc_mut()?;
                let before_contrast = doc.snapshot_contrast_unsaved;
                if doc.undo() {
                    self.macro_recorder.push("run(\"Undo\");".into());
                    let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                    if let Some(was_unsaved) = before_contrast {
                        if !was_unsaved {
                            self.unsaved_contrast.remove(&id);
                        }
                    } else {
                        self.mark_active_dirty();
                    }
                    Ok(CommandOutcome::Undone)
                } else {
                    // Undo.undo does nothing when there is no snapshot
                    // (Undo.java 121-132); report that instead of claiming
                    // success and dirtying the document.
                    Ok(CommandOutcome::NothingToUndo)
                }
            }
            Command::SetMeasurements { flags, precision } => {
                let config = MeasurementConfig {
                    flags,
                    precision: precision.min(9),
                };
                let previous = self.results.config;
                // Analyzer.setOptions (Analyzer.java 235-255): a changed option
                // set clears the trailing summary rows and then updates the
                // columns. Scientific notation is excluded from the comparison
                // because it only changes formatting.
                if (previous.flags & !MeasurementFlags::SCIENTIFIC_NOTATION)
                    != (config.flags & !MeasurementFlags::SCIENTIFIC_NOTATION)
                    && !self.results.rows.is_empty()
                {
                    self.results.clear_summary();
                    let image = self.active_image.and_then(|id| self.images.get(&id));
                    self.results.update_columns(config.flags, image);
                }
                self.results.config = config;
                if !config.contains(MeasurementFlags::LABELS) {
                    self.results.disable_row_labels();
                }
                self.macro_recorder.push(format!(
                    "run(\"Set Measurements...\", \"{}\");",
                    measurement_macro_options(config)
                ));
                Ok(CommandOutcome::Updated)
            }
            Command::FindMaxima { options, output } => {
                let segmented = output == MaximaOutput::Segmented;
                let mut outcome = CommandOutcome::Updated;
                let non_area = self.active_doc()?.roi.as_ref().is_some_and(|r| !r.is_area());
                if non_area || segmented || output == MaximaOutput::PointSelection {
                    self.save_roi();
                }
                if non_area || (segmented && self.active_doc()?.roi.is_some()) {
                    self.active_doc_mut()?.clear_roi();
                }
                let mut detection = options;
                if segmented {
                    detection.exclude_edges = false;
                }
                let doc = self.active_doc()?;
                let analysis = doc.find_maxima(detection)?;
                let points = &analysis.points;
                let name = match output {
                    MaximaOutput::SinglePoints | MaximaOutput::WithinTolerance | MaximaOutput::Segmented => {
                        let mut title = doc.title.clone();
                        if doc.n_slices > 1 {
                            title.push_str(&format!("({})", doc.current_slice));
                        }
                        title.push_str(if segmented { " Segmented" } else { " Maxima" });
                        if self.image_id_by_title(&title).is_some() {
                            let titles: Vec<_> = self.images.values().map(|d| d.title.as_str()).collect();
                            title = default_duplicate_title(&titles, &title);
                        }
                        let pixels = if segmented {
                            analysis.segmented(doc.width as usize, options.exclude_edges)
                        } else {
                            analysis.binary_mask(doc, output == MaximaOutput::WithinTolerance)?
                        };
                        let mut result = ImageDocument::new(title, doc.width, doc.height, PixelPlane::Gray8(pixels))?;
                        result.calibration = doc.calibration.clone();
                        result.invert_lut()?;
                        outcome = CommandOutcome::ImageOpened(self.insert_doc(result));
                        match output {
                            MaximaOutput::SinglePoints => "[Single Points]",
                            MaximaOutput::WithinTolerance => "[Maxima Within Tolerance]",
                            _ => "[Segmented Particles]",
                        }
                    }
                    MaximaOutput::PointSelection => {
                        if !points.is_empty() {
                            self.active_doc_mut()?.roi = Some(Roi::Point(PointRoi { points: analysis.points }));
                        }
                        "[Point Selection]"
                    }
                    MaximaOutput::List => {
                        self.results.clear();
                        for &(x, y) in points {
                            self.results.push_maxima_point(x, y);
                        }
                        "List"
                    }
                    MaximaOutput::Count => {
                        let doc = self.active_doc()?;
                        let label = self.results.config.contains(ij_core::MeasurementFlags::LABELS).then(|| {
                            let mut text = doc.title.clone();
                            if doc.slices.len() > 1 {
                                let label = doc.slice_labels.get(doc.current_slice as usize - 1)
                                    .and_then(Option::as_deref).and_then(|s| s.lines().next())
                                    .filter(|s| !s.is_empty()).map(str::to_owned)
                                    .unwrap_or_else(|| doc.current_slice.to_string());
                                text.push_str(&format!(":{label}"));
                            }
                            text
                        });
                        self.results.push_maxima_count(points.len(), label);
                        "Count"
                    }
                };
                let mut args = format!("prominence={}", options.prominence);
                for (set, flag) in [(options.strict," strict"), (options.exclude_edges," exclude"),
                    (options.above_threshold," above"), (options.light_background," light")] {
                    if set { args.push_str(flag); }
                }
                self.macro_recorder.push(format!(r#"run("Find Maxima...", "{args} output={name}");"#));
                Ok(outcome)
            }
            Command::AnalyzeParticles { options, clear_results, add_to_manager, summarize } => {
                let image_id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let full_image_roi = {
                    let doc = self.active_doc()?;
                    doc.roi.as_ref().is_some_and(|roi| {
                        let (x, y, w, h) = roi.bounds();
                        x == 0 && y == 0 && w == doc.width as i32 && h == doc.height as i32
                    })
                };
                if full_image_roi {
                    // ParticleAnalyzer.setup removes even irregular full-bounds
                    // selections with ImagePlus.deleteRoi (lines 258-263).
                    self.save_roi();
                    self.active_doc_mut()?.clear_roi();
                }
                let particles = self.active_doc()?.analyze_particles(options, self.results.config)?;
                let summary = if summarize {
                    Some(summarize_particles(self.active_doc()?, &particles, self.results.config)?)
                } else {
                    None
                };
                if clear_results {
                    self.results.clear();
                }
                // ParticleAnalyzer.saveResults delegates to Analyzer.saveResults
                // (ParticleAnalyzer.java 967-968), which clears the trailing
                // summary rows before the first particle row is appended and
                // writes the image name into the Label column when Display
                // label is on (Analyzer.java 554-555).
                let particle_label = if self.results.config.contains(MeasurementFlags::LABELS) {
                    Some(self.active_doc()?.results_label())
                } else {
                    None
                };
                self.results.clear_summary();
                for mut particle in particles {
                    if add_to_manager {
                        let doc = self.active_doc()?;
                        self.roi_manager.push(NamedRoi {
                            name: roi_manager_label(doc, &particle.roi),
                            roi: particle.roi,
                            source_image: image_id,
                            slice: doc.current_slice,
                            stack_positioned: doc.stack_size() > 1,
                            hyperstack_position: doc.is_hyperstack()
                                .then(|| doc.convert_index_to_position(doc.current_slice as i32))
                                .transpose()?,
                        });
                    }
                    if let Some(label) = &particle_label {
                        particle.measurement.label = label.clone();
                    }
                    self.results.push(particle.measurement);
                }
                if let Some(summary) = summary {
                    self.particle_summaries.push(summary);
                }
                let max_size = if options.max_size.is_infinite() { "Infinity".into() }
                    else { ij_core::format_ij_num(options.max_size) };
                let mut macro_options = format!(
                    "size={}-{} circularity={:.2}-{:.2} show=Nothing display",
                    ij_core::format_ij_num(options.min_size), max_size,
                    options.min_circularity, options.max_circularity,
                );
                if clear_results { macro_options.push_str(" clear"); }
                if options.exclude_on_edges { macro_options.push_str(" exclude"); }
                if options.include_holes { macro_options.push_str(" include"); }
                if add_to_manager { macro_options.push_str(" add"); }
                if summarize { macro_options.push_str(" summarize"); }
                // ParticleAnalyzer reads Prefs.blackBackground, which is not
                // part of the Analyze Particles dialog options.
                self.macro_recorder.push(format!(
                    "setOption(\"BlackBackground\",{});",
                    options.black_background
                ));
                self.macro_recorder.push(format!("run(\"Analyze Particles...\", \"{macro_options}\");"));
                Ok(CommandOutcome::Updated)
            }
            Command::SetScale {
                distance,
                known,
                aspect,
                unit,
            } => {
                let changed = {
                    let doc = self.active_doc_mut()?;
                    let previous = doc.calibration.clone();
                    doc.calibration.apply_scale(distance, known, aspect, &unit);
                    doc.calibration != previous
                };
                // ScaleDialog.java 109-112 sets imp.changes only when the
                // calibration actually differs from its previous value.
                if changed {
                    self.mark_active_dirty();
                }
                // Recorder.recordOption lowercases the first label word and
                // GenericDialog.trim drops a trailing ".0" (Recorder.java
                // 472-481, GenericDialog.java 1238-1242). The aspect field is
                // always recorded here so the macro does not depend on the
                // dialog's smart-recording state.
                let recorded_unit = macro_string(&macro_option(&unit));
                self.macro_recorder.push(format!(
                    "run(\"Set Scale...\", \"distance={} known={} pixel={} unit={}\");",
                    format_scale_number(distance),
                    format_scale_number(known),
                    format_scale_number(aspect),
                    recorded_unit
                ));
                Ok(CommandOutcome::Updated)
            }
            Command::RemoveScale => {
                self.active_doc_mut()?.calibration.remove_scale();
                self.macro_recorder.push("Image.removeScale;".into());
                Ok(CommandOutcome::Updated)
            }
            Command::Measure => {
                let stats = self.append_measurements(None)?;
                self.macro_recorder.push("run(\"Measure\");".into());
                Ok(CommandOutcome::Measured(stats))
            }
            Command::Histogram => {
                let mut doc = self.active_doc()?.clone();
                // ImagePlus.getStatistics resets non-area ROI before the
                // Histogram plugin reads it (ImagePlus.java 1141-1145).
                if doc.roi.as_ref().is_some_and(|roi| !roi.is_area()) {
                    doc.roi = None;
                }
                let config = MeasurementConfig {
                    flags: MeasurementFlags::AREA
                        | MeasurementFlags::MEAN
                        | MeasurementFlags::MODE
                        | MeasurementFlags::MIN_MAX
                        | (self.results.config.flags & MeasurementFlags::LIMIT),
                    precision: self.results.config.precision,
                };
                let stats = doc.measure_with_config(config)?;
                let mut display = display_histogram(&doc);
                if config.contains(MeasurementFlags::LIMIT) {
                    if let Some(levels) = doc.threshold {
                        match doc.plane() {
                            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } => {
                                let lower = (levels.lower as i32).clamp(0, 255) as usize;
                                let upper = (levels.upper as i32).clamp(0, 255) as usize;
                                for (index, count) in display.counts.iter_mut().enumerate() {
                                    if index < lower || index > upper {
                                        *count = 0;
                                    }
                                }
                            }
                            PixelPlane::Gray16(_) => {
                                // ShortStatistics.java 41-55 preserves the raw bounds before
                                // converting the reported min/max to calibrated values.
                                let (lo, hi) = if doc.density.is_some() && stats.pixel_count > 0 {
                                    let start = levels.lower.max(0.0) as usize;
                                    let end = (levels.upper as usize).min(stats.histogram.len() - 1);
                                    let mut occupied = (start..=end).filter(|&i| stats.histogram[i] > 0);
                                    let first = occupied.next().unwrap_or(start);
                                    (first as f64, occupied.next_back().unwrap_or(first) as f64)
                                } else {
                                    (stats.min, stats.max)
                                };
                                display.hmin = lo;
                                display.hmax = hi;
                                display.counts = [0; 256];
                                let width = (hi - lo + 1.0) / 256.0;
                                if width > 0.0 {
                                    for (value, &count) in stats.histogram.iter().enumerate() {
                                        if count > 0 && (value as f64) >= lo && (value as f64) <= hi {
                                            let bin = (((value as f64 - lo) / width) as usize).min(255);
                                            display.counts[bin] += count;
                                        }
                                    }
                                }
                            }
                            PixelPlane::Gray32(_) => {
                                display.hmin = stats.min;
                                display.hmax = stats.max;
                                display.counts.copy_from_slice(&stats.histogram);
                            }
                            PixelPlane::ColorRgb(_) => {}
                        }
                    }
                }
                let summary = HistogramSummary {
                    density: doc.density.clone(),
                    counts: display.counts.to_vec(),
                    hmin: display.hmin,
                    hmax: display.hmax,
                    bin_size: match doc.plane() {
                        PixelPlane::Gray16(_) => (display.hmax - display.hmin + 1.0) / 256.0,
                        PixelPlane::Gray32(_) => (display.hmax - display.hmin) / 256.0,
                        _ => 1.0,
                    },
                    count: stats.pixel_count,
                    mean: stats.mean,
                    std_dev: stats.std_dev,
                    min: stats.min,
                    max: stats.max,
                    mode: stats.mode,
                };
                self.macro_recorder.push("run(\"Histogram\");".into());
                Ok(CommandOutcome::HistogramComputed(summary))
            }
            Command::PlotProfile => {
                // ProfilePlot only reads the processor; the image, ROI and
                // dirty state are unchanged.
                let profile = self.active_doc()?.plot_profile()?;
                self.macro_recorder
                    .push("run(\"Plot Profile\");".into());
                Ok(CommandOutcome::ProfileComputed(profile))
            }
            Command::ClearResults => {
                self.results.clear();
                self.macro_recorder.push("run(\"Clear Results\");".into());
                Ok(CommandOutcome::ResultsCleared)
            }
            Command::Summarize => {
                let appended = self.results.summarize()?;
                self.macro_recorder.push("run(\"Summarize\");".into());
                Ok(CommandOutcome::Summarized { appended })
            }
            Command::SaveResultsTsv { path } => {
                let tsv = self.results.to_tsv();
                ij_io::write_atomic(&path, tsv.as_bytes())?;
                self.macro_recorder
                    .push(format!("saveAs(\"Results\", \"{}\");", macro_string(&path.to_string_lossy())));
                Ok(CommandOutcome::Saved(path))
            }
            Command::RunPluginFilterWithOptions {
                class_name,
                classpath,
                arg,
                options,
            } => {
                let bridge = self
                    .plugin_bridge
                    .as_ref()
                    .ok_or(SessionError::PluginBridgeUnavailable)?;
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;
                let prepared = self
                    .prepare_plugin_filter(id, &class_name, &classpath, &arg)?
                    .with_macro_options(options);
                let run = bridge.run_filter(&prepared.request)?;
                let outcome = self.apply_plugin_filter_run(prepared.ticket, run)?;
                Ok(CommandOutcome::PluginFiltered(outcome))
            }
            Command::RunPluginFilter {
                class_name,
                classpath,
                arg,
            } => {
                let bridge = self
                    .plugin_bridge
                    .as_ref()
                    .ok_or(SessionError::PluginBridgeUnavailable)?;
                let id = self.active_image.ok_or(SessionError::NoActiveImage)?;

                let prepared = self.prepare_plugin_filter(id, &class_name, &classpath, &arg)?;
                let run = bridge.run_filter(&prepared.request)?;
                let outcome = self.apply_plugin_filter_run(prepared.ticket, run)?;
                Ok(CommandOutcome::PluginFiltered(outcome))
            }
        }
    }

    pub fn active_image_id(&self) -> Option<ImageId> {
        self.active_image
    }

    pub fn set_active_image(&mut self, id: ImageId) -> Result<(), SessionError> {
        if self.images.contains_key(&id) {
            self.active_image = Some(id);
            Ok(())
        } else {
            Err(SessionError::NoActiveImage)
        }
    }

    pub fn image_ids(&self) -> Vec<ImageId> {
        self.images.keys().copied().collect()
    }

    /// First window with the given title, mirroring `WindowManager.getImage
    /// (String)`'s "first match wins" lookup used by the Image Calculator.
    pub fn image_id_by_title(&self, title: &str) -> Option<ImageId> {
        self.images
            .iter()
            .find(|(_, doc)| doc.title == title)
            .map(|(id, _)| *id)
    }

    pub fn get_image(&self, id: ImageId) -> Option<&ImageDocument> {
        self.images.get(&id)
    }

    pub fn get_image_mut(&mut self, id: ImageId) -> Option<&mut ImageDocument> {
        if self.images.contains_key(&id) {
            self.bump_image_revision(id);
        }
        self.images.get_mut(&id)
    }

    pub fn image_revision(&self, id: ImageId) -> u64 {
        self.image_revisions.get(&id).copied().unwrap_or(0)
    }

    /// Returns the per-image revision if the image exists in the session.
    pub fn get_image_revision(&self, id: ImageId) -> Option<u64> {
        self.image_revisions.get(&id).copied()
    }

    /// Increments the revision counter for the specified image.
    pub fn bump_image_revision(&mut self, id: ImageId) {
        if let Some(revision) = self.image_revisions.get_mut(&id) {
            *revision = revision.wrapping_add(1);
        }
    }

    pub fn is_dirty(&self, id: ImageId) -> bool {
        self.dirty_images.contains(&id)
    }

    pub fn needs_save(&self, id: ImageId) -> bool {
        self.is_dirty(id) || self.unsaved_contrast.contains(&id)
    }

    pub fn set_dirty(&mut self, id: ImageId, dirty: bool) {
        if dirty {
            self.dirty_images.insert(id);
        } else {
            self.dirty_images.remove(&id);
            self.unsaved_contrast.remove(&id);
            if let Some(doc) = self.images.get_mut(&id) {
                doc.snapshot_contrast_unsaved = None;
            }
        }
    }

    pub fn any_dirty(&self) -> bool {
        !self.dirty_images.is_empty() || !self.unsaved_contrast.is_empty()
    }

    /// Keep single-plane resaves, but require a stack-capable destination for stacks.
    pub fn resave_path(&self, id: ImageId) -> Option<&std::path::Path> {
        let path = self.image_path(id)?;
        let doc = self.images.get(&id)?;
        RasterSaveFormat::for_path(path).saves_all_planes(doc).then_some(path)
    }

    pub fn save_image(&mut self, id: ImageId, path: &std::path::Path) -> Result<(), SessionError> {
        let format = RasterSaveFormat::for_path(path);
        let doc = self.images.get(&id).ok_or(SessionError::NoActiveImage)?;
        if !format.saves_all_planes(doc) {
            return Err(IoError::InvalidImage("Choose TIFF to save the entire stack".into()).into());
        }
        self.save_image_as(id, path, format)
    }

    fn save_image_as(
        &mut self,
        id: ImageId,
        path: &std::path::Path,
        format: RasterSaveFormat,
    ) -> Result<(), SessionError> {
        let remembered_path = std::path::absolute(path)?;
        let doc = self.images.get(&id).ok_or(SessionError::NoActiveImage)?;
        match format {
            RasterSaveFormat::Tiff => save_tiff(path, doc)?,
            RasterSaveFormat::Png => save_png(path, doc)?,
            RasterSaveFormat::Jpeg => save_jpeg(path, doc, 75)?,
            RasterSaveFormat::Gif => save_gif(path, doc)?,
            RasterSaveFormat::Bmp => save_bmp(path, doc)?,
        }
        if format.saves_all_planes(doc) {
            self.set_dirty(id, false);
            self.saved_image_paths.insert(id, remembered_path);
        }
        self.macro_recorder.push(format!(
            "saveAs(\"{}\", \"{}\");",
            format.macro_label(),
            macro_string(&path.to_string_lossy())
        ));
        Ok(())
    }

    /// The destination a close prompt should re-save to, or `None` for a
    /// document that has never been opened from or saved to a file.
    pub fn image_path(&self, id: ImageId) -> Option<&std::path::Path> {
        self.saved_image_paths.get(&id).map(PathBuf::as_path)
    }

    fn mark_active_dirty(&mut self) {
        if let Some(id) = self.active_image {
            self.dirty_images.insert(id);
        }
    }

    /// Records a `Transformer` command. `IJ.setupDialog` adds `DOES_STACKS`
    /// for a `stack ` macro option (IJ.java 1257-1267); without it a stack
    /// records the `slice` option (IJ.java 1287-1291).
    fn record_transform(&mut self, name: &str, whole_stack: bool) {
        let is_stack = self
            .active_doc()
            .map(|doc| doc.stack_size() > 1)
            .unwrap_or(false);
        if !is_stack {
            self.macro_recorder.push(format!("run(\"{name}\");"));
        } else if whole_stack {
            self.macro_recorder
                .push(format!("run(\"{name}\", \"stack\");"));
        } else {
            self.macro_recorder
                .push(format!("run(\"{name}\", \"slice\");"));
        }
    }

    pub fn close_image(&mut self, id: ImageId) -> bool {
        self.preview_display_ranges.remove(&id);
        self.set_dirty(id, false);
        self.saved_image_paths.remove(&id);
        self.image_revisions.remove(&id);
        self.transforms.remove(&id);
        let removed = self.images.remove(&id).is_some();
        if self.active_image == Some(id) {
            self.active_image = self.images.keys().last().copied();
        }
        removed
    }

    /// Shared body of `Make Binary` / `Convert to Mask` /
    /// ThresholdAdjuster-Apply: the plugin dispatches by stack size —
    /// one slice runs `applyThreshold` (with `Undo.setup`,
    /// Thresholder.java 38-40) while a stack runs `convertStack` with the
    /// "Convert Stack to Binary" dialog options (Thresholder.java 54-147).
    ///
    /// deleteRoi's saveRoi() keeps the deleted selection restorable
    /// (Thresholder.java 152), mirroring `Command::ClearRoi`; only the
    /// whole-stack/only-current paths delete it (the `calculate` per-slice
    /// path keeps the selection). Stack conversions call `Undo.reset()`
    /// (Thresholder.java 118), so they drop the undo snapshot instead of
    /// taking one.
    fn run_binary_conversion(
        &mut self,
        black_background: bool,
        stack_options: Option<StackBinaryOptions>,
        macro_command: &str,
    ) -> Result<CommandOutcome, SessionError> {
        if self.active_doc()?.stack_size() > 1 {
            let options = stack_options.clone().unwrap_or_default();
            let per_slice_path = options.calculate;
            if !per_slice_path {
                // applyThreshold deletes the ROI (Thresholder.java 152);
                // convertStackToBinary keeps it (Thresholder.java 333-410).
                self.save_roi();
            }
            self.active_doc_mut()?.convert_stack_to_binary(&options, black_background)?;
            self.mark_active_dirty();
            // GenericDialog smart recording: Default choices are omitted
            // (Thresholder.java 124-133) and checked checkboxes record
            // their label's first word (GenericDialog.java 1261-1271).
            let recorded = match stack_options {
                Some(options) => stack_binary_macro_options(&options, black_background),
                None => String::new(),
            };
            if recorded.is_empty() {
                self.macro_recorder
                    .push(format!("run(\"{macro_command}\");"));
            } else {
                self.macro_recorder
                    .push(format!("run(\"{macro_command}\", \"{recorded}\");"));
            }
            return Ok(CommandOutcome::Updated);
        }
        // Single-image path: the options are not representable in Java's
        // flow (applyThreshold runs without the dialog), so they are
        // ignored; undo snapshot + deleteRoi (Thresholder.java 39, 152).
        self.save_roi();
        self.active_doc_mut()?.apply_threshold(black_background)?;
        self.mark_active_dirty();
        self.macro_recorder
            .push(format!("run(\"{macro_command}\");"));
        Ok(CommandOutcome::Updated)
    }

    /// Shared body of the four `Process > Binary` morphology commands. The
    /// recorder keeps the plain `run("<op>");` form while the parameters sit
    /// at a fresh ImageJ's defaults (iterations=1, count=1, black background
    /// checked, Binary.java lines 19-22 and Prefs.java 551-553) and records
    /// the dialog-form option string otherwise.
    fn run_binary_morphology(
        &mut self,
        operation: ij_core::binary_morphology::BinaryMorphology,
        iterations: u32,
        count: u32,
        black_background: bool,
        whole_stack: bool,
    ) -> Result<CommandOutcome, SessionError> {
        let op_name = match operation {
            ij_core::binary_morphology::BinaryMorphology::Erode => "Erode",
            ij_core::binary_morphology::BinaryMorphology::Dilate => "Dilate",
            ij_core::binary_morphology::BinaryMorphology::Open => "Open",
            ij_core::binary_morphology::BinaryMorphology::Close => "Close",
        };
        let is_stack;
        {
            let doc = self.active_doc_mut()?;
            if whole_stack && doc.stack_size() > 1 {
                doc.binary_morphology_stack(operation, iterations, count, black_background)?;
            } else {
                doc.binary_morphology(operation, iterations, count, black_background)?;
            }
            is_stack = doc.stack_size() > 1;
        }
        // Binary.showDialog reads iterations/count/background only through
        // `Options...`, not through `run("Erode", "iterations=...")`.
        let nondefault = iterations != 1 || count != 1 || !black_background;
        let mut options = if nondefault {
            let mut value = format!("iterations={iterations} count={count}");
            if black_background { value.push_str(" black"); }
            value
        } else { String::new() };
        if is_stack {
            if !options.is_empty() {
                options.push(' ');
            }
            options.push_str(if whole_stack { "stack" } else { "slice" });
        }
        if nondefault {
            options.push_str(&format!(" do={op_name}"));
            self.macro_recorder.push(format!("run(\"Options...\", \"{options}\");"));
        } else if options.is_empty() {
            self.macro_recorder.push(format!("run(\"{op_name}\");"));
        } else {
            self.macro_recorder
                .push(format!("run(\"{op_name}\", \"{options}\");"));
        }
        self.mark_active_dirty();
        Ok(CommandOutcome::Updated)
    }

    pub fn close_all_images(&mut self) {
        self.preview_display_ranges.clear();
        self.dirty_images.clear();
        self.unsaved_contrast.clear();
        self.saved_image_paths.clear();
        self.image_revisions.clear();
        self.transforms.clear();
        self.images.clear();
        self.active_image = None;
    }

    pub fn insert_doc(&mut self, doc: ImageDocument) -> ImageId {
        self.next_id += 1;
        let id = ImageId(self.next_id);
        self.images.insert(id, doc);
        self.image_revisions.insert(id, 0);
        self.active_image = Some(id);
        id
    }
}

/// `IJ.createImage`'s type-string parsing (original_imagej/ij/IJ.java
/// 2293-2317): the string is lowercased, "16"/"32"/"24"|"rgb" select the bit
/// depth in that precedence order (default 8), explicit fill keywords
/// override, and the default fill is White for 8-bit/RGB but Black for
/// 16/32-bit. Signed-int images route through IntProcessor and are out of
/// scope for the `File > New` dialog.
fn parse_new_image_type(type_name: &str) -> Result<(NewImageType, NewImageFill), SessionError> {
    let lower = type_name.to_lowercase();
    if lower.contains("32-bit int") {
        return Err(SessionError::UnsupportedNewImageType(type_name.into()));
    }
    let mut bit_depth = 8u8;
    if lower.contains("16") {
        bit_depth = 16;
    }
    if lower.contains("32") {
        bit_depth = 32;
    }
    if lower.contains("24") || lower.contains("rgb") {
        bit_depth = 24;
    }
    let image_type = match bit_depth {
        16 => NewImageType::Gray16,
        32 => NewImageType::Gray32,
        24 => NewImageType::Rgb,
        _ => NewImageType::Gray8,
    };
    let fill = if lower.contains("white") {
        NewImageFill::White
    } else if lower.contains("black") {
        NewImageFill::Black
    } else if lower.contains("ramp") {
        NewImageFill::Ramp
    } else if lower.contains("noise") || lower.contains("random") {
        NewImageFill::Noise
    } else if bit_depth == 16 || bit_depth == 32 {
        NewImageFill::Black
    } else {
        NewImageFill::White
    };
    Ok((image_type, fill))
}

// GenericDialog.getNextNumber (1189-1242): lowercase 0x uses parseHex;
// other fields use Double.valueOf, with invalid input represented as NaN.
fn zproject_dialog_number(text: &str) -> f64 {
    if let Some(hex) = text.strip_prefix("0x") {
        return i32::from_str_radix(hex, 16).unwrap_or(0) as f64;
    }
    let number = text.trim_matches(|c: char| c <= '\u{20}');
    let number = number.strip_suffix(['d', 'D', 'f', 'F']).unwrap_or(number);
    number
        .parse()
        .ok()
        .or_else(|| zproject_hex_number(number))
        .unwrap_or(f64::NAN)
}

// Double.valueOf also accepts signed/uppercase hexadecimal floating values.
// Retain guard bits and a sticky bit so rounding near an integer slice bound
// matches Java even when the mantissa has more than 53 significant bits.
fn zproject_hex_number(text: &str) -> Option<f64> {
    let (sign, text) = if let Some(s) = text.strip_prefix('-') {
        (-1.0, s)
    } else {
        (1.0, text.strip_prefix('+').unwrap_or(text))
    };
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))?;
    let (mantissa, exponent) = text.split_once(['p', 'P'])?;
    let exp_digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    if exp_digits.is_empty() || !exp_digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let exponent = exponent
        .parse::<i64>()
        .unwrap_or(if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        });
    let mut significant = 0u64;
    let mut count = 0i64;
    let mut sticky = false;
    let mut any_digit = false;
    let mut fraction_digits = 0i64;
    let mut fraction = false;
    for c in mantissa.chars() {
        if c == '.' {
            if fraction {
                return None;
            }
            fraction = true;
            continue;
        }
        let digit = c.to_digit(16)?;
        any_digit = true;
        if fraction {
            fraction_digits += 1;
        }
        if count == 0 && digit == 0 {
            continue;
        }
        count += 1;
        if count <= 15 {
            significant = significant * 16 + digit as u64;
        } else {
            sticky |= digit != 0;
        }
    }
    if !any_digit {
        return None;
    }
    if significant == 0 {
        return Some(sign * 0.0);
    }
    if sticky {
        significant |= 1;
    }
    let power = exponent
        .saturating_sub(fraction_digits.saturating_mul(4))
        .saturating_add((count - 15).max(0).saturating_mul(4));
    // Values outside this range cast to the same out-of-range slice bound.
    let value = if power > 2000 {
        f64::INFINITY
    } else if power < -2000 {
        0.0
    } else {
        significant as f64 * 2.0f64.powi(power as i32)
    };
    Some(sign * value)
}

pub fn macro_option(value: &str) -> String {
    if value.is_empty() || value.contains(char::is_whitespace) || value.starts_with(['[', '\'', '&']) {
        format!("[{value}]")
    } else {
        value.to_owned()
    }
}

pub fn macro_string(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// Validates the host-shaped result against the ticket before the session
/// document is touched. The bridge already rejects malformed engine output,
/// but `PluginFilterRun` is public and a caller (or a future host) must not be
/// able to stage a wrong-image, wrong-type or wrong-metadata plane.
fn validate_plugin_filter_output(
    ticket: &PluginFilterTicket,
    class_name: &str,
    arg: &str,
    run_invocations: u32,
    image: &ImageDocument,
) -> Result<(), SessionError> {
    if class_name != ticket.class_name {
        return Err(SessionError::InvalidPluginFilterOutput(format!(
            "class name mismatch: expected {}, got {class_name}",
            ticket.class_name
        )));
    }
    if arg != ticket.arg {
        return Err(SessionError::InvalidPluginFilterOutput(format!(
            "argument mismatch: expected {:?}, got {:?}",
            ticket.arg, arg
        )));
    }
    if run_invocations == 0 {
        return Err(SessionError::InvalidPluginFilterOutput(
            "host reported success without calling run(ip)".to_string(),
        ));
    }

    let expected = &ticket.expected;
    if image.title != expected.title {
        return Err(SessionError::InvalidPluginFilterOutput(format!(
            "target identity mismatch: expected image {:?}, got {:?}",
            expected.title, image.title
        )));
    }
    if image.width != expected.width || image.height != expected.height {
        return Err(SessionError::InvalidPluginFilterOutput(format!(
            "dimension mismatch: expected {}x{}, got {}x{}",
            expected.width, expected.height, image.width, image.height
        )));
    }
    if image.slices.len() != expected.slices.len()
        || image.n_channels != expected.n_channels
        || image.n_slices != expected.n_slices
        || image.n_frames != expected.n_frames
        || image.current_slice != expected.current_slice
        || image.position != expected.position
    {
        return Err(SessionError::InvalidPluginFilterOutput(
            "output plane count, C/Z/T dimensions or stack position differ from the ticket"
                .to_string(),
        ));
    }
    let expected_len = image.width as usize * image.height as usize;
    let plane_matches_ticket = |plane: &PixelPlane, expected_plane: &PixelPlane| {
        ij_bridge::plugin::same_filter_format(plane, expected_plane) && plane.len() == expected_len
    };
    if !image
        .slices
        .iter()
        .zip(expected.slices.iter())
        .all(|(plane, expected_plane)| plane_matches_ticket(plane, expected_plane))
    {
        return Err(SessionError::InvalidPluginFilterOutput(format!(
            "output planes must keep the ticket's pixel type and {}x{} dimensions",
            image.width, image.height
        )));
    }
    if image.calibration != expected.calibration
        || image.density != expected.density
        || image.slice_labels != expected.slice_labels
        || image.composite_display != expected.composite_display
        || image.display_range != expected.display_range
        || image.roi != expected.roi
        || image.threshold != expected.threshold
    {
        return Err(SessionError::InvalidPluginFilterOutput(
            "calibration, labels, channel display, display range, selection or threshold metadata changed".to_string(),
        ));
    }

    Ok(())
}

/// Undo and dirty-state policy for a successful `PlugInFilter` run, matching
/// `PlugInFilterRunner` (original_imagej lines 107-121 for the single-image
/// branch and 169-172 for the complete-stack branch).
///
/// `NO_CHANGES` leaves both the existing Undo state and the changes flag
/// untouched. Otherwise a single-image run either snapshots the processor
/// before `run(ip)` or, with `NO_UNDO`, calls `Undo.reset()`. A run that
/// covers a whole stack (DOES_STACKS) never snapshots: the stack branch calls
/// `Undo.reset()` before processing unless NO_UNDO_RESET was requested, and it
/// does so even for NO_CHANGES filters because that branch has no snapshot to
/// set up.
fn plugin_undo_policy(
    filter_flags: i32,
    pre_filter_slices: Vec<PixelPlane>,
    pre_filter_stack_size: usize,
    previous_snapshot: Option<Vec<PixelPlane>>,
) -> (Option<Vec<PixelPlane>>, bool) {
    let full_stack_processed =
        pre_filter_stack_size > 1 && (filter_flags & PLUGIN_DOES_STACKS) != 0;
    if filter_flags & PLUGIN_NO_CHANGES != 0 && !full_stack_processed {
        (previous_snapshot, false)
    } else if full_stack_processed && (filter_flags & PLUGIN_NO_UNDO_RESET) == 0 {
        (None, true)
    } else if filter_flags & PLUGIN_NO_UNDO != 0 {
        (None, true)
    } else {
        (Some(pre_filter_slices), true)
    }
}

pub fn execution_tier_for_label(label: &str) -> Option<ExecutionTier> {
    Session::lookup_command_spec(label).map(|s| s.tier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_undo_policy_matches_pluginfilterrunner_flags() {
        let pre = vec![PixelPlane::Gray8(vec![1, 2, 3, 4])];
        let previous = vec![PixelPlane::Gray8(vec![9, 9, 9, 9])];

        // Default single-image filter: snapshot before run(ip), mark dirty.
        assert_eq!(
            plugin_undo_policy(0, pre.clone(), 1, Some(previous.clone())),
            (Some(pre.clone()), true)
        );
        // NO_CHANGES leaves Undo and the changes flag alone.
        assert_eq!(
            plugin_undo_policy(PLUGIN_NO_CHANGES, pre.clone(), 1, Some(previous.clone())),
            (Some(previous.clone()), false)
        );
        // NO_UNDO clears Undo but still changes the image.
        assert_eq!(
            plugin_undo_policy(PLUGIN_NO_UNDO, pre.clone(), 1, Some(previous.clone())),
            (None, true)
        );
        // PlugInFilterRunner's outer NO_CHANGES check wins when both are set.
        assert_eq!(
            plugin_undo_policy(
                PLUGIN_NO_CHANGES | PLUGIN_NO_UNDO,
                pre.clone(),
                1,
                Some(previous.clone())
            ),
            (Some(previous), false)
        );

        // Complete-stack runs (DOES_STACKS on a multi-plane image) reset Undo
        // before processing (PlugInFilterRunner.java 169-171), including for
        // NO_CHANGES filters; NO_UNDO_RESET keeps the previous Undo state.
        let stack_pre = vec![
            PixelPlane::Gray8(vec![1, 2, 3, 4]),
            PixelPlane::Gray8(vec![5, 6, 7, 8]),
        ];
        assert_eq!(
            plugin_undo_policy(PLUGIN_DOES_STACKS, stack_pre.clone(), 2, Some(pre.clone())),
            (None, true)
        );
        assert_eq!(
            plugin_undo_policy(
                PLUGIN_DOES_STACKS | PLUGIN_NO_UNDO_RESET,
                stack_pre.clone(),
                2,
                Some(pre.clone())
            ),
            (Some(stack_pre.clone()), true)
        );
        assert_eq!(
            plugin_undo_policy(PLUGIN_NO_CHANGES | PLUGIN_DOES_STACKS, stack_pre, 2, Some(pre)),
            (None, true)
        );

        // Without DOES_STACKS a stack run behaves like the single image above
        // (only the current slice changes, but Undo covers the whole image).
        let stack_single = vec![
            PixelPlane::Gray8(vec![1, 2, 3, 4]),
            PixelPlane::Gray8(vec![5, 6, 7, 8]),
        ];
        assert_eq!(
            plugin_undo_policy(0, stack_single.clone(), 2, None),
            (Some(stack_single), true)
        );
    }

    #[test]
    fn command_ledger_contains_measure_in_rust_tier1() {
        let spec = Session::lookup_command_spec("Measure").unwrap();
        assert_eq!(spec.tier, ExecutionTier::RustTier1);
        assert_eq!(spec.java_class, "ij.plugin.filter.Analyzer");
    }

    #[test]
    fn session_vertical_slice_records_macro_and_measures() {
        let mut session = Session::new();
        session
            .dispatch(Command::NewRamp8Bit {
                title: "ramp".into(),
                width: 16,
                height: 16,
            })
            .unwrap();
        session
            .dispatch(Command::MakeRectRoi {
                x: 2,
                y: 3,
                width: 8,
                height: 6,
            })
            .unwrap();
        let outcome = session.dispatch(Command::Measure).unwrap();
        match outcome {
            CommandOutcome::Measured(m) => {
                assert_eq!(m.area, 48.0);
                assert_eq!(m.mean, 88.0);
                assert_eq!(m.min, 32.0);
                assert_eq!(m.max, 144.0);
            }
            _ => panic!("expected Measured outcome"),
        }
        assert_eq!(session.macro_recorder.len(), 3);
    }

    #[test]
    fn session_records_oval_polygon_and_line_macros() {
        let mut session = Session::new();
        session
            .dispatch(Command::NewRamp8Bit {
                title: "ramp".into(),
                width: 16,
                height: 16,
            })
            .unwrap();
        session
            .dispatch(Command::MakeOvalRoi {
                x: 2,
                y: 3,
                width: 8,
                height: 6,
            })
            .unwrap();
        session
            .dispatch(Command::MakePolygonRoi {
                points: vec![(2, 2), (12, 3), (9, 11)],
            })
            .unwrap();
        session
            .dispatch(Command::MakeLineRoi {
                x1: 1,
                y1: 2,
                x2: 9,
                y2: 7,
            })
            .unwrap();

        assert_eq!(
            session.macro_recorder,
            vec![
                "newImage(\"ramp\", \"8-bit ramp\", 16, 16, 1);",
                "makeOval(2, 3, 8, 6);",
                "makePolygon(2, 2, 12, 3, 9, 11);",
                "makeLine(1, 2, 9, 7);",
            ]
        );
    }

    #[test]
    fn session_multi_window_management() {
        let mut session = Session::new();
        assert!(session.image_ids().is_empty());
        assert_eq!(session.active_image_id(), None);

        let id1 = match session
            .dispatch(Command::NewRamp8Bit {
                title: "ramp1".into(),
                width: 10,
                height: 10,
            })
            .unwrap()
        {
            CommandOutcome::ImageOpened(id) => id,
            _ => panic!("expected ImageOpened"),
        };

        let id2 = match session
            .dispatch(Command::NewRamp8Bit {
                title: "ramp2".into(),
                width: 20,
                height: 20,
            })
            .unwrap()
        {
            CommandOutcome::ImageOpened(id) => id,
            _ => panic!("expected ImageOpened"),
        };

        assert_eq!(session.image_ids(), vec![id1, id2]);
        assert_eq!(session.active_image_id(), Some(id2));
        assert_eq!(session.get_image(id1).unwrap().title, "ramp1");
        assert_eq!(session.get_image(id2).unwrap().title, "ramp2");

        session.set_active_image(id1).unwrap();
        assert_eq!(session.active_image_id(), Some(id1));

        assert!(session.close_image(id2));
        assert_eq!(session.image_ids(), vec![id1]);
        assert_eq!(session.active_image_id(), Some(id1));

        session.close_all_images();
        assert!(session.image_ids().is_empty());
        assert_eq!(session.active_image_id(), None);
    }
}
