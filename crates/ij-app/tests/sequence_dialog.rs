use ij_app::{ImageJApp, action::AppAction};
#[test]
fn sequence_dialog_import_save_and_cancel() {
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    assert!(app.action_enabled(AppAction::SaveSequence).is_err());
    app.perform(AppAction::ImportSequence, &ctx);
    let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
    assert!(app.sequence.is_some());
    app.cancel_sequence();
    assert!(app.session.image_ids().is_empty());
    app.open_ramp_8bit("abc.tif", 2, 2).unwrap();
    assert!(app.action_enabled(AppAction::SaveSequence).is_err());
    app.session
        .active_doc_mut()
        .unwrap()
        .add_slice(false)
        .unwrap();
    app.perform(AppAction::SaveSequence, &ctx);
    let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
    assert_eq!(app.sequence.as_ref().unwrap().name, "abc");
    app.cancel_sequence();
    assert_eq!(app.session.active_doc().unwrap().slices.len(), 2);
}

#[test]
fn sequence_dialog_roundtrip_and_late_conflict() {
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("one.tif");
    let second = dir.path().join("two.tif");
    std::fs::write(&second, b"keep").unwrap();
    let mut doc = ij_core::ImageDocument::new_stack(
        "source.tif",
        2,
        2,
        vec![
            ij_core::PixelPlane::Gray8(vec![1; 4]),
            ij_core::PixelPlane::Gray8(vec![2; 4]),
        ],
    )
    .unwrap();
    doc.slice_labels = vec![Some("one.png".into()), Some("two.png".into())];
    app.session.insert_doc(doc);
    let finish = |app: &mut ImageJApp| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.sequence_running() {
            assert!(std::time::Instant::now() < deadline);
            let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.dialogs.last_error, None);
    };
    for cancel in [true, false] {
        app.perform(AppAction::SaveSequence, &ctx);
        let dialog = app.sequence.as_mut().unwrap();
        dialog.directory = dir.path().display().to_string();
        dialog.labels = true;
        app.submit_sequence();
        assert!(app.sequence.is_some());
        assert!(!app.sequence_running());
        if cancel {
            app.cancel_sequence();
            assert!(!first.exists());
            assert_eq!(std::fs::read(&second).unwrap(), b"keep");
        } else {
            app.submit_sequence();
            finish(&mut app);
        }
    }
    app.perform(AppAction::ImportSequence, &ctx);
    app.sequence.as_mut().unwrap().directory = dir.path().display().to_string();
    app.submit_sequence();
    finish(&mut app);
    assert_eq!(app.session.image_ids().len(), 2);
    let imported = app.session.active_doc().unwrap();
    assert_eq!(imported.slices[1], ij_core::PixelPlane::Gray8(vec![2; 4]));
    assert_eq!(
        imported.slice_labels,
        [Some("one.png".into()), Some("two.png".into())]
    );
}
