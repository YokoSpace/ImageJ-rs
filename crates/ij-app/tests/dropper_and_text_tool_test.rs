use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use ij_app::app::ImageJApp;
use ij_app::tool::Tool;
use ij_session::ImageId;

fn frame(ctx: &Context, app: &mut ImageJApp, image_id: ImageId, events: Vec<Event>) {
    let modifiers = events.iter().find_map(|e| match e { Event::PointerButton { modifiers, .. } => Some(*modifiers), _ => None }).unwrap_or_default();
    let input = RawInput {
        modifiers,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 320.0))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| app.render_image_canvas_content(ui, image_id));
    });
}

fn click(ctx: &Context, app: &mut ImageJApp, image_id: ImageId, x: f32, y: f32) {
    click_mod(ctx, app, image_id, x, y, Modifiers::NONE);
}

fn click_mod(ctx: &Context, app: &mut ImageJApp, image_id: ImageId, x: f32, y: f32, modifiers: Modifiers) {
    frame(ctx, app, image_id, Vec::new());
    let image = ImageJApp::image_canvas_rect(ctx, image_id).unwrap();
    let pos = Pos2::new(image.left() + x + 0.5, image.top() + y + 0.5);
    frame(ctx, app, image_id, vec![Event::PointerMoved(pos)]);
    frame(ctx, app, image_id, vec![Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers,
    }]);
    frame(ctx, app, image_id, vec![Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers,
    }]);
}

fn oracle_line<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("missing oracle line {prefix:?} in:\n{stdout}"))
}

#[test]
fn every_enabled_tool_renders_headlessly() {
    for &tool in Tool::ALL {
        assert!(tool.is_supported(), "{}", tool.name());
        let ctx = Context::default();
        let mut app = ImageJApp::new();
        let id = app.open_ramp_8bit("tools", 32, 32).unwrap();
        app.active_tool = tool;
        click(&ctx, &mut app, id, 2.0, 3.0);
    }
}

#[test]
fn dropper_samples_display_and_text_draw_is_undoable() {
    let ctx = Context::default();
    let mut app = ImageJApp::new();
    let id = app.open_ramp_8bit("text", 32, 32).unwrap();
    let before = app.session.active_doc().unwrap().plane().clone();
    app.active_tool = Tool::Dropper;
    click(&ctx, &mut app, id, 2.0, 3.0);
    let doc = app.session.active_doc().unwrap();
    let rgba = ij_app::pixel_render::plane_to_rgba(doc.plane(), doc.width, doc.height, doc.display_range, doc.threshold);
    assert_eq!(app.session.foreground_color, rgba[(3 * 32 + 2) * 4..(3 * 32 + 2) * 4 + 3]);
    app.active_tool = Tool::Text;
    click(&ctx, &mut app, id, 2.0, 3.0);
    app.text_selection.as_mut().unwrap().3 = "A".into();
    frame(&ctx, &mut app, id, vec![]);
    app.draw_active().unwrap();
    assert_ne!(app.session.active_doc().unwrap().plane(), &before);
    app.session.dispatch(ij_session::Command::Undo).unwrap();
    assert_eq!(app.session.active_doc().unwrap().plane(), &before);
}

#[test]
fn alt_dropper_sets_background() {
    let ctx = Context::default();
    let mut app = ImageJApp::new();
    let id = app.open_ramp_8bit("background", 32, 32).unwrap();
    app.active_tool = Tool::Dropper;
    click_mod(&ctx, &mut app, id, 2.0, 3.0, Modifiers::ALT);
    assert_eq!(app.session.foreground_color, [0,0,0]);
    assert_ne!(app.session.background_color, [255,255,255]);
}

