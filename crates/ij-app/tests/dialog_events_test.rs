use egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, Rect, Shape, ViewportEvent};
use ij_app::{ImageJApp, action::AppAction};
use ij_bridge::JavaOracleBridge;
use ij_core::{ImageDocument, PixelPlane};
use ij_session::CommandOutcome;
use std::{cell::RefCell, path::Path, rc::Rc};

#[derive(Default)]
struct Frame {
    events: Vec<Event>,
    close: bool,
    focus: Option<egui::ViewportId>,
    labels: Vec<(String, Rect)>,
}

struct Desktop {
    app: ImageJApp,
    ctx: Context,
    frame: Rc<RefCell<Frame>>,
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

impl Desktop {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.set_embed_viewports(false);
        let frame = Rc::new(RefCell::new(Frame::default()));
        let pending = frame.clone();
        Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let mut input = RawInput {
                viewport_id: id,
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    viewport.builder.inner_size.unwrap(),
                )),
                events: std::mem::take(&mut pending.borrow_mut().events),
                ..Default::default()
            };
            let info = input.viewports.entry(id).or_default();
            info.focused = Some(pending.borrow().focus == Some(id));
            if pending.borrow().close {
                info.events.push(ViewportEvent::Close);
            }
            let out = ctx.run(input, |ctx| (viewport.viewport_ui_cb)(ctx));
            for shape in out.shapes {
                if let Shape::Text(text) = shape.shape {
                    let rect = text.visual_bounding_rect();
                    if shape.clip_rect.contains(rect.center()) {
                        pending
                            .borrow_mut()
                            .labels
                            .push((text.galley.text().to_owned(), rect));
                    }
                }
            }
        });
        Self {
            app: ImageJApp::new(),
            ctx,
            frame,
        }
    }

    fn draw(&mut self, events: Vec<Event>) {
        let close = self.frame.borrow().close;
        *self.frame.borrow_mut() = Frame {
            events,
            close,
            focus: None,
            ..Default::default()
        };
        let _ = self
            .ctx
            .run(RawInput::default(), |ctx| self.app.render_dialogs(ctx));
        self.frame.borrow_mut().close = false;
    }

    fn focus(&mut self, id: ij_session::ImageId) {
        self.frame.borrow_mut().focus =
            Some(egui::ViewportId::from_hash_of(("ij_image_window", id.0)));
        let _ = self
            .ctx
            .run(RawInput::default(), |ctx| self.app.update_ui(ctx));
        assert_eq!(self.app.active_image_id(), Some(id));
        self.draw(vec![]);
    }

    fn action(&mut self, action: AppAction) {
        self.app.perform(action, &self.ctx);
        self.draw(vec![]);
        self.draw(vec![]);
    }

    fn rect(&self, label: &str) -> Rect {
        let frame = self.frame.borrow();
        frame
            .labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label}: {:?}", frame.labels))
            .1
    }

    fn click_at(&mut self, pos: egui::Pos2) {
        self.draw(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.draw(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.draw(vec![]);
    }

    fn click(&mut self, label: &str) {
        self.click_at(self.rect(label).center());
    }

    fn enter(&mut self, label: &str, value: &str) {
        let row = self.rect(label);
        let field = self
            .frame
            .borrow()
            .labels
            .iter()
            .find(|(_, r)| r.left() > row.right() && (r.center().y - row.center().y).abs() < 4.)
            .unwrap()
            .1;
        self.click_at(field.center());
        self.draw(vec![Event::Text(value.into())]);
        self.draw(vec![key(Key::Enter)]);
        self.draw(vec![]);
    }

    fn raw(&mut self, path: &Path) {
        self.app.open_raw_dialog(path.to_owned());
        self.draw(vec![]);
        self.draw(vec![]);
        self.rect("OK");
    }
}

#[test]
fn raw_fields_match_java_pixels_and_signed_calibration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signed.raw");
    std::fs::write(&path, [1, 0, 128, 255, 255, 3, 0, 0, 255, 127, 15]).unwrap();
    let mut d = Desktop::new();
    d.raw(&path);
    d.click("8-bit");
    d.click("16-bit Signed");
    for (label, value) in [
        ("Width", "2"),
        ("Height", "1"),
        ("Offset to first image (bytes)", "1"),
        ("Number of images", "2"),
        ("Gap between images (bytes)", "1"),
    ] {
        d.enter(label, value);
    }
    d.click("Little-endian byte order");
    d.click("OK");
    assert_eq!(
        d.app.open_window_count(),
        1,
        "{:?}",
        d.app.dialogs.last_error
    );
    let doc = d
        .app
        .session
        .get_image(d.app.active_image_id().unwrap())
        .unwrap();
    assert_eq!((doc.width, doc.height, doc.slices.len()), (2, 1, 2));
    assert!(doc.is_signed16());
    let mut actual = String::new();
    for plane in &doc.slices {
        let PixelPlane::Gray16(pixels) = plane else {
            panic!("expected Gray16")
        };
        for &p in pixels {
            actual.push_str(&format!("{} {}\n", p, doc.density_value(p.into())));
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let oracle = JavaOracleBridge::locate_from_repo_root(root).unwrap();
    let result=oracle.eval_macro(&format!(r#"run("Raw...", "open=[{}] image=[16-bit Signed] width=2 height=1 offset=1 number=2 gap=1 little-endian");
        for (s=1;s<=nSlices;s++) {{ setSlice(s); for (x=0;x<getWidth();x++) {{ p=getPixel(x,0); print(p,calibrate(p)); }} }}"#,path.display())).unwrap();
    assert_eq!(actual.trim(), result.stdout.trim());
}

#[test]
fn raw_dismissal_and_invalid_layout_preserve_existing_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("small.raw");
    std::fs::write(&path, [42]).unwrap();
    for exit in ["Cancel", "Escape", "Close", "OK"] {
        let mut d = Desktop::new();
        let id = d.app.open_ramp_8bit("existing", 8, 4).unwrap();
        let before = d.app.session.get_image(id).unwrap().clone();
        let recorded = d.app.session.macro_recorder.clone();
        d.raw(&path);
        d.enter("Width", if exit == "OK" { "0" } else { "1" });
        d.enter("Height", "1");
        match exit {
            "Escape" => d.draw(vec![key(Key::Escape)]),
            "Close" => {
                d.frame.borrow_mut().close = true;
                d.draw(vec![]);
            }
            _ => d.click(exit),
        }
        d.draw(vec![]);
        if exit == "OK" {
            assert!(
                d.frame
                    .borrow()
                    .labels
                    .iter()
                    .any(|(s, _)| s.contains("invalid or excessive raw image layout"))
            );
        } else {
            assert!(d.frame.borrow().labels.is_empty());
            assert!(d.app.dialogs.last_error.is_none());
        }
        assert_eq!(d.app.open_window_count(), 1);
        assert_eq!(d.app.active_image_id(), Some(id));
        assert_eq!(d.app.session.get_image(id).unwrap(), &before);
        assert_eq!(d.app.session.macro_recorder, recorded);
    }
}

fn hyperstack() -> ImageDocument {
    let planes = (1..=4).map(|v| PixelPlane::Gray8(vec![v; 32])).collect();
    let mut doc = ImageDocument::new_stack("source", 8, 4, planes).unwrap();
    doc.set_dimensions(2, 2, 1).unwrap();
    doc
}

#[test]
fn switching_image_before_ok_rejects_edits_to_either_document() {
    for action in [
        AppAction::Rotate,
        AppAction::Size,
        AppAction::AddSlice,
        AppAction::DeleteSlice,
    ] {
        let mut d = Desktop::new();
        let other = d.app.open_ramp_8bit("other", 6, 3).unwrap();
        let source = d.app.session.insert_doc(hyperstack());
        d.focus(source);
        let original = d.app.session.get_image(source).unwrap().clone();
        let untouched = d.app.session.get_image(other).unwrap().clone();
        d.action(action);
        d.rect("OK");
        d.focus(other);
        let recorded = d.app.session.macro_recorder.clone();
        d.click("OK");
        d.rect("Activate the source image");
        assert_eq!(d.app.active_image_id(), Some(other));
        assert_eq!(d.app.session.get_image(source).unwrap(), &original);
        assert_eq!(d.app.session.get_image(other).unwrap(), &untouched);
        assert_eq!(d.app.session.macro_recorder, recorded);
    }
}

#[test]
fn transform_buttons_commit_only_to_source_and_undo_restores_pixels() {
    for action in [AppAction::Size, AppAction::Rotate] {
        let mut d = Desktop::new();
        let id = d.app.open_ramp_8bit("source", 8, 4).unwrap();
        let original = d.app.session.get_image(id).unwrap().clone();
        let recorded = d.app.session.macro_recorder.clone();
        let (field, value, expected, statement) = if action == AppAction::Size {
            (
                "Width (pixels):",
                "6",
                (6, 3),
                r#"run("Size...", "width=6 height=3 constrain average interpolation=Bilinear");"#,
            )
        } else {
            (
                "Angle:",
                "180",
                (8, 4),
                r#"run("Rotate... ", "angle=180 grid=1 interpolation=Bilinear");"#,
            )
        };
        d.action(action);
        d.enter(field, value);
        d.click("Cancel");
        assert!(d.frame.borrow().labels.is_empty());
        assert_eq!(d.app.session.get_image(id).unwrap(), &original);
        assert_eq!(d.app.session.macro_recorder, recorded);
        d.action(action);
        d.enter(field, value);
        d.click("OK");
        assert_eq!(d.app.active_image_id(), Some(id));
        let changed = d.app.session.get_image(id).unwrap();
        assert_eq!((changed.width, changed.height), expected);
        assert_ne!(changed.slices, original.slices);
        assert_eq!(&d.app.session.macro_recorder[recorded.len()..], [statement]);
        d.action(AppAction::Undo);
        let restored = d.app.session.get_image(id).unwrap();
        assert_eq!((restored.width, restored.height), (8, 4));
        assert_eq!(restored.slices, original.slices);
        assert_eq!(
            d.app.session.macro_recorder.last().unwrap(),
            r#"run("Undo");"#
        );
    }
}

#[test]
fn axis_buttons_change_time_and_preserve_channel_and_slice_order() {
    let mut d = Desktop::new();
    let original = hyperstack();
    let id = d.app.session.insert_doc(original.clone());
    d.focus(id);
    for action in [AppAction::AddSlice, AppAction::DeleteSlice] {
        d.action(action);
        d.click("Cancel");
        assert_eq!(d.app.session.get_image(id).unwrap(), &original);
    }
    // StackEditor.java:80-102, Recorder.java:675-676 record canceled commands without options.
    assert_eq!(
        d.app.session.macro_recorder,
        [r#"run("Add Slice");"#, r#"run("Delete Slice");"#]
    );
    d.action(AppAction::AddSlice);
    d.click("slice");
    d.click("frame");
    d.click("Prepend");
    d.click("OK");
    let added = d.app.session.get_image(id).unwrap();
    assert_eq!(
        (added.n_channels, added.n_slices, added.n_frames),
        (2, 2, 2)
    );
    assert_eq!(&added.slices[4..], original.slices);
    assert_eq!(&added.slices[..4], vec![PixelPlane::Gray8(vec![0; 32]); 4]);
    assert_eq!(d.app.active_image_id(), Some(id));
    assert_eq!(
        d.app.session.macro_recorder.last().unwrap(),
        r#"run("Add Slice", "add=frame prepend");"#
    );
    assert!(matches!(
        d.app.undo_active().unwrap(),
        CommandOutcome::NothingToUndo
    ));
    d.action(AppAction::DeleteSlice);
    d.click("slice");
    d.click("frame");
    d.click("OK");
    let restored = d.app.session.get_image(id).unwrap();
    assert_eq!(
        (restored.n_channels, restored.n_slices, restored.n_frames),
        (2, 2, 1)
    );
    assert_eq!(restored.slices, original.slices);
    assert_eq!(
        d.app.session.macro_recorder.last().unwrap(),
        r#"run("Delete Slice", "delete=frame");"#
    );
    assert!(matches!(
        d.app.undo_active().unwrap(),
        CommandOutcome::NothingToUndo
    ));
}
