use egui::{CentralPanel, Context, ImageData, RawInput};
use ij_app::{ImageJApp, action::AppAction};
use ij_bridge::JavaOracleBridge;
use ij_session::Command;
use std::path::Path;

fn oracle(script: &str) -> String {
    JavaOracleBridge::locate_from_repo_root(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap(),
    )
    .unwrap()
    .eval_macro(script)
    .unwrap()
    .stdout
}

// Compare the texture sent by the canvas, including invalidation after navigation.
fn check_canvas(app: &mut ImageJApp, ctx: &Context, stdout: &str, tag: &str) {
    let id = app.active_image_id().unwrap();
    let doc = app.session.active_doc().unwrap();
    let size = [doc.width as usize, doc.height as usize];
    let prefix = format!("{tag}=");
    let expected = stdout
        .lines()
        .find_map(|s| s.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("{tag} not in {stdout}"));
    let frame = ctx.run(RawInput::default(), |ctx| {
        CentralPanel::default().show(ctx, |ui| app.render_image_canvas_content(ui, id));
    });
    let image = frame
        .textures_delta
        .set
        .iter()
        .find_map(|(_, delta)| match &delta.image {
            ImageData::Color(image) if image.size == size => Some(image),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{tag}: no updated texture for {size:?}"));
    let actual = image
        .pixels
        .iter()
        .map(|p| {
            assert_eq!(p.a(), 255);
            format!("{},{},{}", p.r(), p.g(), p.b())
        })
        .collect::<Vec<_>>()
        .join(";");
    assert_eq!(actual, expected, "{tag}");
}

#[test]
fn composite_canvas_matches_java_projection_modes() {
    let dir = tempfile::tempdir().unwrap();
    for depth in [8, 16, 32] {
        let path = dir.path().join(format!("composite-{depth}-"));
        // Overlapping white LUTs distinguish minimum, maximum and saturated sum.
        let stdout = oracle(&format!(
            r#"
            newImage("test","{depth}-bit composite-mode",7,1,3,1,1);
            for(c=1;c<=3;c++) {{
                Stack.setChannel(c);
                for(x=0;x<7;x++) setPixel(x,0,18*c+x*35);
                run("Grays"); setMinAndMax(10*c,180+c);
            }}
            Stack.setChannel(1);
            modes=newArray("Default","Sum","Min","Max","Invert");
            for(i=0;i<modes.length;i++) {{
                if (i>0) Property.set("CompositeProjection",modes[i]);
                print(modes[i]+"="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
                saveAs("Tiff","{}"+modes[i]+".tif");
            }}
        "#,
            path.display()
        ));
        for mode in ["Default", "Sum", "Min", "Max", "Invert"] {
            let mut app = ImageJApp::new();
            app.open_tiff_file(dir.path().join(format!("composite-{depth}-{mode}.tif")))
                .unwrap();
            let before = app.session.active_doc().unwrap().clone();
            check_canvas(&mut app, &Context::default(), &stdout, mode);
            assert_eq!(app.session.active_doc().unwrap(), &before);
        }
    }
}

#[test]
fn composite_canvas_tracks_zt_ranges_and_inverted_luts() {
    let dir = tempfile::tempdir().unwrap();
    for depth in [8, 16, 32] {
        let path = dir.path().join("channels.tif");
        let stdout = oracle(&format!(
            r#"
            newImage("channels","{depth}-bit composite-mode",6,1,2,2,2);
            for(t=1;t<=2;t++) for(z=1;z<=2;z++) for(c=1;c<=2;c++) {{
                Stack.setPosition(c,z,t);
                for(x=0;x<6;x++) setPixel(x,0,x*36+12*c+7*z+t);
            }}
            Stack.setPosition(1,1,1); setMinAndMax(0,200);
            Stack.setPosition(2,1,1); setMinAndMax(50,170);
            Stack.setPosition(1,1,1); saveAs("Tiff","{0}"); close(); open("{0}");
            print("first="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            Stack.setPosition(2,2,2);
            print("last="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            setMinAndMax(20,229);
            print("range="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            run("Invert LUTs");
            print("inverted="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            run("Invert LUTs");
            print("restored="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            Stack.setChannel(2);
            print("revisited="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        "#,
            path.display()
        ));
        let mut app = ImageJApp::new();
        app.open_tiff_file(path).unwrap();
        let ctx = Context::default();
        let before = app.session.active_doc().unwrap().slices.clone();
        check_canvas(&mut app, &ctx, &stdout, "first");
        app.navigate_position_active(2, 2, 2).unwrap();
        check_canvas(&mut app, &ctx, &stdout, "last");
        app.session
            .dispatch(Command::SetDisplayRange {
                min: 20.0,
                max: 229.0,
            })
            .unwrap();
        check_canvas(&mut app, &ctx, &stdout, "range");
        app.perform(AppAction::InvertLuts, &ctx);
        check_canvas(&mut app, &ctx, &stdout, "inverted");
        app.perform(AppAction::InvertLuts, &ctx);
        check_canvas(&mut app, &ctx, &stdout, "restored");
        app.navigate_position_active(2, 2, 2).unwrap();
        check_canvas(&mut app, &ctx, &stdout, "revisited");
        assert_eq!(app.session.active_doc().unwrap().slices, before);
    }
}

#[test]
fn color_and_grayscale_modes_display_only_the_selected_channel() {
    let dir = tempfile::tempdir().unwrap();
    for mode in ["color", "grayscale"] {
        let path = dir.path().join("mode.tif");
        let stdout = oracle(&format!(
            r#"
            newImage("single","32-bit {mode}-mode",5,1,2,1,1);
            for(c=1;c<=2;c++) {{
                Stack.setChannel(c);
                for(x=0;x<5;x++) setPixel(x,0,(x-1)*0.25+c*0.125);
                setMinAndMax(0,1);
            }}
            Stack.setChannel(1); saveAs("Tiff","{0}"); close(); open("{0}");
            print("one="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            Stack.setChannel(2);
            print("two="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        "#,
            path.display()
        ));
        let mut app = ImageJApp::new();
        app.open_tiff_file(path).unwrap();
        let ctx = Context::default();
        check_canvas(&mut app, &ctx, &stdout, "one");
        app.navigate_position_active(2, 1, 1).unwrap();
        check_canvas(&mut app, &ctx, &stdout, "two");
    }
}

#[test]
fn composite_canvas_rounds_byte_bounds_as_each_channel_is_selected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fractional.tif");
    let stdout = oracle(&format!(
        r#"
        newImage("c","8-bit composite-mode",4,1,2,1,1);
        for(c=1;c<=2;c++) {{
            Stack.setChannel(c);
            for(x=0;x<4;x++) setPixel(x,0,63+x);
            setMinAndMax(63.51,65.49);
        }}
        saveAs("Tiff","{0}"); close(); open("{0}");
        print("first="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        Stack.setChannel(2);
        print("second="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        Stack.setChannel(1);
        print("back="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
    "#,
        path.display()
    ));
    let mut app = ImageJApp::new();
    app.open_tiff_file(path).unwrap();
    let ctx = Context::default();
    check_canvas(&mut app, &ctx, &stdout, "first");
    app.navigate_position_active(2, 1, 1).unwrap();
    check_canvas(&mut app, &ctx, &stdout, "second");
    app.navigate_position_active(1, 1, 1).unwrap();
    check_canvas(&mut app, &ctx, &stdout, "back");
}

#[test]
fn native_canvas_preserves_java_byte_levels_without_dithering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.tif");
    let stdout = oracle(&format!(
        r#"
        newImage("ramp","8-bit black",256,1,1);
        for(x=0;x<256;x++) setPixel(x,0,x);
        saveAs("Tiff","{}");
        print("ramp="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
    "#,
        path.display()
    ));
    let mut app = ImageJApp::new();
    app.open_tiff_file(path).unwrap();
    check_canvas(&mut app, &Context::default(), &stdout, "ramp");
    // ImageCanvas.paint draws the original RGB values at 100%. The native
    // shader runs after the egui texture upload, outside the headless frame.
    assert!(
        !ij_app::native_options().dithering,
        "the native renderer must not add noise after the ImageJ texture upload"
    );
}

#[test]
fn threshold_and_lut_changes_match_java_canvas_and_base_colors() {
    let dir = tempfile::tempdir().unwrap();
    for image_type in [
        "8-bit black",
        "display-palette",
        "indexed",
        "16-bit black",
        "32-bit black",
        "8-bit composite-mode",
        "8-bit color-mode",
        "8-bit grayscale-mode",
    ] {
        let path = dir.path().join("threshold.tif");
        let channels = if image_type.ends_with("-mode") { 2 } else { 1 };
        let dimensions = if channels == 2 { "2,1,1" } else { "1" };
        let (kind, palette) = if matches!(image_type, "indexed" | "display-palette") {
            (
                "8-bit black",
                r#"
                r = newArray(256); g = newArray(256); b = newArray(256);
                for (i=0;i<256;i++) { r[i]=255-i; g[i]=i; b[i]=(7*i)%256; }
                setLut(r,g,b);
            "#,
            )
        } else {
            (image_type, "")
        };
        let mark = if image_type == "indexed" {
            r#"call("tools.oracle.UiProbe.setTypeToColor256","");"#
        } else {
            ""
        };
        let stdout = oracle(&format!(
            r#"
            newImage("source","{kind}",7,1,{dimensions});
            for(c=1;c<={channels};c++) {{
                Stack.setChannel(c);
                for(x=0;x<7;x++) setPixel(x,0,5+40*x+3*c);
                setMinAndMax(24,211);
            }}
            Stack.setChannel(1); {palette} {mark}
            saveAs("Tiff","{0}"); close(); open("{0}");
            print("TYPE="+call("tools.oracle.UiProbe.imageType",""));
            emit("opened");
            setMinAndMax(24,211); setThreshold(48,135); emit("red");
            resetThreshold(); emit("reset");
            setMinAndMax(24,211); setThreshold(48,135); run("Invert LUT"); emit("single");
            resetThreshold(); emit("resetSingle");
            setThreshold(48,135); run("Invert LUT"); emit("again");
            setThreshold(48,135); run("Invert LUTs"); emit("all");
            resetThreshold(); emit("resetAll");
            setThreshold(48,135); run("Invert LUTs"); emit("twice");
            setThreshold(48,135); setMinAndMax(56,180); emit("range");
            function emit(tag) {{
                print(tag+"="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
                getThreshold(a,b); getMinAndMax(lo,hi); getLut(r,g,blue);
                s=tag+"-state="+a+","+b+","+lo+","+hi;
                for(i=0;i<256;i++) s+=";"+r[i]+","+g[i]+","+blue[i];
                print(s);
            }}"#,
            path.display()
        ));
        let mut app = ImageJApp::new();
        app.open_tiff_file(path).unwrap();
        let ctx = Context::default();
        // Initialize CompositeImage's processors just as the first ImageWindow repaint does.
        check_canvas(&mut app, &ctx, &stdout, "opened");
        let original = app.session.active_doc().unwrap().slices.clone();
        if image_type == "indexed" {
            assert!(stdout.lines().any(|line| line == "TYPE=3"));
            assert!(matches!(original[0], ij_core::PixelPlane::Color256 { .. }));
        } else if image_type == "display-palette" {
            assert!(stdout.lines().any(|line| line == "TYPE=0"));
            assert!(matches!(original[0], ij_core::PixelPlane::Gray8(_)));
        }
        let threshold = Command::SetThreshold {
            lower: 48.0,
            upper: 135.0,
        };
        let range = Command::SetDisplayRange {
            min: 24.0,
            max: 211.0,
        };
        for (tag, commands) in [
            ("red", vec![range.clone(), threshold.clone()]),
            ("reset", vec![Command::ResetThreshold]),
            ("single", vec![range, threshold.clone(), Command::InvertLut]),
            ("resetSingle", vec![Command::ResetThreshold]),
            ("again", vec![threshold.clone(), Command::InvertLut]),
            ("all", vec![threshold.clone(), Command::InvertLuts]),
            ("resetAll", vec![Command::ResetThreshold]),
            ("twice", vec![threshold.clone(), Command::InvertLuts]),
            (
                "range",
                vec![
                    threshold.clone(),
                    Command::SetDisplayRange {
                        min: 56.0,
                        max: 180.0,
                    },
                ],
            ),
        ] {
            for command in commands {
                app.session.dispatch(command).unwrap();
            }
            check_canvas(&mut app, &ctx, &stdout, tag);
            let doc = app.session.active_doc().unwrap();
            let fallback = ij_core::Lut256::default();
            let lut = doc
                .composite_display
                .as_ref()
                .map(|d| &d.channels[0].lut)
                .or_else(|| doc.current_display_lut())
                .unwrap_or(&fallback);
            let (a, b) = doc.threshold.map_or((-1.0, -1.0), |v| (v.lower, v.upper));
            let prefix = format!("{tag}-state=");
            let expected = stdout
                .lines()
                .find_map(|line| line.strip_prefix(&prefix))
                .unwrap();
            let fields: Vec<_> = expected.split(';').collect();
            assert_eq!(fields.len(), 257);
            assert_eq!(
                fields[0],
                format!(
                    "{a},{b},{},{}",
                    doc.display_range.min, doc.display_range.max
                ),
                "{image_type} {tag}"
            );
            for i in 0..256 {
                assert_eq!(
                    fields[i + 1],
                    format!("{},{},{}", lut.r[i], lut.g[i], lut.b[i]),
                    "{image_type} {tag} LUT {i}"
                );
            }
            for (before, after) in original.iter().zip(&doc.slices) {
                for i in 0..7 {
                    assert_eq!(
                        before.sample_f64(i),
                        after.sample_f64(i),
                        "{image_type} {tag}"
                    );
                }
            }
        }
    }
}

#[test]
fn fractional_threshold_after_inversion_matches_each_java_processor() {
    let dir = tempfile::tempdir().unwrap();
    for depth in [8, 16, 32] {
        let path = dir.path().join("four.tif");
        let stdout = oracle(&format!(
            r#"
            newImage("test","{depth}-bit black",4,1,1);
            for(x=0;x<4;x++) setPixel(x,0,48+x);
            saveAs("Tiff","{}");
            setMinAndMax(40,100); run("Invert LUT");
            setThreshold(48.8,50.7);
            getThreshold(a,b); print("bounds="+a+","+b);
            print("red="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
            "#,
            path.display()
        ));
        let mut app = ImageJApp::new();
        app.open_tiff_file(path).unwrap();
        app.session
            .dispatch(Command::SetDisplayRange {
                min: 40.0,
                max: 100.0,
            })
            .unwrap();
        let ctx = Context::default();
        app.perform(AppAction::InvertLut, &ctx);
        for cmd in [
            Command::PreviewThreshold {
                lower: 48.8,
                upper: 50.7,
            },
            Command::SetThreshold {
                lower: 48.8,
                upper: 50.7,
            },
        ] {
            app.session.dispatch(cmd).unwrap();
            let t = app.session.active_doc().unwrap().threshold.unwrap();
            let tag = format!("bounds={},{}", t.lower, t.upper);
            assert!(
                stdout.lines().any(|s| s == tag),
                "{depth}-bit {tag}, Java {stdout}"
            );
            check_canvas(&mut app, &ctx, &stdout, "red");
        }
    }
}

#[test]
fn channels_tool_tracks_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mask.tif");
    let stdout = oracle(&format!(
        r#"
        newImage("mask","8-bit composite-mode",3,1,3,1,1);
        for(c=1;c<=3;c++) {{
            Stack.setChannel(c);
            for(x=0;x<3;x++) setPixel(x,0,c*40+x);
        }}
        Stack.setChannel(1);
        saveAs("Tiff","{}");
        masks=newArray("111","101","010","000","111");
        for(i=0;i<masks.length;i++) {{
            Stack.setActiveChannels(masks[i]);
            print("step"+i+"="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        }}
        close(); open("{}");
        Stack.setActiveChannels("010");
        print("fresh="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
    "#,
        path.display(),
        path.display()
    ));
    let mut app = ImageJApp::new();
    app.open_tiff_file(path.clone()).unwrap();
    let ctx = Context::default();
    check_canvas(&mut app, &ctx, &stdout, "step0");
    let action = app
        .build_native_menu_spec()
        .iter()
        .flat_map(|m| &m.children)
        .flat_map(|m| &m.children)
        .find(|m| m.label == "Channels Tool...")
        .expect("missing Channels Tool in Image > Color")
        .action
        .unwrap();
    app.perform(action, &ctx);

    assert!(app.dialogs.channels_open);
    let id = app.active_image_id().unwrap();
    let before = app.session.active_doc().unwrap().slices.clone();
    let mean = app.session.active_doc().unwrap().measure().unwrap().mean;
    let tool = Context::default();
    for (i, channels) in [vec![2], vec![1, 2, 3], vec![2], vec![1, 2, 3]]
        .iter()
        .enumerate()
    {
        for c in channels {
            click_channel_control(&mut app, &tool, &format!("Channel {c}"));
        }
        check_canvas(&mut app, &ctx, &stdout, &format!("step{}", i + 1));
        assert_eq!(
            app.session.active_doc().unwrap().measure().unwrap().mean,
            mean
        );
    }
    assert_eq!(
        app.session.macro_recorder.last().unwrap(),
        "Stack.setActiveChannels(\"111\");"
    );
    assert_eq!(app.session.active_doc().unwrap().slices, before);
    assert!(!app.session.is_dirty(id));
    app.open_tiff_file(path).unwrap();
    click_channel_control(&mut app, &tool, "Channel 1");
    click_channel_control(&mut app, &tool, "Channel 3");
    check_canvas(&mut app, &ctx, &stdout, "fresh");
}

fn click_channel_control(app: &mut ImageJApp, ctx: &Context, label: &str) {
    let mut frame = |events| {
        ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.render_channels_content(ui));
            },
        )
    };
    frame(vec![]);
    let output = frame(vec![]);
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    for pressed in [true, false] {
        frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
}

#[test]
fn channels_tool_modes_and_merge_follow_active_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("channels.tif");
    let stdout = oracle(&format!(
        r#"
        newImage("channels","8-bit composite-mode",3,1,3,2,2);
        Stack.setPosition(1,2,2);
        for(c=1;c<=3;c++) {{
            Stack.setChannel(c);
            for(x=0;x<3;x++) setPixel(x,0,c*40+x);
        }}
        Stack.setChannel(1);
        saveAs("Tiff","{}");
        modes=newArray("Min","Invert","Max","Sum");
        for(i=0;i<4;i++) {{
            Property.set("CompositeProjection",modes[i]);
            if(i==0||i==2) run("Invert LUTs");
            Stack.setDisplayMode("composite");
            print(modes[i]+"="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        }}
        Stack.setDisplayMode("color"); Stack.setChannel(2);
        print("color="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
        Stack.setDisplayMode("grayscale"); Stack.setChannel(3);
        print("gray="+call("tools.oracle.UiProbe.imageRenderedRgb",""));
    "#,
        path.display()
    ));
    let mut app = ImageJApp::new();
    let ctx = Context::default();
    let tool = Context::default();
    let first = app.open_tiff_file(path.clone()).unwrap();
    click_channel_control(&mut app, &tool, "Channel 1");
    let second = app.open_tiff_file(path).unwrap();
    app.navigate_position_active(1, 2, 2).unwrap();
    let pixels = app.session.active_doc().unwrap().slices.clone();
    let mut current = "Composite";
    for (choice, tag) in [
        ("Composite Min", "Min"),
        ("Composite Invert", "Invert"),
        ("Composite Max", "Max"),
        ("Composite", "Sum"),
        ("Color", "color"),
        ("Grayscale", "gray"),
    ] {
        click_channel_control(&mut app, &tool, current);
        click_channel_control(&mut app, &tool, choice);
        current = choice;
        if tag == "color" {
            click_channel_control(&mut app, &tool, "Channel 2");
        }
        if tag == "gray" {
            click_channel_control(&mut app, &tool, "Channel 3");
        }
        check_canvas(&mut app, &ctx, &stdout, tag);
    }
    assert_eq!(
        app.session.macro_recorder.last().unwrap(),
        "Stack.setChannel(3);"
    );
    assert_eq!(app.session.active_doc().unwrap().slices, pixels);
    assert!(!app.session.is_dirty(second));
    app.set_active_window(first).unwrap();
    assert!(
        app.session
            .active_doc()
            .unwrap()
            .composite_display
            .as_ref()
            .unwrap()
            .hidden[0]
    );
    app.perform(AppAction::MergeChannels, &ctx);
    app.dialogs.merge_channels.as_mut().unwrap().options.sources[0] = Some(second);
    assert_eq!(app.apply_merge_channels_dialog(&ctx), Ok(None));
    assert!(app.dialogs.channels_open);
    assert_eq!(app.active_image_id(), Some(second));
    assert_eq!(
        app.session
            .active_doc()
            .unwrap()
            .composite_display
            .as_ref()
            .unwrap()
            .mode,
        ij_core::CompositeDisplayMode::Composite
    );
    app.session.close_image(first);
    app.session.close_image(second);
    let records = app.session.macro_recorder.clone();
    let _ = tool.run(Default::default(), |ctx| app.render_dialogs(ctx));
    assert_eq!(app.session.macro_recorder, records);
}
