use ij_app::action::{AppAction, MENU_TREE, MenuKind};
use ij_app::app::ImageJApp;

fn menu_contains(nodes: &[ij_app::action::MenuNode], path: &[&str]) -> bool {
    let Some((head, tail)) = path.split_first() else {
        return true;
    };
    nodes.iter().any(|node| {
        node.label == *head
            && if tail.is_empty() {
                true
            } else if let MenuKind::Submenu(children) = node.kind {
                menu_contains(children, tail)
            } else {
                false
            }
    })
}

#[test]
fn rotate_and_size_menu_dialog_apply_cancel() {
    assert!(menu_contains(
        MENU_TREE,
        &["Image", "Transform", "Rotate... "]
    ));
    assert!(menu_contains(MENU_TREE, &["Image", "Adjust", "Size..."]));
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    app.open_ramp_8bit("t", 4, 4).unwrap();
    app.perform(AppAction::Rotate, &ctx);
    assert!(app.dialogs.rotate.is_some());
    assert_eq!(app.dialogs.rotate.as_ref().unwrap().options.angle, 15.0);
    app.cancel_rotate_dialog();
    assert_eq!(app.session.active_doc().unwrap().width, 4);
    app.perform(AppAction::Size, &ctx);
    assert!(app.dialogs.size.is_some());
    assert_eq!(app.dialogs.size.as_ref().unwrap().width, 2);
    app.dialogs.size.as_mut().unwrap().width = 3;
    app.dialogs.size.as_mut().unwrap().height = 2;
    app.dialogs.size.as_mut().unwrap().constrain = false;
    app.dialogs.size.as_mut().unwrap().average_when_downsizing = false;
    app.apply_size_dialog().unwrap();
    assert_eq!(
        (
            app.session.active_doc().unwrap().width,
            app.session.active_doc().unwrap().height
        ),
        (3, 2)
    );
    assert!(
        app.session
            .macro_recorder
            .last()
            .unwrap()
            .contains("Size...")
    );
}

#[test]
fn rotate_dialog_records_macro_and_size_cancel_preserves_image() {
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    app.open_ramp_8bit("t", 4, 4).unwrap();
    app.perform(AppAction::Rotate, &ctx);
    let dialog = app.dialogs.rotate.as_mut().unwrap();
    dialog.options.angle = 30.0;
    dialog.options.grid_lines = 0;
    app.apply_rotate_dialog().unwrap();
    assert!(
        app.session
            .macro_recorder
            .last()
            .unwrap()
            .contains("angle=30")
    );
    let before = app.session.active_doc().unwrap().slices.clone();
    app.perform(AppAction::Size, &ctx);
    app.cancel_size_dialog();
    assert_eq!(app.session.active_doc().unwrap().slices, before);
}

#[test]
fn hyperstack_size_fields_cancel_and_replace() {
    use ij_core::{ImageDocument, PixelPlane};
    let ctx = egui::Context::default();
    let mut app = ImageJApp::new();
    let source = ImageDocument::new_hyperstack(
        "hs",
        3,
        2,
        (0..12).map(|v| PixelPlane::Gray8(vec![v; 6])).collect(),
        2,
        3,
        2,
    )
    .unwrap();
    let id = app.session.insert_doc(source.clone());
    app.perform(AppAction::Size, &ctx);
    assert_eq!(app.dialogs.size.as_ref().unwrap().depth, Some(3));
    assert_eq!(app.dialogs.size.as_ref().unwrap().time, Some(2));
    app.cancel_size_dialog();
    assert_eq!(app.session.get_image(id).unwrap(), &source);
    assert!(app.session.macro_recorder.is_empty());
    app.perform(AppAction::Size, &ctx);
    app.dialogs.size.as_mut().unwrap().depth = Some(u32::MAX);
    app.dialogs.size.as_mut().unwrap().width = 2;
    assert!(app.apply_size_dialog().is_err());
    assert_eq!(app.session.get_image(id).unwrap(), &source);
    assert!(app.session.macro_recorder.is_empty());
    let dialog = app.dialogs.size.as_mut().unwrap();
    dialog.width = 3;
    dialog.depth = Some(1);
    dialog.time = Some(3);
    app.apply_size_dialog().unwrap();
    assert!(app.session.get_image(id).is_none());
    assert_eq!(
        app.session.active_doc().unwrap().get_dimensions(),
        [3, 2, 2, 1, 3]
    );
    assert_eq!(
        app.session.macro_recorder.last().unwrap(),
        r#"run("Size...", "width=3 height=2 depth=1 time=3 constrain average interpolation=Bilinear");"#
    );
    let resized = app.active_image_id().unwrap();
    assert!(app.image_views.contains_key(&resized));
    assert!(!app.image_views.contains_key(&id));
    app.perform(AppAction::Size, &ctx);
    let dialog = app.dialogs.size.as_ref().unwrap();
    assert_eq!(dialog.depth, None);
    assert_eq!(dialog.time, Some(3));
    app.cancel_size_dialog();
    app.perform(AppAction::Size, &ctx);
    app.dialogs.size.as_mut().unwrap().time = Some(1);
    app.apply_size_dialog().unwrap();
    assert_eq!(
        app.session.active_doc().unwrap().get_dimensions(),
        [3, 2, 2, 1, 1]
    );
    assert_eq!(
        app.session.macro_recorder.last().unwrap(),
        r#"run("Size...", "width=3 height=2 time=1 constrain average interpolation=Bilinear");"#
    );
}
