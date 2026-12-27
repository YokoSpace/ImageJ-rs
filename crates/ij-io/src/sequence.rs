//! FolderOpener and StackWriter for ordinary (non-virtual) image sequences.
use super::{
    ImageFileFormat, IoError, load_image, save_bmp, save_gif, save_jpeg, save_png, save_tiff,
};
use ij_core::ImageDocument;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Selection<'a> {
    pub filter: &'a str,
    pub start: usize,
    pub count: usize,
    pub step: usize,
}

fn numeric_key(name: &str, widths: &mut Vec<usize>, measure: bool) -> String {
    let mut key = String::new();
    let mut index = 0;
    for part in name
        .as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
    {
        if part[0].is_ascii_digit() {
            if index == widths.len() {
                widths.push(0);
            }
            widths[index] = widths[index].max(part.len());
            if !measure {
                key.extend(std::iter::repeat_n('0', widths[index] - part.len()));
            }
            index += 1;
        }
        if !measure {
            key.push_str(std::str::from_utf8(part).unwrap());
        }
    }
    key.to_lowercase()
}

fn check_progress(ok: bool) -> Result<(), IoError> {
    if !ok {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "sequence cancelled").into());
    }
    Ok(())
}

/// Progress receives completed files and an upper bound. Returning false discards the stack.
pub fn open_sequence(
    dir: &Path,
    options: &Selection<'_>,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<ImageDocument, IoError> {
    // FolderOpener.java:657-665,689-697 uses replaceAll and tests for a shorter name.
    let pattern = options
        .filter
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'));
    let regex = pattern
        .map(fancy_regex::Regex::new)
        .transpose()
        .map_err(|e| IoError::InvalidImage(e.to_string()))?;
    let mut names = Vec::new();
    let mut widths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') || !entry.file_type()?.is_file() {
            continue;
        }
        let literal = pattern.unwrap_or(options.filter);
        if options.filter != "*" && !name.contains(literal) {
            let Some(re) = &regex else { continue };
            let mut matched = false;
            for hit in re.find_iter(&name) {
                if !hit
                    .map_err(|e| IoError::InvalidImage(e.to_string()))?
                    .as_str()
                    .is_empty()
                {
                    matched = true;
                    break;
                }
            }
            if !matched {
                continue;
            }
        }
        let Some((_, ext)) = name.rsplit_once('.') else {
            continue;
        };
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "tif" | "tiff" | "png" | "jpg" | "jpeg" | "bmp" | "gif"
        ) {
            continue;
        }
        numeric_key(&name, &mut widths, true);
        names.push(name);
    }
    names.sort_by_cached_key(|name| numeric_key(name, &mut widths, false));
    let start = if options.start > names.len() {
        0
    } else {
        options.start.saturating_sub(1)
    };
    // FolderOpener.java:198-210 probes the filtered list before applying start.
    let probe_depth = names[..start].iter().find_map(|name| {
        load_image(dir.join(name))
            .ok()
            .map(|image| image.plane().bit_depth())
    });
    let files = names.into_iter().skip(start).step_by(options.step.max(1));
    let limit = if options.count == 0 {
        files.len()
    } else {
        options.count.min(files.len())
    };
    let mut planes = Vec::new();
    let mut labels = Vec::new();
    let mut template = None;
    let mut same_width = true;
    let mut density = None;
    let mut display_lut = None;
    let mut display_range: Option<ij_core::DisplayRange> = None;
    let mut accepted = 0;
    for name in files {
        check_progress(progress(accepted, limit))?;
        let mut image = load_image(dir.join(&name))?;
        let (width, height, depth, ref cal) = *template.get_or_insert_with(|| {
            let depth = probe_depth.unwrap_or_else(|| image.plane().bit_depth());
            if depth == image.plane().bit_depth() && matches!(depth, 8 | 16) {
                density = image.density.clone();
            }
            (image.width, image.height, depth, image.calibration.clone())
        });
        if (width, height) != (image.width, image.height) {
            continue;
        }
        same_width &= (image.calibration.pixel_width - cal.pixel_width).abs() <= 1e-10;
        if image.plane().bit_depth() != depth {
            match depth {
                8 => image.convert_to_8bit(),
                16 => image.convert_to_16bit()?,
                24 => image.convert_to_rgb()?,
                32 => image.convert_to_32bit()?,
                _ => return Err(IoError::InvalidImage(name)),
            }
        }
        if accepted == 0 {
            display_lut = image.current_display_lut().cloned();
        }
        // FolderOpener uses processor bounds, including any saved contrast settings.
        if matches!(depth, 16 | 32) {
            let range = display_range.get_or_insert(image.display_range);
            if image.display_range.min < range.min {
                range.min = image.display_range.min;
            }
            if image.display_range.max > range.max {
                range.max = image.display_range.max;
            }
        }
        let multi = image.slices.len() > 1;
        for (i, plane) in image.slices.into_iter().enumerate() {
            let label = if multi {
                let suffix = image
                    .slice_labels
                    .get(i)
                    .cloned()
                    .flatten()
                    .filter(|label| label.encode_utf16().count() <= 15)
                    .unwrap_or_else(|| (i + 1).to_string());
                format!("{name}:{suffix}")
            } else {
                image
                    .slice_labels
                    .first()
                    .cloned()
                    .flatten()
                    .filter(|label| {
                        !label.starts_with("Software") && !label.starts_with("ImageDescription")
                    })
                    .or_else(|| image.slice_label_property.clone())
                    .unwrap_or_else(|| name.clone())
            };
            labels.push(Some(label));
            planes.push(plane);
        }
        accepted += 1;
        if accepted == limit {
            break;
        }
    }
    let (width, height, _, calibration) =
        template.ok_or_else(|| IoError::InvalidImage("no matching images".into()))?;
    let mut stack = ImageDocument::new_stack(
        dir.file_name().unwrap_or_default().to_string_lossy(),
        width,
        height,
        planes,
    )?;
    stack.slice_labels = labels;
    stack.display_lut = display_lut;
    if let Some(range) = display_range {
        stack.set_display_range(range);
    }
    // FolderOpener.java:400-408 derives missing Z spacing from the first pixel width.
    if same_width {
        stack.calibration = calibration;
        if stack.calibration.pixel_depth == 1.0 {
            stack.calibration.pixel_depth = stack.calibration.pixel_width;
        }
        stack.density = density;
    }
    Ok(stack)
}

