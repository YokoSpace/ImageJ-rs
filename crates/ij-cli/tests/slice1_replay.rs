use ij_bridge::{BridgeError, JavaOracleBridge};
use ij_core::{PixelPlane, Roi};
use std::{error::Error, fs, path::Path, process::Command};

type Check = Result<(), Box<dyn Error>>;

fn oracle() -> JavaOracleBridge {
    JavaOracleBridge::locate_from_repo_root(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .unwrap()
}

fn record(dir: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_ij-cli"))
        .args(["slice1", "--out-dir"])
        .arg(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Neither an old file nor a successful no-op can satisfy the replay check.
    fs::rename(dir.join("Results.tsv"), dir.join("original.tsv")).unwrap();
    fs::rename(dir.join("ramp_saved.tif"), dir.join("original.tif")).unwrap();
}

fn replay(dir: &Path, bridge: &JavaOracleBridge) -> Check {
    let program = fs::read_to_string(dir.join("recorded_macro.ijm"))?;
    bridge.eval_macro(&program)?;
    check_outputs(dir, bridge)
}

fn check_outputs(dir: &Path, bridge: &JavaOracleBridge) -> Check {
    let original = fs::read_to_string(dir.join("original.tsv"))?;
    let replayed = fs::read_to_string(dir.join("Results.tsv"))?;
    // ImageJ 1.54u ResultsTable.saveAs, measured on the 16x16 ramp's 8x6 rectangle.
    if original
        .lines()
        .ne([" \tArea\tMean\tMin\tMax", "1\t48\t88\t32\t144"])
        || original.lines().ne(replayed.lines())
    {
        return Err(format!("Results differ: {original:?} vs {replayed:?}").into());
    }

    let mut probe = String::from(
        r#"function inspectImage() {
            getMinAndMax(lo,hi); getSelectionBounds(x,y,w,h);
            print(getWidth(),getHeight(),bitDepth(),nSlices,lo,hi,selectionType(),x,y,w,h);
            for (i=0;i<256;i++) print(getPixel(i%16,floor(i/16)));
            close();
        }
        newImage("reference","8-bit ramp",16,16,1);
        setMinAndMax(16,240); makeRectangle(2,3,8,6); inspectImage();"#,
    );
    let mut rust = Vec::new();
    for file in ["original.tif", "ramp_saved.tif"] {
        let path = dir.join(file);
        let image = ij_io::load_tiff(&path)?;
        let [PixelPlane::Gray8(pixels)] = &image.slices[..] else {
            return Err("expected one 8-bit plane".into());
        };
        let Some(Roi::Rect(r)) = image.roi else {
            return Err("missing rectangle".into());
        };
        let range = image.display_range;
        rust.push(
            [
                image.width as f64,
                image.height as f64,
                8.,
                1.,
                range.min,
                range.max,
                0.,
                r.x as f64,
                r.y as f64,
                r.width as f64,
                r.height as f64,
            ]
            .into_iter()
            .chain(pixels.iter().map(|&p| f64::from(p)))
            .collect::<Vec<_>>(),
        );
        let escaped = path
            .to_str()
            .unwrap()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        probe.push_str(&format!(r#"open("{escaped}"); inspectImage();"#));
    }
    let java = bridge.eval_macro(&probe)?;
    let values = java
        .stdout
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = values.chunks(11 + 256);
    let expected = rows.next().ok_or("missing Java reference")?;
    if rust.iter().any(|v| v != expected) || rows.ne([expected, expected]) {
        return Err("Rust or Java reopened different TIFF pixels, dimensions, range or ROI".into());
    }
    Ok(())
}

#[test]
fn slice1_macro_recreates_results_and_tiff() {
    let root = tempfile::tempdir().unwrap();
    let bridge = oracle();
    for name in [
        "plain",
        "試料 B",
        #[cfg(unix)]
        r#"試料 "A""#,
    ] {
        let dir = root.path().join(name);
        record(&dir);
        replay(&dir, &bridge).unwrap_or_else(|err| panic!("{name}: {err}"));
    }
}

#[test]
fn slice1_rejects_broken_macro_missing_outputs_and_nonempty_corruption() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let bridge = oracle();
    record(dir);
    let path = dir.join("recorded_macro.ijm");
    let good = fs::read(&path).unwrap();
    fs::write(&path, "print(;)").unwrap();
    assert!(replay(dir, &bridge).unwrap_err().is::<BridgeError>());
    fs::write(&path, "print(1);").unwrap();
    assert!(replay(dir, &bridge).is_err());
    fs::write(path, good).unwrap();
    replay(dir, &bridge).unwrap();
    let results = dir.join("Results.tsv");
    let saved = fs::read(&results).unwrap();
    fs::write(&results, " \tArea\tMean\tMin\tMax\n1\t48\t999\t32\t144\n").unwrap();
    assert!(check_outputs(dir, &bridge).is_err());
    fs::write(results, saved).unwrap();
    fs::write(dir.join("ramp_saved.tif"), "not a TIFF").unwrap();
    assert!(check_outputs(dir, &bridge).is_err());
}