#[test]
fn grayscale_composite_render_and_dropper_match_java() {
    use ij_bridge::JavaOracleBridge;
    use ij_core::{CompositeDisplay, CompositeDisplayMode, DisplayRange, ImageDocument, PixelPlane};
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bridge =
        JavaOracleBridge::locate_from_repo_root(root.parent().unwrap().parent().unwrap()).unwrap();
    for inverted in [false, true] {
        let operation = if inverted {
            "run(\"Invert LUT\");"
        } else {
            ""
        };
        let oracle = bridge.eval_macro(&format!(
            "newImage(\"gray\",\"8-bit grayscale-mode\",2,1,2,1,1); for(c=1;c<=2;c++){{Stack.setChannel(c); setPixel(0,0,128); setPixel(1,0,255); setMinAndMax(0,255);}} Stack.setChannel(1); {operation} for(i=0;i<3;i++){{c=1; if(i==1)c=2; Stack.setChannel(c); print(\"RGB\"+i+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));}}"
        ))
        .unwrap();
        let range = DisplayRange {
            min: 0.0,
            max: 255.0,
        };
        let mut source = ImageDocument::new_hyperstack(
            "gray",
            2,
            1,
            vec![PixelPlane::Gray8(vec![128, 255]); 2],
            2,
            1,
            1,
        )
        .unwrap();
        source.composite_display = Some(CompositeDisplay::new(
            2,
            range,
            CompositeDisplayMode::Grayscale,
        ));
        if inverted {
            source.invert_lut().unwrap();
        }
        let ctx = Context::default();
        let mut app = ImageJApp::new();
        let id = app.session.insert_doc(source);
        app.active_tool = Tool::Dropper;
        for (index, channel) in [1, 2, 1].into_iter().enumerate() {
            app.session
                .get_image_mut(id)
                .unwrap()
                .set_position(channel, 1, 1);
            let prefix = format!("RGB{index}=");
            let values = oracle
                .stdout
                .lines()
                .find_map(|line| line.strip_prefix(&prefix))
                .unwrap();
            let expected: Vec<u8> = values
                .split(';')
                .flat_map(|pixel| pixel.split(','))
                .map(|value| value.parse().unwrap())
                .collect();
            let doc = app.session.get_image(id).unwrap();
            let rgba = ij_app::pixel_render::plane_to_rgba_with_lut(
                doc.plane(),
                doc.width,
                doc.height,
                doc.rendering_display_range(),
                None,
                doc.current_display_lut(),
            );
            let rgb: Vec<u8> = rgba
                .chunks_exact(4)
                .flat_map(|pixel| pixel[..3].iter().copied())
                .collect();
            assert_eq!(rgb, expected);
            click(&ctx, &mut app, id, 0.0, 0.0);
            assert_eq!(app.session.foreground_color, &expected[..3]);
        }
    }
}

