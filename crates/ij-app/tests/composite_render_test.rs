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
