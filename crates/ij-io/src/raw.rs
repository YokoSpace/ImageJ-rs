use super::{ImageDocument, IoError, PixelPlane, write_atomic};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// Fixed-width raw imports. Packed bitmap, planar RGB and virtual stacks are unsupported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RawType {
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
    Rgb,
    Bgr,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RawOptions {
    pub width: u32,
    pub height: u32,
    pub images: u32,
    pub offset: u64,
    pub gap: u64,
    pub little_endian: bool,
    pub kind: RawType,
}

fn invalid() -> IoError {
    IoError::InvalidImage("invalid or excessive raw image layout".into())
}

/// The layout is explicit. Directory import, white-is-zero, ARGB, ABGR and 24-bit grayscale are unsupported.
pub fn load_raw(path: impl AsRef<Path>, o: RawOptions) -> Result<ImageDocument, IoError> {
    use RawType::*;
    let path = path.as_ref();
    let size = match o.kind {
        U8 => 1,
        I16 | U16 => 2,
        Rgb | Bgr => 3,
        F64 => 8,
        _ => 4,
    };
    let n = u64::from(o.width) * u64::from(o.height);
    if n == 0
        || o.images == 0
        || n.checked_mul(o.images.into())
            .is_none_or(|v| v > 512 * 1024 * 1024 / size.max(4))
    {
        return Err(invalid());
    }
    let bytes = n * size;
    let stride = bytes.checked_add(o.gap).ok_or_else(invalid)?;
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    // FileOpener.validateFileInfo bypasses the length check for small offsets.
    let minimum = if o.height == 1 {
        0
    } else if o.images == 1 {
        bytes / 4
    } else {
        bytes
    };
    if o.offset >= 1000 && o.offset.checked_add(minimum).is_none_or(|v| v > length) {
        return Err(invalid());
    }
    let mut slices = Vec::new();
    let mut start = o.offset;
    for i in 0..o.images {
        let end = start.checked_add(bytes).ok_or_else(invalid)?;
        // ImageReader.readPixels(InputStream,long) tolerates EOF only on the first image.
        if i > 0 && end > length {
            break;
        }
        file.seek(SeekFrom::Start(start))?;
        let mut buf = vec![0; bytes as usize];
        let available = length.saturating_sub(start).min(bytes) as usize;
        file.read_exact(&mut buf[..available])?;
        if o.little_endian && !matches!(o.kind, Rgb | Bgr | U8) {
            for word in buf.chunks_exact_mut(size as usize) {
                word.reverse()
            }
        }
        let plane = match o.kind {
            U8 => PixelPlane::Gray8(buf),
            U16 | I16 => PixelPlane::Gray16(
                buf.chunks_exact(2)
                    .map(|b| {
                        u16::from_be_bytes([b[0], b[1]]) ^ if o.kind == I16 { 0x8000 } else { 0 }
                    })
                    .collect(),
            ),
            Rgb | Bgr => PixelPlane::ColorRgb(
                buf.chunks_exact(3)
                    .map(|b| {
                        if o.kind == Rgb {
                            u32::from_be_bytes([255, b[0], b[1], b[2]])
                        } else {
                            u32::from_be_bytes([255, b[2], b[1], b[0]])
                        }
                    })
                    .collect(),
            ),
            F64 => PixelPlane::Gray32(
                buf.chunks_exact(8)
                    .map(|b| f64::from_be_bytes(b.try_into().unwrap()) as f32)
                    .collect(),
            ),
            I32 | U32 | F32 => PixelPlane::Gray32(
                buf.chunks_exact(4)
                    .map(|b| {
                        let bits = u32::from_be_bytes(b.try_into().unwrap());
                        match o.kind {
                            I32 => bits as i32 as f32,
                            U32 => bits as f32,
                            _ => f32::from_bits(bits),
                        }
                    })
                    .collect(),
            ),
        };
        slices.push(plane);
        if i + 1 < o.images {
            start = start.checked_add(stride).ok_or_else(invalid)?
        }
    }
    let mut doc = ImageDocument::new_stack(
        path.file_name().unwrap_or_default().to_string_lossy(),
        o.width,
        o.height,
        slices,
    )?;
    if o.kind == I16 {
        doc.density = Some(ij_core::DensityCalibration::signed16());
    }
    Ok(doc)
}

/// FileSaver writes consecutive planes without the original header or gaps.
pub fn save_raw(
    path: impl AsRef<Path>,
    doc: &ImageDocument,
    little_endian: bool,
) -> Result<(), IoError> {
    let signed16 = doc.is_signed16();
    let mut out = Vec::new();
    let n = doc.width as usize * doc.height as usize;
    if n == 0 || doc.slices.is_empty() {
        return Err(invalid());
    }
    for plane in &doc.slices {
        if plane.len() != n || (signed16 && !matches!(plane, PixelPlane::Gray16(_))) {
            return Err(invalid());
        }
        match plane {
            PixelPlane::Gray8(p) | PixelPlane::Color256 { pixels: p, .. } => {
                out.extend_from_slice(p)
            }
            PixelPlane::Gray16(p) => {
                for &v in p {
                    let v = if signed16 { v ^ 0x8000 } else { v };
                    out.extend(if little_endian {
                        v.to_le_bytes()
                    } else {
                        v.to_be_bytes()
                    });
                }
            }
            PixelPlane::Gray32(p) => {
                for &v in p {
                    out.extend(if little_endian {
                        v.to_le_bytes()
                    } else {
                        v.to_be_bytes()
                    });
                }
            }
            PixelPlane::ColorRgb(p) => {
                for v in p {
                    out.extend_from_slice(&v.to_be_bytes()[1..]);
                }
            }
        }
    }
    write_atomic(path.as_ref(), &out)?;
    Ok(())
}
