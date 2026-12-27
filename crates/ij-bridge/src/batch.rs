use super::{BridgeError, JavaOracleBridge, plugin::CancellationToken};
use ij_core::ImageDocument;
use ij_io::{load_tiff, save_tiff};
use std::{collections::HashSet, fs, io, process::Command};

#[derive(Debug)]
pub struct MacroWindow {
    /// None for windows created by the macro.
    pub input_id: Option<u32>,
    pub unique_name: Option<String>,
    pub image: ImageDocument,
}

#[derive(Debug)]
pub struct MacroSnapshot {
    /// Surviving windows in Java batch table order.
    pub windows: Vec<MacroWindow>,
    /// Index into windows, independent of input IDs.
    pub active: Option<usize>,
    pub results_tsv: String,
    pub log: String,
    pub stderr: String,
    pub return_value: String,
}

impl JavaOracleBridge {
    /// Runs trusted code in a fresh Java batch session. The caller applies the
    /// complete snapshot only on success. External macro I/O cannot be rolled back.
    pub fn run_trusted_batch(
        &self,
        inputs: &[(u32, &ImageDocument)],
        active: Option<u32>,
        source: &str,
        argument: &str,
        cancel: &CancellationToken,
    ) -> Result<MacroSnapshot, BridgeError> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut ids = HashSet::new();
        if inputs.iter().any(|(id, _)| !ids.insert(*id))
            || active.map_or(!inputs.is_empty(), |id| !ids.contains(&id))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Duplicate window ID or invalid active window",
            )
            .into());
        }
        for (id, image) in inputs {
            write_state(dir.join(format!("in-{id}.state")), image)?;
            save_tiff(dir.join(format!("in-{id}.tif")), image)?;
            fs::write(dir.join(format!("in-{id}.title")), &image.title)?;
        }
        fs::write(dir.join("source.ijm"), source)?;
        fs::write(dir.join("argument"), argument)?;
        let mut cmd = Command::new(&self.runner_script);
        cmd.arg("--trusted-batch")
            .arg(dir)
            .arg(active.map_or_else(|| "-".into(), |id| id.to_string()))
            .args(inputs.iter().map(|(id, _)| id.to_string()));
        let (log, stderr) = self.execute_trusted(&mut cmd, cancel)?;
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidData, "Invalid macro window manifest");
        let mut windows = Vec::new();
        let mut selected = None;
        for (index, line) in fs::read_to_string(dir.join("windows"))?.lines().enumerate() {
            let (origin, focus) = line.split_once(' ').ok_or_else(invalid)?;
            let input_id = if origin == "-" {
                None
            } else {
                let id = origin.parse::<u32>().map_err(|_| invalid())?;
                if !ids.remove(&id) {
                    return Err(invalid().into());
                }
                Some(id)
            };
            match focus {
                "1" if selected.is_none() => selected = Some(index),
                "0" => (),
                _ => return Err(invalid().into()),
            }
            let mut image = load_tiff(dir.join(format!("out-{index}.tif")))?;
            read_state(dir.join(format!("out-{index}.state")), &mut image)?;
            image.title = fs::read_to_string(dir.join(format!("out-{index}.title")))?;
            let flag = dir.join(format!("out-{index}.unique"));
            let unique_name = flag
                .try_exists()?
                .then(|| fs::read_to_string(flag))
                .transpose()?;
            windows.push(MacroWindow {
                input_id,
                unique_name,
                image,
            });
        }
        if !windows.is_empty() && selected.is_none() {
            return Err(invalid().into());
        }
        Ok(MacroSnapshot {
            windows,
            active: selected,
            results_tsv: fs::read_to_string(dir.join("results.tsv"))?,
            log,
            stderr,
            return_value: fs::read_to_string(dir.join("return"))?,
        })
    }
}

pub(super) fn write_state(path: std::path::PathBuf, image: &ImageDocument) -> io::Result<()> {
    let [c, z, t] = image.position;
    let mut state = format!(
        "{} {} {} {c} {z} {t} {}",
        image.n_channels, image.n_slices, image.n_frames, image.current_slice
    );
    if let Some(levels) = image.threshold {
        state.push_str(&format!(" {} {}", levels.lower, levels.upper));
    }
    fs::write(path, state)
}

pub(super) fn read_state(path: std::path::PathBuf, image: &mut ImageDocument) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid macro image state");
    let state = fs::read_to_string(path)?;
    let mut fields = state.split_whitespace();
    let mut number = || {
        fields
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&v| v > 0)
            .ok_or_else(invalid)
    };
    let (nc, nz, nt) = (number()?, number()?, number()?);
    let (c, z, t, index) = (number()?, number()?, number()?, number()?);
    if nc.checked_mul(nz).and_then(|n| n.checked_mul(nt)) != Some(image.slices.len() as u32)
        || c > nc
        || z > nz
        || t > nt
        || index as usize > image.slices.len()
    {
        return Err(invalid());
    }
    image.set_dimensions(nc, nz, nt).map_err(|_| invalid())?;
    image.set_position(c as i32, z as i32, t as i32);
    image.set_slice(index as i32).map_err(|_| invalid())?;
    image.threshold = match (fields.next(), fields.next(), fields.next()) {
        (None, None, None) => None,
        (Some(lower), Some(upper), None) => Some(ij_core::ThresholdLevels {
            lower: lower.parse().map_err(|_| invalid())?,
            upper: upper.parse().map_err(|_| invalid())?,
        }),
        _ => return Err(invalid()),
    };
    Ok(())
}
