use egui::{Context, Event, Key, Modifiers, RawInput};
use ij_app::{action::AppAction, app::ImageJApp};

#[test]
fn escape_cancels_rotate_without_editing_or_recording() {
    let mut app = ImageJApp::new();
    let ctx = Context::default();
    let id = app.open_ramp_8bit("source", 8, 4).unwrap();
    let before = app.session.get_image(id).unwrap().clone();
    let recorded = app.session.macro_recorder.clone();
    app.perform(AppAction::Rotate, &ctx);
    let _ = ctx.run(RawInput::default(), |ctx| app.render_dialogs(ctx));
    assert!(app.dialogs.rotate.is_some());
    // GenericDialog.keyPressed handles Escape as cancellation (Rotator.java:160).
    let input = RawInput {
        events: vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.render_dialogs(ctx));
    assert!(app.dialogs.rotate.is_none(), "Escape left Rotate open");
    assert_eq!(app.active_image_id(), Some(id));
    assert_eq!(app.session.get_image(id).unwrap(), &before);
    assert_eq!(app.session.macro_recorder, recorded);
}
