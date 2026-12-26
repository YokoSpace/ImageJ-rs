use ij_bridge::JavaOracleBridge;
use ij_core::{
    BackgroundOptions, MeasurementFlags as Flags, Roi, ZProjectionMethod, ZProjectionOptions,
};
use ij_io::sequence::{Selection, open_sequence};
use ij_session::{Command, Session};
use std::{fs, path::Path};

const WORKFLOW: &str = r#"
for (z=1; z<=3; z++) {
    newImage("source", "8-bit black", 12, 10, 1);
    for (y=0; y<10; y++) for (x=0; x<12; x++) {
        signal=0;
        if (x>=2 && x<=3 && y>=2 && y<=4) signal=80+z*12;
        if (x>=8 && x<=9 && y>=5 && y<=7) signal=105+z*9;
        setPixel(x,y,10+x+y+z+signal);
    }
    run("Set Scale...", "distance=2 known=1 unit=um");
    saveAs("Tiff", root+"input/z"+z+".tif");
    close();
}
File.openSequence(root+"input/", "");
getDimensions(w,h,c,z,t);
print("Sequence="+w+","+h+","+c+","+z+","+t);
run("Z Project...", "start=1 stop=3 projection=[Max Intensity]");
run("Subtract Background...", "rolling=5");
setThreshold(60,255);
run("Create Selection");
getSelectionBounds(x,y,w,h);
print("Selection="+selectionType()+","+x+","+y+","+w+","+h);
run("Set Measurements...", "area mean min integrated redirect=None decimal=3");
run("Measure");
// In batch mode another Measure resets Results. Duplicate the measured cells for Summarize.
headings=split("Area Mean Min Max IntDen RawIntDen");
for (h=0; h<headings.length; h++) {
    value=getResult(headings[h],0);
    // IJ.java:1027 caps d2s at nine decimals. Binary scaling preserves the low bits.
    print("Measured="+d2s(value*16777216, 9));
    setResult(headings[h],1,value);
}
run("Summarize");
saveAs("Results",root+"results.csv");
saveAs("Tiff",root+"projected.tif");
"#;

const PROBE: &str = r#"
getDimensions(w,h,c,z,t);
getPixelSize(unit,dx,dy,dz);
print("Calibration="+unit+","+dx+","+dy+","+dz);
print("Reopened="+w+","+h+","+c+","+z+","+t+","+bitDepth+","+selectionType());
for (y=0; y<h; y++) {
    line="";
    for (x=0; x<w; x++) line=line+getPixel(x,y)+":"+selectionContains(x,y)+",";
    print("Pixels "+y+"="+line);
}
"#;

#[test]
fn sequence_to_summary_and_reopened_composite_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let input = root.join("input");
    fs::create_dir(&input).unwrap();
    let bridge = JavaOracleBridge::locate_from_repo_root(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    )
    .unwrap();
    let prefix = format!("root=\"{}/\";\n", root.display());
    let reference = bridge
        .eval_macro(&format!(
            "{prefix}{WORKFLOW}open(root+\"projected.tif\");{PROBE}"
        ))
        .unwrap()
        .stdout;
    assert!(reference.contains("Sequence=12,10,1,3,1"), "{reference}");
    assert!(reference.contains("Selection=9,2,2,8,6"), "{reference}");
    let stack = open_sequence(&input, &Selection::default(), |_, _| true).unwrap();
    assert_eq!(
        (
            stack.width,
            stack.height,
            stack.n_channels,
            stack.n_slices,
            stack.n_frames
        ),
        (12, 10, 1, 3, 1)
    );
    let mut session = Session::new();
    session.insert_doc(stack);
    let rust_tif = root.join("rust.tif");
    let results = root.join("results.tsv");
    for command in [
        Command::ZProject {
            options: ZProjectionOptions {
                method: ZProjectionMethod::Max,
                start_slice: 1.,
                stop_slice: 3.,
            },
        },
        Command::SubtractBackground {
            options: BackgroundOptions {
                radius: 5.,
                ..Default::default()
            },
            whole_stack: false,
        },
        Command::SetThreshold {
            lower: 60.,
            upper: 255.,
        },
        Command::CreateSelection,
        Command::SetMeasurements {
            flags: Flags::AREA | Flags::MEAN | Flags::MIN_MAX | Flags::INTEGRATED_DENSITY,
            precision: 3,
        },
        Command::Measure,
        Command::Measure,
        Command::Summarize,
        Command::SaveResultsTsv {
            path: results.clone(),
        },
        Command::SaveTiff {
            path: rust_tif.clone(),
        },
    ] {
        session.dispatch(command).unwrap();
    }
    let projected = session.active_doc().unwrap();
    let Some(Roi::Shape(shape)) = &projected.roi else {
        panic!("expected a composite selection")
    };
    assert_eq!(shape.contours.len(), 2);
    assert_eq!(shape.bounds(), (2, 2, 8, 6));
    let measured: Vec<f64> = reference
        .lines()
        .filter_map(|line| line.strip_prefix("Measured="))
        .map(|v| v.parse::<f64>().unwrap() / 16_777_216.)
        .collect();
    assert_eq!(session.results.rows.len(), 6);
    for row in &session.results.rows[..2] {
        assert_eq!(
            [
                row.area,
                row.mean,
                row.min,
                row.max,
                row.int_den,
                row.raw_int_den
            ]
            .as_slice(),
            measured
        );
    }
    // The fixture contains only numeric cells and fixed summary labels.
    let csv = fs::read_to_string(root.join("results.csv")).unwrap();
    let tsv = fs::read_to_string(results).unwrap();
    assert_eq!(
        tsv.lines().collect::<Vec<_>>(),
        csv.replace(',', "\t").lines().collect::<Vec<_>>()
    );
    let reopened = ij_io::load_tiff(&rust_tif).unwrap();
    assert_eq!(reopened.slices, projected.slices);
    assert_eq!(reopened.roi_mask().unwrap(), projected.roi_mask().unwrap());
    let cal = &reopened.calibration;
    assert_eq!(
        (
            cal.unit.as_str(),
            cal.pixel_width,
            cal.pixel_height,
            cal.pixel_depth
        ),
        ("µm", 0.5, 0.5, 1.)
    );
    let actual = bridge
        .eval_macro(&format!("{prefix}open(root+\"rust.tif\");{PROBE}"))
        .unwrap()
        .stdout;
    let fields = |text: &str| {
        text.lines()
            .filter(|l| {
                l.starts_with("Calibration=")
                    || l.starts_with("Reopened=")
                    || l.starts_with("Pixels ")
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let expected = fields(&reference);
    assert!(
        reference.contains("Reopened=12,10,1,1,1,8,9"),
        "{reference}"
    );
    assert_eq!(expected.len(), 12, "{reference}");
    assert_eq!(fields(&actual), expected);
}
