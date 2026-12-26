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
    let mut names = Vec::new();
    let mut widths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.')
            || !entry.file_type()?.is_file()
            || (options.filter != "*" && !name.contains(options.filter))
        {
            continue;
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
    let mut accepted = 0;
    for name in files {
        check_progress(progress(accepted, limit))?;
        let mut image = load_image(dir.join(&name))?;
        let (width, height, depth, _) = *template.get_or_insert_with(|| {
            (
                image.width,
                image.height,
                probe_depth.unwrap_or_else(|| image.plane().bit_depth()),
                image.calibration.clone(),
            )
        });
        if (width, height) != (image.width, image.height) {
            continue;
        }
        if image.plane().bit_depth() != depth {
            match depth {
                8 => image.convert_to_8bit(),
                16 => image.convert_to_16bit()?,
                24 => image.convert_to_rgb()?,
                32 => image.convert_to_32bit()?,
                _ => return Err(IoError::InvalidImage(name)),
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
                    .unwrap_or_else(|| (i + 1).to_string());
                format!("{name}:{suffix}")
            } else {
                image
                    .slice_label_property
                    .clone()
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
    stack.calibration = calibration;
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
    let name = options
        .name
        .unwrap_or_else(|| doc.title.rsplit_once('.').map_or(&doc.title, |p| p.0));
    let digits = options.digits.clamp(1, 8);
    let capacity = 10usize.pow(digits as u32);
    if name.contains(['/', '\\', '\0'])
        || doc.slices.len() > capacity
        || options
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
    Ok((0..doc.slices.len())
        .map(|i| {
            let number = (options.start + i) % capacity;
            dir.join(format!("{name}{number:0digits$}.{ext}"))
        })
        .collect())
}

/// Unlike StackWriter.java:150-162, preflight every file and permit cancellation
/// until all encoders finish. Publication is atomic per file, not per directory.
pub fn save_sequence(
    dir: &Path,
    doc: &ImageDocument,
    options: &Export<'_>,
    overwrite: bool,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<(), IoError> {
    let paths = destinations(dir, doc, options)?;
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
        image.display_range = doc.display_range;
        image.slice_label_property = doc.slice_labels.get(i).cloned().flatten();
        image.slice_labels[0] = image.slice_label_property.clone();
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
