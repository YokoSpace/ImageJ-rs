use super::*;
use std::fmt::Write;

/// Reads UTF-8 numeric matrices. Java-specific hexadecimal float literals are unsupported.
pub fn load_text_image(path: impl AsRef<Path>) -> Result<ImageDocument, IoError> {
    let path = path.as_ref();
    let input = fs::read_to_string(path)?;
    let mut width = 1;
    let mut rows = 0;
    let mut pixels = Vec::new();
    let mut first = None;
    for line in input.split_inclusive(['\r', '\n']) {
        let start = pixels.len();
        for token in line
            .split(|c: char| matches!(c,'\0'..='*'|','|'\u{80}'..='\u{ff}'))
            .filter(|s| !s.is_empty())
        {
            first.get_or_insert(token);
            if pixels.len() >= MAX_RASTER_BYTES / 4 {
                return Err(IoError::InvalidImage("text image exceeds 512 MiB".into()));
            }
            pixels.push(token.parse::<f64>().unwrap_or(f64::NAN) as f32);
        }
        let count = pixels.len() - start;
        if count == 0 {
            continue;
        }
        // TextReader.countLines establishes width at EOL and counts only a matching tail.
        if !line.ends_with(['\r', '\n']) && count != width {
            pixels.truncate(start);
            break;
        }
        if rows == 0 {
            width = count
        }
        if count != width {
            return Err(IoError::InvalidImage(format!(
                "Line {} is not the same length as the first line.",
                rows + 1
            )));
        }
        rows += 1;
    }
    if rows > 0
        && pixels[..width].iter().all(|v| v.is_nan())
        && !matches!(first, Some("NaN" | "nan"))
    {
        pixels.drain(..width);
        rows -= 1;
    }
    if rows == 0 {
        return Err(IoError::InvalidImage("empty text image".into()));
    }
    Ok(ImageDocument::new(
        path.file_name().unwrap_or_default().to_string_lossy(),
        width as u32,
        rows,
        PixelPlane::Gray32(pixels),
    )?)
}

fn number(v: f32, precision: i32) -> String {
    let p = precision.unsigned_abs().min(9) as usize;
    match v {
        f32::INFINITY => "Infinity".into(),
        f32::NEG_INFINITY => "-Infinity".into(),
        f32::MAX => "3.4e38".into(),
        _ if precision < 0 => format!("{v:.p$E}"),
        _ if p == 0 => format!("{:.0}", v.round()),
        _ => format!("{v:.p$}"),
    }
}

/// Exports the active slice. Negative precision selects scientific notation.
pub fn save_text_image(
    path: impl AsRef<Path>,
    doc: &ImageDocument,
    precision: i32,
) -> Result<(), IoError> {
    let path = path.as_ref();
    let sep = if matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("csv" | "CSV")
    ) {
        ','
    } else {
        '\t'
    };
    let plane = current_plane(doc)?;
    let mut out = String::new();
    for i in 0..plane.len() {
        if i % doc.width as usize != 0 {
            out.push(sep)
        }
        match plane {
            PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. }
                if doc.density.is_some() =>
            {
                out.push_str(&number(doc.density_value(v[i] as f64) as f32, precision))
            }
            PixelPlane::Gray16(v) if doc.density.is_some() => {
                out.push_str(&number(doc.density_value(v[i] as f64) as f32, precision))
            }
            PixelPlane::Gray8(v) | PixelPlane::Color256 { pixels: v, .. } => {
                write!(out, "{}", v[i]).unwrap()
            }
            PixelPlane::Gray16(v) => write!(out, "{}", v[i]).unwrap(),
            PixelPlane::Gray32(v) => out.push_str(&number(v[i], precision)),
            PixelPlane::ColorRgb(v) => {
                let [_, r, g, b] = v[i].to_be_bytes();
                out.push_str(&number((r as f32 + g as f32 + b as f32) / 3., precision));
            }
        }
        if (i + 1) % doc.width as usize == 0 {
            out.push('\n')
        }
    }
    write_atomic(path, out.as_bytes())?;
    Ok(())
}