pub struct Export<'a> {
    pub format: ImageFileFormat,
    pub name: Option<&'a str>,
    pub start: usize,
    pub digits: usize,
}

pub fn destinations(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
) -> Result<Vec<PathBuf>, IoError> {
    plan(dir, doc, options, false)
}

pub fn label_destinations(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
) -> Result<Vec<PathBuf>, IoError> {
    plan(dir, doc, options, true)
}

fn short_label(label: &str) -> Option<String> {
    let first = label.split_once('\n').map_or(label, |p| p.0);
    if first.is_empty() {
        return None;
    }
    let mut chars: Vec<_> = first.chars().collect();
    let n = chars.len();
    if n > 4 && chars[n - 4] == '.' && !chars[n - 1].is_numeric() {
        chars.truncate(n - 4);
    }
    Some(
        chars
            .into_iter()
            .take(111)
            .collect::<String>()
            .replace('/', "-"),
    )
}

fn plan(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
    labels: bool,
) -> Result<Vec<PathBuf>, IoError> {
    let hyper = doc.is_hyperstack();
    if hyper && labels {
        return Err(IoError::InvalidImage(
            "Hyperstacks require axis numbering".into(),
        ));
    }
    let name = options
        .name
        .unwrap_or_else(|| doc.title.rsplit_once('.').map_or(&doc.title, |p| p.0));
    let digits = options.digits.clamp(1, 8);
    let capacity = 10usize.pow(digits as u32);
    if name.contains(['/', '\\', '\0'])
        || (!hyper && !labels && doc.slices.len() > capacity)
        || !hyper
            && options
                .start
                .checked_add(doc.slices.len())
                .is_none_or(|n| n > i32::MAX as usize + 1)
    {
        return Err(IoError::InvalidImage(
            "invalid sequence name or numbering".into(),
        ));
    }
    let ext = match options.format {
        ImageFileFormat::Tiff => "tif",
        ImageFileFormat::Png => "png",
        ImageFileFormat::Jpeg => "jpeg",
        ImageFileFormat::Bmp => "bmp",
        ImageFileFormat::Gif => "gif",
    };
    let mut seen = std::collections::HashSet::new();
    let mut paths = Vec::new();
    for i in 0..doc.slices.len() {
        let label = if labels {
            doc.slice_labels
                .get(i)
                .and_then(Option::as_deref)
                .and_then(short_label)
        } else {
            None
        };
        let file = if let Some(label) = label {
            if ext == "tif" && label.to_ascii_lowercase().ends_with(".tiff") {
                label
            } else {
                format!("{label}.{ext}")
            }
        } else if hyper {
            let [c, z, t] = doc.convert_index_to_position((i + 1) as i32)?;
            let mut file = name.to_owned();
            for (axis, count, pos) in [
                ('t', doc.n_frames, t),
                ('z', doc.n_slices, z),
                ('c', doc.n_channels, c),
            ] {
                if count > 1 {
                    let n = pos as usize % capacity;
                    file.push_str(&format!("_{axis}{n:0digits$}"));
                }
            }
            format!("{file}.{ext}")
        } else {
            let n = (options.start + i) % capacity;
            format!("{name}{n:0digits$}.{ext}")
        };
        if file.contains(['\\', '\0']) || !seen.insert(file.to_lowercase()) {
            return Err(IoError::InvalidImage(format!(
                "Duplicate or invalid sequence filename: {file}"
            )));
        }
        paths.push(dir.join(file));
    }
    Ok(paths)
}

