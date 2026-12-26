use ij_app::{
    action::{MenuKind, MENU_TREE},
    ImageJApp,
};
use ij_core::{ImageDocument, PixelPlane};
#[test]
fn maxima_dialog_modes_cancel_and_record() {
    let mut app = ImageJApp::new();
    let doc = ImageDocument::new("F", 5, 1, PixelPlane::Gray8(vec![0, 9, 0, 9, 0])).unwrap();
    let id = app.session.insert_doc(doc.clone());
    let MenuKind::Submenu(items) = MENU_TREE
        .iter()
        .find(|n| n.label == "Process")
        .unwrap()
        .kind
    else {
        panic!()
    };
    let MenuKind::Item(action) = items
        .iter()
        .find(|n| n.label == "Find Maxima...")
        .expect("Find Maxima menu")
        .kind
    else {
        panic!()
    };
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.perform(action, ctx));
    assert_eq!(app.session.get_image(id).unwrap(), &doc);
    use ij_session::MaximaOutput::*;
    let d = app.dialogs.maxima.as_mut().unwrap();
    assert_eq!(d.output, PointSelection);
    assert_eq!(d.options, ij_session::MaximaOptions::default());
    assert!(!d.preview);
    d.options.prominence = 0.;
    d.output = Segmented;
    d.preview = true;
    let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
    assert!(matches!(
        app.session.get_image(id).unwrap().roi,
        Some(ij_core::Roi::Point(_))
    ));
    assert!(app.session.macro_recorder.is_empty());
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = ctx.run(input, |ctx| app.render_dialogs(ctx));
    assert!(app.dialogs.maxima.is_none());
    assert_eq!(app.session.get_image(id).unwrap(), &doc);
    assert_eq!(app.session.macro_recorder, [r#"run("Find Maxima...");"#]);
    for (mode, label) in [
        (List, "List"),
        (Count, "Count"),
        (PointSelection, "[Point Selection]"),
        (SinglePoints, "[Single Points]"),
        (WithinTolerance, "[Maxima Within Tolerance]"),
        (Segmented, "[Segmented Particles]"),
    ] {
        app.session.set_active_image(id).unwrap();
        app.perform(action, &ctx);
        let d = app.dialogs.maxima.as_mut().unwrap();
        if mode == List {
            assert_eq!(d.output, PointSelection);
            assert_eq!(d.options.prominence, 10.)
        } else {
            assert_eq!(d.options.prominence, 0.)
        }
        d.options.prominence = 0.;
        d.output = mode;
        app.show_results_window = false;
        let n = app.session.macro_recorder.len();
        app.resolve_maxima_dialog(true);
        assert_eq!(app.session.macro_recorder.len(), n + 1);
        assert_eq!(
            app.session.macro_recorder.last().unwrap(),
            &format!(r#"run("Find Maxima...", "prominence=0 output={label}");"#)
        );
        assert_eq!(app.show_results_window, matches!(mode, List | Count));
        if mode == PointSelection {
            assert!(matches!(
                app.session.active_doc().unwrap().roi,
                Some(ij_core::Roi::Point(_))
            ))
        }
        if matches!(mode, SinglePoints | WithinTolerance | Segmented) {
            let result = app.session.active_image_id().unwrap();
            assert_ne!(result, id);
            assert!(app.image_views.contains_key(&result));
            assert!(app.session.active_doc().unwrap().current_lut_is_inverted());
        }
    }
}
