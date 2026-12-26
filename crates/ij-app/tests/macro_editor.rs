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
