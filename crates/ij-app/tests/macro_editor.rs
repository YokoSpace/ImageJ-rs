use ij_app::ImageJApp;
use ij_core::PixelPlane;
use std::time::{Duration, Instant};

fn finish(app: &mut ImageJApp) {
    let start = Instant::now();
    while app.macro_editor.running() {
        app.poll_macro();
        assert!(start.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn utf8_save_failure_and_unsaved_quit() {
    let mut app = ImageJApp::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("記録.ijm");
    app.macro_editor.open = true;
    app.macro_editor.source = "print(\"日本語\");".into();
    app.macro_editor.save(&path).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "print(\"日本語\");\n"
    );
    app.macro_editor.source.clear();
    app.macro_editor.load(&path).unwrap();
    app.macro_editor.source.push_str("// edit");
    assert!(app.macro_editor.save(dir.path()).is_err());
    assert!(app.macro_editor.dirty());
    assert!(!app.request_quit());
    assert!(app.macro_editor.confirm_close);
    assert!(!app.quit_app);
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.update_ui(ctx));
    assert!(app.macro_editor.open);
}

#[test]
fn replay_isolated_from_edits_and_focus_recording() {
    let mut app = ImageJApp::new();
    let a = app.open_ramp_8bit("a", 2, 2).unwrap();
    let b = app.open_ramp_8bit("b", 2, 2).unwrap();
    app.session.macro_recorder.clear();
    app.macro_editor.record_focus = true;
    app.set_active_window(a).unwrap();
    app.set_active_window(a).unwrap();
    assert_eq!(app.session.macro_recorder, [r#"selectImage("a");"#]);
    app.session
        .macro_recorder
        .push(r#"setPixel(0,0,77); selectImage("b"); print("ok");"#.into());
    app.import_recording();
    app.run_macro().unwrap();
    app.macro_editor.source = "exit();".into();
    finish(&mut app);
    assert_eq!(
        app.macro_editor.log.trim(),
        "ok",
        "{}",
        app.macro_editor.status
    );
    assert_eq!(app.macro_editor.source, "exit();");
    assert_eq!(app.active_image_id(), Some(b));
    assert_eq!(app.session.macro_recorder.len(), 2);
    assert!(matches!(app.session.get_image(a).unwrap().plane(),PixelPlane::Gray8(p) if p[0]==77));
    app.macro_editor.source = "run(\"Invert\"); wait(30000);".into();
    app.run_macro().unwrap();
    app.macro_editor.cancel();
    finish(&mut app);
    assert!(app.macro_editor.status.contains("ancel"));
    app.macro_editor.source = "run(\"Invert\");".into();
    app.run_macro().unwrap();
    app.session.get_image_mut(b).unwrap().title = "changed".into();
    finish(&mut app);
    assert!(app.macro_editor.status.contains("discarded"));
    assert_eq!(app.session.get_image(b).unwrap().title, "changed");
}

#[test]
fn projection_records_new_focus_once_and_replays() {
    let doc = ij_core::ImageDocument::new_stack(
        "zinput.tif",
        96,
        64,
        [40, 80, 120]
            .map(|v| PixelPlane::Gray8(vec![v; 96 * 64]))
            .to_vec(),
    )
    .unwrap();
    let mut app = ImageJApp::new();
    app.session.insert_doc(doc.clone());
    app.macro_editor.record_focus = true;
    app.open_zproject_dialog();
    app.dialogs.zproject.start = "2".into();
    app.dialogs.zproject.method_index = 1;
    let id = app
        .apply_zproject_dialog(&egui::Context::default())
        .unwrap()
        .unwrap();
    app.set_active_window(id).unwrap();
    assert_eq!(app.session.macro_recorder.len(), 2);
    assert_eq!(
        app.session.macro_recorder[1],
        r#"selectImage("MAX_zinput.tif");"#
    );
    let mut replay = ImageJApp::new();
    replay.session.insert_doc(doc);
    replay.macro_editor.source = app.session.macro_recorder.join("\n");
    replay.macro_editor.record_focus = true;
    replay.run_macro().unwrap();
    finish(&mut replay);
    assert_eq!(
        replay.session.active_doc().unwrap().title,
        "MAX_zinput.tif",
        "{}",
        replay.macro_editor.status
    );
    assert_eq!(
        replay.session.active_doc().unwrap().plane(),
        &PixelPlane::Gray8(vec![120; 96 * 64])
    );
    assert!(replay.session.macro_recorder.is_empty());
}

#[test]
fn read_only_macro_keeps_nan_pixels_and_undo_history() {
    let mut app = ImageJApp::new();
    let original = vec![0.0, 1.5, f32::from_bits(0x7fc0_1234), 12.];
    let doc =
        ij_core::ImageDocument::new("float", 2, 2, PixelPlane::Gray32(original.clone())).unwrap();
    let id = app.session.insert_doc(doc);
    app.session.dispatch(ij_session::Command::Invert).unwrap();
    app.session.set_dirty(id, false);
    let revision = app.session.image_revision(id);
    app.macro_editor.source = "print(getTitle());".into();
    app.run_macro().unwrap();
    finish(&mut app);
    assert_eq!(
        app.macro_editor.log.trim(),
        "float",
        "{}",
        app.macro_editor.status
    );
    assert!(!app.session.is_dirty(id));
    assert_eq!(app.session.image_revision(id), revision);
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    let PixelPlane::Gray32(after) = app.session.get_image(id).unwrap().plane() else {
        panic!("unexpected type");
    };
    assert!(
        after
            .iter()
            .map(|v| v.to_bits())
            .eq(original.into_iter().map(f32::to_bits))
    );
}

fn execute_macro(app: &mut ImageJApp, source: &str) {
    app.macro_editor.source = source.into();
    app.run_macro().unwrap();
    finish(app);
    assert!(
        app.macro_editor.status.starts_with("Finished"),
        "{}",
        app.macro_editor.status
    );
}

#[test]
fn editor_stack_positions() {
    let mut app = ImageJApp::new();
    let mut stack = ij_core::ImageDocument::new_stack(
        "stack",
        8,
        8,
        [10, 85, 153].map(|v| PixelPlane::Gray8(vec![v; 64])).into(),
    )
    .unwrap();
    stack.set_slice(3).unwrap();
    let id = app.session.insert_doc(stack.clone());
    execute_macro(
        &mut app,
        "print(getSliceNumber(),getPixel(0,0)); setPixel(0,0,77); setSlice(2); print(getSliceNumber());",
    );
    assert_eq!(app.macro_editor.log.trim(), "3 153\n2");
    let doc = app.session.get_image(id).unwrap();
    assert_eq!(doc.current_slice, 2);
    let PixelPlane::Gray8(p) = &mut stack.slices[2] else {
        unreachable!()
    };
    p[0] = 77;
    assert_eq!(doc.slices, stack.slices);
    let before = doc.clone();
    let mut hyper = ij_core::ImageDocument::new_stack(
        "hyper",
        8,
        8,
        (1..=8).map(|v| PixelPlane::Gray8(vec![v; 64])).collect(),
    )
    .unwrap();
    hyper.set_dimensions(2, 2, 2).unwrap();
    hyper.set_position(2, 1, 2);
    let second = app.session.insert_doc(hyper.clone());
    app.macro_editor.source = "setSlice(1); setPixel(0,0,99); exit();".into();
    app.run_macro().unwrap();
    finish(&mut app);
    assert_eq!(app.session.get_image(second), Some(&hyper));
    assert_eq!(app.session.get_image(id), Some(&before));
    // ImagePlus.java:1850-1874 orders channels before slices and frames.
    execute_macro(
        &mut app,
        r#"print(getSliceNumber()); Stack.setPosition(1,2,2); selectImage("stack"); print(getSliceNumber());"#,
    );
    assert_eq!(app.macro_editor.log.trim(), "6\n2");
    assert_eq!(app.active_image_id(), Some(id));
    assert_eq!(app.session.get_image(id), Some(&before));
    let result = app.session.get_image(second).unwrap();
    assert_eq!(result.position, [1, 2, 2]);
    assert_eq!(result.current_slice, 7);
    assert_eq!(result.slices, hyper.slices);
}

#[test]
fn editor_threshold_and_undo() {
    let mut app = ImageJApp::new();
    execute_macro(
        &mut app,
        r#"newImage("a","8-bit black",8,8,1); setThreshold(2,140);"#,
    );
    let id = app.active_image_id().unwrap();
    let levels = ij_core::ThresholdLevels {
        lower: 2.,
        upper: 140.,
    };
    assert_eq!(app.session.get_image(id).unwrap().threshold, Some(levels));
    let doc = app.session.get_image_mut(id).unwrap();
    doc.invert();
    doc.set_threshold(levels);
    let before = doc.clone();
    app.session.set_dirty(id, false);
    execute_macro(&mut app, "getThreshold(a,b); print(a,b);");
    assert_eq!(app.macro_editor.log.trim(), "2 140");
    let other = app.open_ramp_8bit("b", 8, 8).unwrap();
    execute_macro(&mut app, "setThreshold(3,120);");
    assert_eq!(app.session.get_image(id), Some(&before));
    assert!(!app.session.is_dirty(id));
    assert!(app.session.get_image(id).unwrap().clone().undo());
    assert_eq!(
        app.session
            .get_image(other)
            .unwrap()
            .threshold
            .unwrap()
            .lower,
        3.
    );
    app.set_active_window(id).unwrap();
    app.macro_editor.source = "resetThreshold(); wait(30000);".into();
    app.run_macro().unwrap();
    app.macro_editor.cancel();
    finish(&mut app);
    assert_eq!(app.session.get_image(id), Some(&before));
    execute_macro(&mut app, "resetThreshold();");
    assert_eq!(app.session.get_image(id).unwrap().threshold, None);
    assert!(app.session.get_image(id).unwrap().clone().undo());
    execute_macro(&mut app, "setPixel(0,0,42);");
    assert!(!app.session.get_image(id).unwrap().clone().undo());
    assert!(app.session.is_dirty(id));
}

#[test]
fn macro_observation_preserves_calibrated_type_conversion_undo() {
    let mut app = ImageJApp::new();
    let mut original = ij_core::ImageDocument::new(
        "signed",
        2,
        2,
        PixelPlane::Gray16(vec![0, 32767, 32768, 65535]),
    )
    .unwrap();
    original.density = Some(ij_core::DensityCalibration::signed16());
    let id = app.session.insert_doc(original.clone());
    app.session
        .dispatch(ij_session::Command::ConvertTo32Bit)
        .unwrap();
    let revision = app.session.image_revision(id);
    execute_macro(&mut app, "print(getTitle());");
    assert_eq!(app.macro_editor.log.trim(), "signed");
    assert_eq!(app.session.image_revision(id), revision);
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    let restored = app.session.get_image(id).unwrap();
    assert_eq!(restored.slices, original.slices);
    assert_eq!(restored.density, original.density);
}

#[test]
fn undo_discards_used_or_invalid_calibration_snapshots() {
    use ij_core::{DensityCalibration, ImageDocument, PixelPlane};
    let mut doc = ImageDocument::new("signed", 2, 1, PixelPlane::Gray16(vec![3, 40000])).unwrap();
    doc.density = Some(DensityCalibration::signed16());
    let original = doc.clone();
    doc.invert();
    assert!(doc.undo());
    assert_eq!(doc, original);
    doc.save_snapshot();
    doc.snapshot = Some(Vec::new());
    assert!(!doc.undo());
    assert_eq!(doc, original);
    doc.save_snapshot();
    doc.snapshot = Some(vec![PixelPlane::Gray16(vec![12])]);
    assert!(!doc.undo());
    assert_eq!(doc, original);
}
