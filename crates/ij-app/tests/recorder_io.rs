use ij_app::{ImageJApp, action::AppAction};
use ij_core::{ImageDocument, PixelPlane, math::MathOperation};
use ij_io::{RawOptions, RawType};
use ij_session::Command;
use std::{
    fs,
    time::{Duration, Instant},
};

fn wait(app: &mut ImageJApp) {
    let ctx = egui::Context::default();
    let start = Instant::now();
    while app.sequence_running() || app.macro_editor.running() {
        assert!(start.elapsed() < Duration::from_secs(40));
        app.poll_macro();
        let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.dialogs.last_error, None);
}

#[test]
fn recorder_java_io_roundtrip() {
    for kind in ["raw", "quoted", "text", "sequence"] {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let input = d.join(r#"日本 "A" \x.tif"#);
        let out = d.join(match kind {
            "raw" => "copy.raw",
            "text" => "copy.txt",
            "sequence" => "copy",
            _ => r#"保存 "B" \z.tif"#,
        });
        let mut a = ImageJApp::new();
        assert!(a.import_text_image(d.join("missing.csv")).is_err());
        assert!(a.dialogs.last_error.take().is_some());
        a.perform(AppAction::ImportSequence, &Default::default());
        a.cancel_sequence();
        assert!(a.session.macro_recorder.is_empty());
        let save = |path, first| {
            ij_io::save_tiff(
                path,
                &ImageDocument::new_stack(
                    "test",
                    2,
                    2,
                    vec![PixelPlane::Gray16(vec![first, 2, 3, 4])],
                )
                .unwrap(),
            )
            .unwrap()
        };
        save(d.join("other.tif"), 10);
        let opts = RawOptions {
            width: 2,
            height: 2,
            images: 2,
            offset: 1,
            gap: 1,
            little_endian: true,
            kind: RawType::I16,
        };
        match kind {
            "quoted" => {
                save(input.clone(), 1);
                a.open_image_file(input).unwrap();
                a.session
                    .dispatch(Command::SetScale {
                        distance: 2.,
                        known: 1.,
                        aspect: 1.,
                        unit: r#"日本 "A" \unit"#.into(),
                    })
                    .unwrap();
            }
            "raw" => {
                let file = d.join("test.raw");
                fs::write(
                    &file,
                    [0, 1, 0, 2, 0, 3, 0, 4, 0, 0, 5, 0, 6, 0, 7, 0, 8, 0],
                )
                .unwrap();
                a.import_raw(file, opts).unwrap();
            }
            "text" => {
                let file = d.join("test.csv");
                fs::write(&file, "1,2\n3,4\n").unwrap();
                a.import_text_image(file).unwrap();
            }
            _ => {
                let dir = d.join("seq");
                fs::create_dir(&dir).unwrap();
                for i in 1..=5 {
                    save(dir.join(format!("img{i}.tif")), i);
                }
                a.perform(AppAction::ImportSequence, &Default::default());
                let s = a.sequence.as_mut().unwrap();
                s.directory = dir.display().to_string();
                s.start = 2;
                s.step = 2;
                s.count = 2;
                s.filter = "img".into();
                a.submit_sequence();
                wait(&mut a);
            }
        }
        a.session
            .dispatch(Command::Math {
                operation: MathOperation::Add(1.),
                whole_stack: false,
            })
            .unwrap();
        match kind {
            "quoted" => a.save_active_tiff(out.clone()).unwrap(),
            "raw" => a.save_active_raw(out.clone(), true).unwrap(),
            "text" => a.save_active_text_image(out.clone()).unwrap(),
            _ => {
                fs::create_dir(&out).unwrap();
                a.perform(AppAction::SaveSequence, &Default::default());
                let s = a.sequence.as_mut().unwrap();
                s.directory = out.display().to_string();
                s.name = "frame".into();
                s.start = 7;
                s.digits = 3;
                a.submit_sequence();
                wait(&mut a);
            }
        }
        if out.is_dir() {
            fs::remove_dir_all(&out).unwrap();
            fs::create_dir(&out).unwrap();
        } else {
            fs::remove_file(&out).unwrap();
        }
        a.import_recording();
        let mut b = ImageJApp::new();
        let other = b.open_image_file(d.join("other.tif")).unwrap();
        let before = b.session.macro_recorder.clone();
        b.macro_editor.source = a.macro_editor.source;

        b.run_macro().unwrap();
        wait(&mut b);
        assert_eq!(b.open_window_count(), 2, "{}", b.macro_editor.status);
        assert_eq!(b.session.macro_recorder, before);
        assert_eq!(
            b.session.get_image(other).unwrap().plane(),
            &PixelPlane::Gray16(vec![10, 2, 3, 4])
        );
        let expected = a.session.active_doc().unwrap();
        let actual = b.session.active_doc().unwrap();
        assert_eq!(actual.slices, expected.slices);
        match kind {
            "quoted" => {
                assert_eq!(actual.calibration.unit, expected.calibration.unit);
                assert_eq!(ij_io::load_image(out).unwrap().plane(), expected.plane());
            }
            "text" => assert_eq!(
                ij_io::load_text_image(out).unwrap().plane(),
                expected.plane()
            ),
            "raw" => assert_eq!(
                fs::read(out).unwrap(),
                [2, 0, 3, 0, 4, 0, 5, 0, 5, 0, 6, 0, 7, 0, 8, 0]
            ),
            _ => {
                assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
                for (index, pixels) in expected.slices.iter().enumerate() {
                    let path = out.join(format!("frame{:03}.tif", index + 7));
                    let reopened = ij_io::load_tiff(&path).unwrap();
                    assert_eq!(reopened.plane(), pixels);
                    assert_eq!(reopened.slice_label_property, expected.slice_labels[index]);
                    let mut check = ImageJApp::new();
                    check.macro_editor.source = format!(
                        r#"open("{}"); print(getWidth(), getHeight(), getPixel(0,0), getPixel(1,0), getPixel(0,1), getPixel(1,1)); close();"#,
                        path.display()
                    );
                    check.run_macro().unwrap();
                    wait(&mut check);
                    let values: Vec<f64> = check
                        .macro_editor
                        .log
                        .split_whitespace()
                        .map(|v| v.parse().unwrap())
                        .collect();
                    assert_eq!(
                        values,
                        [
                            2.,
                            2.,
                            pixels.sample_f64(0),
                            pixels.sample_f64(1),
                            pixels.sample_f64(2),
                            pixels.sample_f64(3)
                        ],
                        "{}",
                        check.macro_editor.status
                    );
                }
            }
        }
    }
}

#[test]
fn recorded_scale_units_replay_as_single_values() {
    let mut session = ij_session::Session::new();
    session.insert_doc(ImageDocument::new_ramp_8bit("ramp", 2, 2).unwrap());
    let mut program = String::from(r#"newImage("ramp","8-bit ramp",2,2,1);"#);
    let units = ["my unit", r#"日本 "A" \unit"#, "dose [a.u.]"];
    for unit in units {
        session
            .dispatch(Command::SetScale {
                distance: 2.,
                known: 1.,
                aspect: 1.,
                unit: unit.into(),
            })
            .unwrap();
        program.push_str(session.macro_recorder.last().unwrap());
        program.push_str("getPixelSize(unit,w,h); print(unit,w,h);");
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let java = ij_bridge::JavaOracleBridge::locate_from_repo_root(root)
        .unwrap()
        .eval_macro(&program)
        .unwrap();
    assert_eq!(
        java.stdout.lines().collect::<Vec<_>>(),
        units.map(|u| format!("{u} 0.5 0.5"))
    );
}

#[test]
fn signed_calculator_recording_replays_quoted_titles_without_modifying_inputs() {
    use ij_app::stack_process::StackProcessChoice;
    for process in [StackProcessChoice::Current, StackProcessChoice::All] {
        let dir = tempfile::tempdir().unwrap();
        let fixture = || {
            let mut app = ImageJApp::new();
            for (name, start) in [(r#"元 "A".tif"#, 32766), (r#"元 \B.tif"#, 32770)] {
                let mut image = ImageDocument::new_stack(
                    name,
                    2,
                    1,
                    vec![
                        PixelPlane::Gray16(vec![start, start + 1]),
                        PixelPlane::Gray16(vec![start + 3, start + 4]),
                    ],
                )
                .unwrap();
                image.density = Some(ij_core::DensityCalibration::signed16());
                let path = dir.path().join(name);
                ij_io::save_tiff(&path, &image).unwrap();
                app.open_image_file(path).unwrap();
            }
            app.session.macro_recorder.clear();
            app
        };
        let mut app = fixture();
        let mut replay = fixture();
        let originals: Vec<_> = app
            .session
            .image_ids()
            .into_iter()
            .map(|id| (id, app.session.get_image(id).unwrap().slices.clone()))
            .collect();
        app.open_image_calculator_dialog().unwrap();
        let dialog = app.dialogs.calculator.as_mut().unwrap();
        dialog.index2 = 1;
        dialog.float_result = false;
        dialog.create_window = false;
        app.resolve_image_calculator_dialog(true).unwrap();
        app.resolve_stack_process(process).unwrap();
        assert_eq!(app.open_window_count(), 3);
        assert!(
            app.dialogs.calculator_last.float_result && app.dialogs.calculator_last.create_window
        );
        app.import_recording();
        replay.macro_editor.source = app.macro_editor.source;
        replay.run_macro().unwrap();
        wait(&mut replay);
        assert_eq!(
            replay.open_window_count(),
            3,
            "{}",
            replay.macro_editor.status
        );
        assert!(replay.session.macro_recorder.is_empty());
        let actual = app.session.active_doc().unwrap();
        let java = replay.session.active_doc().unwrap();
        assert_eq!(actual.slices, java.slices);
        assert_eq!(actual.density, java.density);
        assert!(matches!(actual.plane(), PixelPlane::Gray32(_)));
        for (id, original) in originals {
            for session in [&app.session, &replay.session] {
                assert_eq!(session.get_image(id).unwrap().slices, original);
                assert!(!session.is_dirty(id));
            }
        }
    }
}