/// Unlike StackWriter.java:150-162, preflight every file and permit cancellation
/// until all encoders finish. Publication is atomic per file, not per directory.
pub fn save_sequence(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
    overwrite: bool,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<(), IoError> {
    save_with_labels(dir, doc, options, false, overwrite, progress)
}

pub fn save_with_labels(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
    labels: bool,
    overwrite: bool,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<(), IoError> {
    let paths = plan(dir, doc, options, labels)?;
    for path in &paths {
        match path.symlink_metadata() {
            Ok(meta) if !overwrite || !meta.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    path.display().to_string(),
                )
                .into());
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    let staging = tempfile::tempdir_in(dir)?;
    let mut pending = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        check_progress(progress(i, paths.len()))?;
        let mut image =
            ImageDocument::new(&doc.title, doc.width, doc.height, doc.slices[i].clone())?;
        image.calibration = doc.calibration.clone();
        image.density = doc.density.clone();
        // StackWriter.java:119-123 cycles channel LUTs independently of the active slice.
        let channel = doc
            .composite_display
            .as_ref()
            .filter(|_| doc.is_hyperstack() && doc.n_channels > 1)
            .and_then(|display| display.channels.get(i % doc.n_channels as usize));
        image.display_lut = channel
            .map(|c| &c.lut)
            .or_else(|| doc.current_display_lut())
            .cloned();
        image.display_range = channel.map_or(doc.display_range, |c| c.display_range);
        image.byte_lut_range = channel.map_or(doc.byte_lut_range, |c| c.byte_lut_range);
        image.slice_labels[0] = doc.slice_labels.get(i).cloned().flatten();
        image.slice_label_property = image.slice_labels[0]
            .clone()
            .filter(|label| !label.is_empty() && !label.contains('\n'));
        let tmp = staging.path().join(i.to_string());
        match options.format {
            ImageFileFormat::Tiff => save_tiff(&tmp, &image)?,
            ImageFileFormat::Png => save_png(&tmp, &image)?,
            ImageFileFormat::Jpeg => save_jpeg(&tmp, &image, 85)?,
            ImageFileFormat::Bmp => save_bmp(&tmp, &image)?,
            ImageFileFormat::Gif => save_gif(&tmp, &image)?,
        }
        pending.push((tmp, path));
    }
    check_progress(progress(paths.len(), paths.len()))?;
    for (tmp, path) in pending {
        if overwrite {
            fs::rename(tmp, path)?;
        } else {
            fs::hard_link(tmp, path)?;
        }
    }
    Ok(())
}