#[test]
fn dropper_samples_java_base_lut() {
    use ij_bridge::JavaOracleBridge;
    use ij_core::{DisplayRange, ImageDocument, PixelPlane};

    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bridge =
        JavaOracleBridge::locate_from_repo_root(root.parent().unwrap().parent().unwrap()).unwrap();
    let cases = [
        (
            "gray16",
            "16-bit black",
            128,
            PixelPlane::Gray16(vec![128]),
            Some(DisplayRange {
                min: 0.0,
                max: 256.0,
            }),
        ),
        (
            "gray8",
            "8-bit black",
            96,
            PixelPlane::Gray8(vec![96]),
            Some(DisplayRange {
                min: 64.0,
                max: 192.0,
            }),
        ),
        (
            "gray32",
            "32-bit black",
            128,
            PixelPlane::Gray32(vec![128.0]),
            Some(DisplayRange {
                min: 0.0,
                max: 256.0,
            }),
        ),
        (
            "rgb",
            "RGB black",
            4_227_264,
            PixelPlane::ColorRgb(vec![0x0040_80c0]),
            None,
        ),
    ];
    let ctx = Context::default();

    for (name, type_name, value, plane, range) in cases {
        let range_setup = range
            .map(|range| format!("setMinAndMax({},{});", range.min, range.max))
            .unwrap_or_default();
        let oracle = bridge
            .eval_macro(&format!(
                "newImage(\"dropper\",\"{type_name}\",1,1,1); setPixel(0,0,{value}); {range_setup} print(\"DISPLAY=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); print(\"PICK=\"+call(\"tools.oracle.UiProbe.foregroundColorAt\",\"0\"));"
            ))
            .unwrap();
        let expected_display = oracle_line(&oracle.stdout, "DISPLAY=")
            .strip_prefix("DISPLAY=")
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .split(',')
            .map(|channel| channel.parse::<u8>().unwrap())
            .collect::<Vec<_>>();
        let expected_pick = oracle_line(&oracle.stdout, "PICK=")
            .strip_prefix("PICK=")
            .unwrap()
            .split(',')
            .map(|channel| channel.parse::<u8>().unwrap())
            .collect::<Vec<_>>();
        let mut doc = ImageDocument::new(name, 1, 1, plane).unwrap();
        if let Some(range) = range {
            doc.set_display_range(range);
        }
        let rgba = ij_app::pixel_render::plane_to_rgba_with_lut(
            doc.plane(),
            doc.width,
            doc.height,
            doc.rendering_display_range(),
            doc.threshold,
            doc.current_display_lut(),
        );
        let rust_display = &rgba[..3];
        let mut app = ImageJApp::new();
        let id = app.session.insert_doc(doc);
        app.active_tool = Tool::Dropper;
        click(&ctx, &mut app, id, 0.0, 0.0);
        assert_eq!(
            &app.session.foreground_color[..],
            expected_pick.as_slice(),
            "{name} foreground",
        );
        match name {
            "gray16" => {
                assert_eq!(
                    expected_display.as_slice(),
                    &[128, 128, 128],
                    "Gray16 Java display",
                );
                assert_eq!(rust_display, &[128, 128, 128], "Gray16 Rust display");
                assert_eq!(
                    expected_pick.as_slice(),
                    &[127, 127, 127],
                    "Gray16 base LUT",
                );
            }
            "gray8" => {
                assert_eq!(
                    expected_display.as_slice(),
                    &[64, 64, 64],
                    "Gray8 Java display",
                );
                assert_eq!(rust_display, &[64, 64, 64], "Gray8 Rust display");
                assert_eq!(
                    expected_pick.as_slice(),
                    &[96, 96, 96],
                    "Gray8 base LUT",
                );
            }
            "gray32" => {
                assert_eq!(
                    expected_pick.as_slice(),
                    &[127, 127, 127],
                    "Gray32 base LUT",
                );
            }
            "rgb" => {
                assert_eq!(
                    expected_pick.as_slice(),
                    &[64, 128, 192],
                    "RGB components",
                );
                assert_eq!(rust_display, &[64, 128, 192], "RGB display");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn text_selection_stays_cleared_after_select_none() {
    let ctx = Context::default();
    let mut app = ImageJApp::new();
    let id = app.open_ramp_8bit("text selection", 32, 32).unwrap();
    app.active_tool = Tool::Text;
    click(&ctx, &mut app, id, 2.0, 3.0);
    app.text_selection.as_mut().unwrap().3 = "A".into();
    frame(&ctx, &mut app, id, vec![]);
    assert!(app.session.active_doc().unwrap().roi.is_some());

    app.session.dispatch(ij_session::Command::ClearRoi).unwrap();
    frame(&ctx, &mut app, id, vec![]);
    assert!(app.session.active_doc().unwrap().roi.is_none());
    assert!(app.text_selection.is_none());
}

#[test]
fn new_selection_at_text_origin_draws_its_own_outline() {
    let ctx = Context::default();
    let mut app = ImageJApp::new();
    let id = app.open_ramp_8bit("text selection", 32, 32).unwrap();
    app.active_tool = Tool::Text;
    click(&ctx, &mut app, id, 2.0, 3.0);
    app.text_selection.as_mut().unwrap().3 = "A".into();
    frame(&ctx, &mut app, id, vec![]);

    let replacement = ij_core::Roi::Rect(ij_core::RectRoi::new(2, 3, 1, 1).unwrap());
    app.session.active_doc_mut().unwrap().roi = Some(replacement);
    app.session.foreground_color = [255, 255, 255];
    app.draw_active().unwrap();
    let ij_core::PixelPlane::Gray8(pixels) = app.session.active_doc().unwrap().plane() else {
        panic!("expected Gray8 image");
    };
    assert_eq!(pixels[3 * 32 + 2], 255);
    assert_ne!(pixels[3 * 32 + 6], 255);
}
