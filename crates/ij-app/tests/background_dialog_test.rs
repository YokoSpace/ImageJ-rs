use ij_app::{
    action::{MenuKind, MENU_TREE},
    ImageJApp,
};
use ij_core::{ImageDocument, PixelPlane};
#[test]
fn background_dialog_preview_cancel_stack_and_record() {
    let mut app = ImageJApp::new();
    let doc = ImageDocument::new("F", 10, 10, PixelPlane::Gray8((0..100).collect())).unwrap();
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
        .find(|n| n.label == "Subtract Background...")
        .expect("Subtract Background menu")
        .kind
    else {
        panic!()
    };
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.perform(action, ctx));
    assert_eq!(app.session.get_image(id).unwrap(), &doc);
    use ij_app::stack_process::StackProcessChoice;
    let d = app.dialogs.background.as_mut().unwrap();
    assert_eq!(
        d.options,
        ij_core::BackgroundOptions {
            light: true,
            ..Default::default()
        }
    );
    assert!(!d.preview);
    d.preview = true;
    d.options.radius = 3.5;
    d.options.create = true;
    let _ = ctx.run(Default::default(), |ctx| app.render_dialogs(ctx));
    assert_eq!(app.session.get_image(id).unwrap(), &doc);
    assert!(!app.session.is_dirty(id));
    assert!(app.session.macro_recorder.is_empty());
    app.resolve_background_dialog(false);
    assert_eq!(app.session.get_image(id).unwrap(), &doc);
    assert_eq!(
        app.session.macro_recorder,
        [r#"run("Subtract Background...");"#]
    );
    app.perform(action, &ctx);
    let d = app.dialogs.background.as_mut().unwrap();
    assert_eq!(d.options.radius, 50.);
    assert!(!d.options.create);
    d.options.radius = 0.0001;
    app.resolve_background_dialog(true);
    assert!(app.dialogs.background.is_some());
    let d = app.dialogs.background.as_mut().unwrap();
    d.options.radius = 2.;
    d.options.light = false;
    app.resolve_background_dialog(true);
    assert_ne!(app.session.active_doc().unwrap().plane(), doc.plane());
    assert_eq!(
        app.session.macro_recorder[1],
        r#"run("Subtract Background...", "rolling=2");"#
    );
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    assert_eq!(app.session.active_doc().unwrap().plane(), doc.plane());
    let rgb = PixelPlane::ColorRgb((0..100).map(|i| 0xff000000 + i * 0x020101).collect());
    let stack = ImageDocument::new_stack("RGB", 10, 10, vec![rgb.clone(), rgb]).unwrap();
    for (choice, flag) in [
        (StackProcessChoice::Cancel, ""),
        (StackProcessChoice::Current, "slice"),
        (StackProcessChoice::All, "stack"),
    ] {
        let id = app.session.insert_doc(stack.clone());
        app.perform(action, &ctx);
        let d = app.dialogs.background.as_mut().unwrap();
        assert_eq!(d.options.radius, 2.);
        assert!(!d.options.light);
        d.options.separate = true;
        d.options.create = true;
        d.options.sliding = true;
        d.options.disable_smoothing = true;
        let mut expected = stack.clone();
        expected
            .subtract_background(d.options, flag == "stack")
            .unwrap();
        let n = app.session.macro_recorder.len();
        app.resolve_background_dialog(true);
        assert_eq!(app.pending_stack_process.as_ref().unwrap().image_id, id);
        assert_eq!(app.session.active_doc().unwrap(), &stack);
        app.resolve_stack_process(choice).unwrap();
        if flag.is_empty() {
            assert_eq!(app.session.active_doc().unwrap(), &stack);
            assert_eq!(app.session.macro_recorder.len(), n);
        } else {
            assert_eq!(app.session.active_doc().unwrap().slices, expected.slices);
            assert_eq!(app.session.macro_recorder.len(), n + 1);
            assert_eq!(
                app.session.macro_recorder[n],
                format!(
                    r#"run("Subtract Background...", "rolling=2 separate create sliding disable {flag}");"#
                )
            );
        }
    }
}
