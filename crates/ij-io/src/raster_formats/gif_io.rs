use super::*;
use gif::{DecodeOptions, DisposalMethod, Encoder, Frame, Repeat};
use ij_core::Lut256;

fn invalid(e: impl std::fmt::Display) -> IoError {
    IoError::InvalidImage(format!("GIF: {e}"))
}

fn color(table: &[u8], i: usize) -> Result<u32, IoError> {
    let c = table
        .get(3 * i..3 * i + 3)
        .ok_or_else(|| invalid("missing palette entry"))?;
    Ok(u32::from_be_bytes([255, c[0], c[1], c[2]]))
}

/// Single-frame GIFs retain palette indices, without a separate transparency channel.
/// Animation delays and loop counts are not retained.
pub fn load_gif(path: impl AsRef<Path>) -> Result<ImageDocument, IoError> {
    let path = path.as_ref();
    let mut opts = DecodeOptions::new();
    opts.check_frame_consistency(true);
    let mut reader = opts.read_info(fs::File::open(path)?).map_err(invalid)?;
    let (w, h) = (usize::from(reader.width()), usize::from(reader.height()));
    let n = w * h;
    if n == 0 || n > MAX_RASTER_BYTES / 4 {
        return Err(invalid("invalid canvas size"));
    }
    let global = reader.global_palette().unwrap_or_default().to_vec();
    let bg = reader.bg_color().unwrap_or(0);
    let mut background = color(&global, bg).ok();
    let mut canvas = vec![0; n];
    let mut planes = Vec::new();
    let mut single = None;
    while let Some(frame) = reader.read_next_frame().map_err(invalid)? {
        if planes.len() >= MAX_RASTER_BYTES / 4 / n {
            return Err(invalid("stack exceeds 512 MiB"));
        }
        let table = frame.palette.as_deref().unwrap_or(&global);
        let fw = usize::from(frame.width);
        let fh = usize::from(frame.height);
        if fw == 0 || fh == 0 || frame.buffer.len() != fw * fh {
            return Err(invalid("invalid frame size"));
        }
        if planes.is_empty() && (fw, fh) == (w, h) {
            let pixels = frame.buffer.to_vec();
            let mut lut = Lut256::default();
            for (i, c) in table.chunks_exact(3).enumerate() {
                lut.r[i] = c[0];
                lut.g[i] = c[1];
                lut.b[i] = c[2];
            }
            single = Some(if lut.is_default() {
                PixelPlane::Gray8(pixels)
            } else {
                PixelPlane::Color256 {
                    pixels,
                    lut: Box::new(lut),
                }
            });
        }
        if frame.palette.is_none() && usize::from(frame.transparent.unwrap_or(0)) == bg {
            background = None
        }
        let left = usize::from(frame.left);
        let top = usize::from(frame.top);
        for (y, row) in frame.buffer.chunks_exact(fw).enumerate() {
            for (x, &index) in row.iter().enumerate() {
                // GIF_Reader.java:716 writes even the transparent entry, which is zero.
                canvas[(y + top) * w + x + left] = if Some(index) == frame.transparent {
                    0
                } else {
                    color(table, index.into())?
                };
            }
        }
        planes.push(PixelPlane::ColorRgb(canvas.clone()));
        // GIF_Reader.java:501 shifts by one, so Keep becomes 2 and Background becomes 4.
        match frame.dispose {
            DisposalMethod::Any => canvas.fill(0),
            DisposalMethod::Keep => {
                if let Some(bg) = background {
                    for y in top..top + fh {
                        canvas[y * w + left..y * w + left + fw].fill(bg)
                    }
                }
            }
            _ => {}
        }
    }
    if planes.len() == 1 {
        if let Some(p) = single {
            planes[0] = p
        }
    } else if matches!(planes.first(),Some(PixelPlane::ColorRgb(p)) if p.iter().all(|v| (v&255)*0x10101==v&0xffffff))
    {
        for p in &mut planes {
            if let PixelPlane::ColorRgb(rgb) = p {
                *p = PixelPlane::Gray8(
                    rgb.iter()
                        .map(|v| (((v >> 16 & 255) + (v >> 8 & 255) + (v & 255) + 1) / 3) as u8)
                        .collect(),
                );
            }
        }
    }
    Ok(ImageDocument::new_stack(
        path.file_name().unwrap_or_default().to_string_lossy(),
        w as u32,
        h as u32,
        planes,
    )?)
}

/// Writes all slices. Timing, overlay flattening and transparent-index preferences are not exported.
/// RGB quantization uses the gif encoder and may differ from Java for more than 256 colors.
pub fn save_gif(path: impl AsRef<Path>, doc: &ImageDocument) -> Result<(), IoError> {
    current_plane(doc)?;
    let w = u16::try_from(doc.width).map_err(invalid)?;
    let h = u16::try_from(doc.height).map_err(invalid)?;
    let mut out = Vec::new();
    {
        let mut enc = Encoder::new(&mut out, w, h, &[]).map_err(invalid)?;
        if doc.slices.len() > 1 {
            enc.set_repeat(Repeat::Infinite).map_err(invalid)?;
        }
        let gray = Lut256::default();
        for plane in &doc.slices {
            if plane.len() != usize::from(w) * usize::from(h) {
                return Err(invalid("inconsistent slice size"));
            }
            let mut frame = if matches!(plane, PixelPlane::ColorRgb(_)) {
                Frame::from_rgb(w, h, &rgb_from_plane(plane)?)
            } else {
                let (pixels, lut) = match plane {
                    PixelPlane::Color256 { pixels, lut } => (pixels.clone(), lut.as_ref()),
                    _ => (
                        display_gray8(doc, plane)?,
                        doc.display_lut.as_ref().unwrap_or(&gray),
                    ),
                };
                let palette: Vec<_> = lut
                    .r
                    .iter()
                    .zip(&lut.g)
                    .zip(&lut.b)
                    .flat_map(|((&r, &g), &b)| [r, g, b])
                    .collect();
                if palette.len() != 768 {
                    return Err(invalid("invalid palette"));
                }
                Frame::from_palette_pixels(w, h, pixels, palette, None)
            };
            frame.delay = 10;
            enc.write_frame(&frame).map_err(invalid)?;
        }
        enc.into_inner().map_err(invalid)?;
    }
    write_atomic(path.as_ref(), &out)?;
    Ok(())
}
