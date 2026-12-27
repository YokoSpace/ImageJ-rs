use ij_app::{
    action::{MenuKind, MENU_TREE},
    ImageJApp,
};
use ij_core::{ImageDocument, PixelPlane};

#[test]
fn enhance_dialog_defaults_cancel_and_record() {
    let mut app = ImageJApp::new();
    let source = ImageDocument::new("a", 4, 1, PixelPlane::Gray8(vec![10, 20, 30, 50])).unwrap();
    let id = app.session.insert_doc(source.clone());
    let MenuKind::Submenu(process) = MENU_TREE
        .iter()
        .find(|n| n.label == "Process")
        .unwrap()
        .kind
    else {
        panic!()
    };
    let MenuKind::Item(action) = process
        .iter()
        .find(|n| n.label == "Enhance Contrast...")
        .expect("Process > Enhance Contrast...")
        .kind
    else {
        panic!()
    };
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.perform(action, ctx));
    assert_eq!(app.session.get_image(id).unwrap(), &source);
    let defaults = app.dialogs.enhance.unwrap().1;
    assert_eq!(defaults.saturated, 0.35);
    assert!(
        !defaults.normalize
            && !defaults.update
            && !defaults.process_all
            && !defaults.use_stack_histogram
    );
    app.dialogs.enhance.as_mut().unwrap().1.normalize = true;
    app.resolve_enhance_dialog(false);
    assert_eq!(app.session.get_image(id).unwrap(), &source);
    assert_eq!(
        app.session.macro_recorder,
        [r#"run("Enhance Contrast...");"#]
    );
    app.perform(action, &ctx);
    assert_eq!(app.dialogs.enhance.unwrap().1, defaults);
    let options = &mut app.dialogs.enhance.as_mut().unwrap().1;
    options.normalize = true;
    options.saturated = 5.25;
    app.resolve_enhance_dialog(true);
    assert_eq!(
        app.session.get_image(id).unwrap().plane(),
        &PixelPlane::Gray8(vec![0, 63, 127, 255])
    );
    assert!(!app.session.is_dirty(id));
    assert_eq!(app.session.macro_recorder.len(), 2);
    assert_eq!(
        app.session.macro_recorder[1],
        r#"run("Enhance Contrast...", "saturated=5.25 normalize");"#
    );
    app.perform(action, &ctx);
    let next = app.dialogs.enhance.unwrap().1;
    assert_eq!(next.saturated, 5.25);
    assert!(!next.normalize);
    app.resolve_enhance_dialog(false);
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    assert_eq!(app.session.get_image(id).unwrap().slices, source.slices);
}

#[test]
fn equalize_dialog_cancel_defaults_and_undo() {
    use ij_app::action::AppAction;
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    let source = ImageDocument::new(
        "a",
        8,
        1,
        PixelPlane::Gray8(vec![0, 10, 10, 20, 30, 40, 50, 255]),
    )
    .unwrap();
    let id = app.session.insert_doc(source.clone());
    app.perform(AppAction::EnhanceContrast, &ctx);
    let options = &mut app.dialogs.enhance.as_mut().unwrap().1;
    assert!(!options.equalize);
    options.equalize = true;
    app.resolve_enhance_dialog(false);
    assert_eq!(app.session.get_image(id).unwrap(), &source);
    app.perform(AppAction::EnhanceContrast, &ctx);
    let options = &mut app.dialogs.enhance.as_mut().unwrap().1;
    assert!(!options.equalize);
    options.equalize = true;
    let mut input = egui::RawInput {
        modifiers: egui::Modifiers::ALT,
        ..Default::default()
    };
    input.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::ALT,
    });
    let _ = ctx.run(input, |ctx| app.render_dialogs(ctx));
    assert!(app.dialogs.enhance.is_none());
    assert_eq!(
        app.session.macro_recorder,
        [
            r#"run("Enhance Contrast...");"#,
            r#"run("Enhance Contrast...", "saturated=0.35 equalize");"#
        ]
    );
    // ContrastEnhancer.java 309-329, classic weights for counts 1,2,...,1.
    assert_eq!(
        app.session.get_image(id).unwrap().plane(),
        &PixelPlane::Gray8(vec![0, 55, 55, 109, 146, 182, 219, 255])
    );
    assert!(!app.session.is_dirty(id));
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    assert_eq!(app.session.get_image(id).unwrap().slices, source.slices);
    app.perform(AppAction::EnhanceContrast, &ctx);
    let next = app.dialogs.enhance.unwrap().1;
    assert!(next.equalize);
    assert!(!next.classic);
    app.resolve_enhance_dialog(false);
    let float = ImageDocument::new("float", 2, 1, PixelPlane::Gray32(vec![-1., 3.])).unwrap();
    let float_id = app.session.insert_doc(float.clone());
    app.perform(AppAction::EnhanceContrast, &ctx);
    app.resolve_enhance_dialog(true);
    assert_eq!(
        app.dialogs.last_error.as_deref(),
        Some("Equalization of 32-bit images not supported.")
    );
    assert_eq!(
        app.session.get_image(float_id).unwrap().slices,
        float.slices
    );
}

