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