#[test]
fn enhanced_pixels_require_save_confirmation() {
    use ij_app::action::AppAction;
    use ij_session::Command;

    for depth in [1, 2] {
        for (normalize, equalize) in [(true, false), (false, true), (false, false)] {
            let mut app = ImageJApp::new();
            let plane = PixelPlane::Gray8((10..18).collect());
            let source = ImageDocument::new_stack("a", 4, 2, vec![plane; depth]).unwrap();
            let id = app.session.insert_doc(source.clone());
            app.perform(AppAction::EnhanceContrast, &egui::Context::default());
            let options = &mut app.dialogs.enhance.as_mut().unwrap().1;
            options.saturated = 0.;
            options.normalize = normalize;
            options.equalize = equalize;
            options.process_all = depth > 1 && (normalize || equalize);
            app.resolve_enhance_dialog(true);
            assert!(!app.session.is_dirty(id));
            if !normalize && !equalize {
                assert!(app.request_close_window(id));
                continue;
            }
            assert_ne!(app.session.get_image(id).unwrap().slices, source.slices);
            assert!(!app.request_close_window(id));
            assert!(app.close_prompt_active());
            app.confirm_pending_close_cancel();
            assert!(!app.request_close_all());
            app.confirm_pending_close_cancel();
            assert!(!app.request_quit());
            app.confirm_pending_close_cancel();
            app.session.dispatch(Command::Undo).unwrap();
            if depth == 1 {
                assert_eq!(app.session.get_image(id).unwrap().slices, source.slices);
                assert!(app.request_close_window(id));
            } else {
                assert!(!app.request_close_window(id));
            }
        }
    }
}

#[test]
fn contrast_preserves_prior_edits_and_tracks_successful_saves() {
    use ij_core::enhance::EnhanceOptions;
    use ij_session::Command;
    let dir = tempfile::tempdir().unwrap();
    for dirty in [false, true] {
        let mut app = ImageJApp::new();
        let source =
            ImageDocument::new("a", 4, 1, PixelPlane::Gray8(vec![10, 20, 30, 50])).unwrap();
        let id = app.session.insert_doc(source);
        app.set_dirty(id, dirty);
        let enhance = || Command::EnhanceContrast {
            options: EnhanceOptions {
                normalize: true,
                saturated: 0.,
                ..Default::default()
            },
        };
        app.session.dispatch(enhance()).unwrap();
        assert_eq!(app.session.is_dirty(id), dirty);
        assert!(app.any_dirty());
        if dirty {
            app.session.dispatch(Command::Undo).unwrap();
            assert!(app.session.is_dirty(id));
            assert!(!app.request_close_window(id));
            continue;
        }
        assert!(app
            .session
            .save_image(id, &dir.path().join("missing/a.tif"))
            .is_err());
        assert!(app.any_dirty());
        app.session
            .save_image(id, &dir.path().join("a.tif"))
            .unwrap();
        assert!(!app.any_dirty());
        app.session.dispatch(Command::Undo).unwrap();
        assert!(!app.request_close_window(id));
    }
}

#[test]
fn identity_normalization_needs_no_save() {
    let mut app = ImageJApp::new();
    let source = ImageDocument::new("a", 2, 1, PixelPlane::Gray8(vec![0, 255])).unwrap();
    let id = app.session.insert_doc(source);
    app.session
        .dispatch(ij_session::Command::EnhanceContrast {
            options: ij_core::enhance::EnhanceOptions {
                normalize: true,
                saturated: 0.,
                ..Default::default()
            },
        })
        .unwrap();
    assert!(app.request_close_window(id));
}

#[test]
fn replaced_snapshot_keeps_contrast_edits_protected() {
    use ij_core::enhance::EnhanceOptions;
    use ij_session::Command;
    let mut app = ImageJApp::new();
    let source = ImageDocument::new("a", 4, 1, PixelPlane::Gray8(vec![10, 20, 30, 50])).unwrap();
    let id = app.session.insert_doc(source.clone());
    app.session
        .dispatch(Command::EnhanceContrast {
            options: EnhanceOptions {
                normalize: true,
                saturated: 0.,
                ..Default::default()
            },
        })
        .unwrap();
    let enhanced = app.session.get_image(id).unwrap().slices.clone();
    assert_ne!(enhanced, source.slices);
    // A processor may replace the snapshot independently of the session's command loop.
    app.session.get_image_mut(id).unwrap().invert();
    app.session.dispatch(Command::Undo).unwrap();
    assert_eq!(app.session.get_image(id).unwrap().slices, enhanced);
    assert!(!app.request_close_window(id));
    assert!(app.close_prompt_active());
}

#[test]
fn single_plane_export_does_not_acknowledge_stack_contrast_edits() {
    use ij_core::enhance::EnhanceOptions;
    use ij_session::Command;
    let dir = tempfile::tempdir().unwrap();
    let mut app = ImageJApp::new();
    let plane = PixelPlane::Gray8(vec![10, 20, 30, 50]);
    let source = ImageDocument::new_stack("a", 4, 1, vec![plane; 2]).unwrap();
    let id = app.session.insert_doc(source.clone());
    let tiff = dir.path().join("whole.tif");
    app.session.save_image(id, &tiff).unwrap();
    app.session
        .dispatch(Command::EnhanceContrast {
            options: EnhanceOptions {
                normalize: true,
                saturated: 0.,
                process_all: true,
                ..Default::default()
            },
        })
        .unwrap();
    let enhanced = app.session.get_image(id).unwrap().slices.clone();
    assert_ne!(enhanced, source.slices);
    app.session
        .dispatch(Command::SavePng {
            path: dir.path().join("plane.png"),
        })
        .unwrap();
    assert!(!app.request_close_window(id));
    assert_eq!(app.session.image_path(id), Some(tiff.as_path()));
    assert_eq!(ij_io::load_tiff(&tiff).unwrap().slices, source.slices);
    assert!(
        app.save_pending_close_to_remembered_path()
            .unwrap()
            .unwrap()
    );
    assert_eq!(ij_io::load_tiff(&tiff).unwrap().slices, enhanced);
    assert!(!app.any_dirty());
}
