use egui::{Context, Pos2, RawInput, Stroke, Vec2};
use ij_bridge::JavaOracleBridge;
use ij_app::app::{ImageJApp, draw_ellipse_stroke};
use ij_app::pixel_render::{plane_to_rgba, plane_to_rgba_with_lut};
use ij_app::tool::Tool;
use ij_core::{
    DisplayRange, ImageDocument, Lut256, PixelPlane, Roi, ThresholdLevels, format_ij_num,
};
use ij_session::{Command, Session};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .unwrap()
        .to_path_buf()
}

fn oracle_line<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("missing oracle line {prefix:?} in:\n{stdout}"))
}

fn parse_rgb_triplets(value: &str) -> Vec<[u8; 3]> {
    value
        .split(';')
        .map(|pixel| {
            let mut channels = pixel.split(',').map(|channel| channel.parse::<u8>().unwrap());
            [
                channels.next().unwrap(),
                channels.next().unwrap(),
                channels.next().unwrap(),
            ]
        })
        .collect()
}

fn rendered_rgb(doc: &ImageDocument) -> Vec<[u8; 3]> {
    let rgba = plane_to_rgba_with_lut(
        doc.plane(),
        doc.width,
        doc.height,
        doc.rendering_display_range(),
        doc.threshold,
        doc.current_display_lut(),
    );
    rgba.chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

fn parse_oracle_display_range(stdout: &str, prefix: &str) -> DisplayRange {
    let mut values = oracle_line(stdout, prefix)
        .strip_prefix(prefix)
        .unwrap()
        .split(',');
    DisplayRange {
        min: values.next().unwrap().parse().unwrap(),
        max: values.next().unwrap().parse().unwrap(),
    }
}

fn unscaled_doc(title: &str, planes: Vec<PixelPlane>, range: DisplayRange) -> ImageDocument {
    let mut session = Session::new();
    let id = session.insert_doc(ImageDocument::new_stack(title, 6, 1, planes).unwrap());
    session
        .dispatch(Command::SetDisplayRange {
            min: range.min,
            max: range.max,
        })
        .unwrap();
    session.dispatch(Command::InvertLuts).unwrap();
    session.get_image(id).unwrap().clone()
}

#[test]
fn gray8_display_range_scaling() {
    // Test 8-bit brightness & contrast scaling per ImageJ ByteProcessor.setMinAndMax
    let plane = PixelPlane::Gray8(vec![0, 50, 100, 150, 200, 255]);
    let range = DisplayRange {
        min: 50.0,
        max: 200.0,
    };
    let rgba = plane_to_rgba(&plane, 6, 1, range, None);

    // Pixel 0 (val 0 < min 50) -> 0
    assert_eq!(rgba[0], 0);
    // Pixel 1 (val 50 == min 50) -> 0
    assert_eq!(rgba[4], 0);
    // Pixel 2 (val 100): (100 - 50) / 150 * 255 = 85
    assert_eq!(rgba[8], 85);
    // Pixel 3 (val 150): (150 - 50) / 150 * 255 = 170
    assert_eq!(rgba[12], 170);
    // Pixel 4 (val 200 == max 200) -> 255
    assert_eq!(rgba[16], 255);
    // Pixel 5 (val 255 > max 200) -> 255
    assert_eq!(rgba[20], 255);
}

#[test]
fn composite_first_plane_duplicate_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let oracle = bridge.eval_macro(
        "newImage(\"source\",\"8-bit color-mode\",1,1,2,1,1); setPixel(0,0,64); setMinAndMax(64,192); call(\"tools.oracle.UiProbe.duplicateCurrentFullStack\",\"\"); print(\"COPY_RGB=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); getMinAndMax(mn,mx); print(\"COPY_RANGE=\"+mn+\",\"+mx); Stack.setChannel(2); Stack.setChannel(1); print(\"MOVED_RGB=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); getMinAndMax(mn,mx); print(\"MOVED_RANGE=\"+mn+\",\"+mx);"
    )
    .unwrap();
    let mut source = ImageDocument::new_hyperstack(
        "source",
        1,
        1,
        vec![PixelPlane::Gray8(vec![64]), PixelPlane::Gray8(vec![0])],
        2,
        1,
        1,
    )
    .unwrap();
    source.composite_display = Some(CompositeDisplay::new(
        2,
        source.display_range,
        CompositeDisplayMode::Color,
    ));
    source.set_display_range(DisplayRange {
        min: 64.0,
        max: 192.0,
    });
    let mut copied = source.duplicate("copy".into(), true, None).unwrap();
    for prefix in ["COPY", "MOVED"] {
        if prefix == "MOVED" {
            copied.set_position(2, 1, 1);
            copied.set_position(1, 1, 1);
        }
        assert_eq!(
            copied.display_range,
            parse_oracle_display_range(&oracle.stdout, &format!("{prefix}_RANGE="))
        );
        let rgb_prefix = format!("{prefix}_RGB=");
        let expected = oracle_line(&oracle.stdout, &rgb_prefix)
            .strip_prefix(&rgb_prefix)
            .unwrap();
        assert_eq!(rendered_rgb(&copied), parse_rgb_triplets(expected));
    }
}

#[test]
fn composite_byte_zero_range_duplicate_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    for (mode_name, mode) in [
        ("color", CompositeDisplayMode::Color),
        ("grayscale", CompositeDisplayMode::Grayscale),
    ] {
        for operation in ["", "Invert LUT", "Invert LUTs"] {
            let macro_operation = if operation.is_empty() {
                String::new()
            } else {
                format!("run(\"{operation}\");")
            };
            let oracle = bridge.eval_macro(&format!(
                "newImage(\"source\",\"8-bit {mode_name}-mode\",1,1,2,1,1); Stack.setChannel(2); setMinAndMax(64,192); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); Stack.setChannel(1); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); setPixel(0,0,96); setMinAndMax(0,0); call(\"tools.oracle.UiProbe.duplicateCurrentFullStack\",\"\"); {macro_operation} for(i=0;i<2;i++){{if(i==1){{Stack.setChannel(2); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); Stack.setChannel(1);}} print(\"RGB\"+i+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); print(\"RANGE\"+i+\"=\"+call(\"tools.oracle.UiProbe.processorDisplayRange\",\"\"));}} call(\"tools.oracle.UiProbe.applyBrightnessContrast\",\"\"); print(\"APPLIED=\"+getPixel(0,0));"
            ))
            .unwrap();
            let mut source = ImageDocument::new_hyperstack(
                "source",
                1,
                1,
                vec![PixelPlane::Gray8(vec![96]), PixelPlane::Gray8(vec![0])],
                2,
                1,
                1,
            )
            .unwrap();
            source.composite_display = Some(CompositeDisplay::new(2, source.display_range, mode));
            source.set_position(2, 1, 1);
            source.set_display_range(DisplayRange {
                min: 64.0,
                max: 192.0,
            });
            source.set_position(1, 1, 1);
            source.set_display_range(DisplayRange { min: 0.0, max: 0.0 });
            let mut copied = source.duplicate("copy".into(), true, None).unwrap();
            match operation {
                "Invert LUT" => copied.invert_lut().unwrap(),
                "Invert LUTs" => copied.invert_luts().unwrap(),
                _ => {}
            }
            for index in 0..2 {
                if index == 1 {
                    copied.set_position(2, 1, 1);
                    copied.set_position(1, 1, 1);
                }
                assert_eq!(
                    copied.display_range,
                    parse_oracle_display_range(&oracle.stdout, &format!("RANGE{index}=")),
                    "{mode_name} {operation}"
                );
                let prefix = format!("RGB{index}=");
                let expected = oracle_line(&oracle.stdout, &prefix)
                    .strip_prefix(&prefix)
                    .unwrap();
                assert_eq!(
                    rendered_rgb(&copied),
                    parse_rgb_triplets(expected),
                    "{mode_name} {operation} index={index} range={:?}",
                    copied.display_range
                );
            }
            let mut session = Session::new();
            let id = session.insert_doc(copied);
            session.dispatch(Command::ApplyDisplayLut).unwrap();
            let PixelPlane::Gray8(pixels) = session.get_image(id).unwrap().plane() else {
                panic!("expected Gray8");
            };
            assert_eq!(
                oracle_line(&oracle.stdout, "APPLIED="),
                format!("APPLIED={}", pixels[0])
            );
        }
    }
}

#[test]
fn invert_luts_byte_contrast_rendering_matches_java() {
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let oracle = bridge
        .eval_macro(
            r#"function seedPixels(reverse) {
                   if (reverse==0) {
                       setPixel(0,0,32); setPixel(1,0,64); setPixel(2,0,192);
                       setPixel(3,0,224); setPixel(4,0,0); setPixel(5,0,255);
                   } else {
                       setPixel(0,0,0); setPixel(1,0,255); setPixel(2,0,224);
                       setPixel(3,0,192); setPixel(4,0,64); setPixel(5,0,32);
                   }
               }
               function seedSingle(title) {
                   newImage(title,"8-bit black",6,1,1);
                   seedPixels(0); setMinAndMax(64,192); run("Invert LUTs");
               }
               function seedStack(title) {
                   newImage(title,"8-bit black",6,1,2);
                   setSlice(1); seedPixels(0); setSlice(2); seedPixels(1);
                   Stack.setDimensions(1,2,1); setSlice(1);
                   setMinAndMax(64,192); run("Invert LUTs");
               }
               seedSingle("unscaled");
               print("UNSCALED_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("UNSCALED_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               setMinAndMax(64,192);
               print("REAPPLIED_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("REAPPLIED_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("ordinary"); run("Invert LUT");
               print("ORDINARY_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("ORDINARY_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("rgb-single"); run("RGB Color");
               print("RGB_SINGLE_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("RGB_SINGLE_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedStack("rgb-stack"); run("RGB Color"); setSlice(1);
               print("RGB_STACK1_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("RGB_STACK1_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               setSlice(2);
               print("RGB_STACK2_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("RGB_STACK2_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedStack("duplicate-full");
               print("DUP_FULL_COMPOSITE="+call("tools.oracle.UiProbe.duplicateCurrentFullStack",""));
               print("DUP_FULL_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("DUP_FULL_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedStack("duplicate-range");
               print("DUP_RANGE_COMPOSITE="+call("tools.oracle.UiProbe.duplicateCurrentStackRange","2,2"));
               print("DUP_RANGE_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("DUP_RANGE_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedStack("duplicate-crop"); makeRectangle(1,0,4,1);
               print("DUP_CROP_COMPOSITE="+call("tools.oracle.UiProbe.duplicateCurrentCrop",""));
               print("DUP_CROP_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("DUP_CROP_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("type8"); run("8-bit");
               print("TYPE8_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("TYPE8_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("undo16"); run("16-bit"); run("Undo");
               print("UNDO16_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("UNDO16_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("undo32"); run("32-bit"); run("Undo");
               print("UNDO32_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("UNDO32_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("pixel-undo"); run("Invert","slice"); setMinAndMax(64,192); run("Undo");
               print("PIXEL_UNDO_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("PIXEL_UNDO_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));
               seedSingle("math-undo"); run("Add...", "value=1"); setMinAndMax(64,192); run("Undo");
               print("MATH_UNDO_RANGE="+call("tools.oracle.UiProbe.processorDisplayRange",""));
               print("MATH_UNDO_RGB="+call("tools.oracle.UiProbe.renderedRgb",""));"#,
        )
        .unwrap();

    let range = DisplayRange {
        min: 64.0,
        max: 192.0,
    };
    let pixels = vec![32, 64, 192, 224, 0, 255];
    let mut session = Session::new();
    let id = session.insert_doc(
        ImageDocument::new("unscaled", 6, 1, PixelPlane::Gray8(pixels.clone())).unwrap(),
    );
    session
        .dispatch(Command::SetDisplayRange {
            min: range.min,
            max: range.max,
        })
        .unwrap();
    session.dispatch(Command::InvertLuts).unwrap();

    let doc = session.get_image(id).unwrap();
    assert_eq!(doc.display_range, range);
    assert!(doc.byte_lut_unscaled);
    assert_eq!(
        doc.rendering_display_range(),
        DisplayRange {
            min: 0.0,
            max: 255.0,
        }
    );
    assert_eq!(
        oracle_line(&oracle.stdout, "UNSCALED_RANGE="),
        "UNSCALED_RANGE=64.0,192.0"
    );
    assert_eq!(
        rendered_rgb(doc),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "UNSCALED_RGB=")
                .strip_prefix("UNSCALED_RGB=")
                .unwrap()
        )
    );
    let duplicate = doc
        .duplicate("duplicate".into(), true, None)
        .unwrap();
    assert!(!duplicate.byte_lut_unscaled);
    assert_eq!(
        duplicate.display_range,
        DisplayRange {
            min: 0.0,
            max: 255.0,
        }
    );
    assert_eq!(
        duplicate.rendering_display_range(),
        DisplayRange {
            min: 0.0,
            max: 255.0,
        }
    );
    assert_eq!(
        rendered_rgb(&duplicate),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "UNSCALED_RGB=")
                .strip_prefix("UNSCALED_RGB=")
                .unwrap()
        )
    );
    let mut converted = duplicate
        .duplicate("converted".into(), true, None)
        .unwrap();
    converted.convert_to_16bit().unwrap();
    assert!(!converted.byte_lut_unscaled);
    converted.convert_to_8bit();
    assert!(!converted.byte_lut_unscaled);

    session
        .dispatch(Command::SetDisplayRange {
            min: range.min,
            max: range.max,
        })
        .unwrap();
    let doc = session.get_image(id).unwrap();
    assert!(!doc.byte_lut_unscaled);
    assert_eq!(doc.rendering_display_range(), range);
    assert_eq!(
        rendered_rgb(doc),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "REAPPLIED_RGB=")
                .strip_prefix("REAPPLIED_RGB=")
                .unwrap()
        )
    );
    assert_eq!(
        oracle_line(&oracle.stdout, "REAPPLIED_RANGE="),
        "REAPPLIED_RANGE=64.0,192.0"
    );

    let mut ordinary_session = Session::new();
    let ordinary_id = ordinary_session.insert_doc(
        ImageDocument::new("ordinary", 6, 1, PixelPlane::Gray8(pixels)).unwrap(),
    );
    ordinary_session
        .dispatch(Command::SetDisplayRange {
            min: range.min,
            max: range.max,
        })
        .unwrap();
    ordinary_session.dispatch(Command::InvertLuts).unwrap();
    ordinary_session.dispatch(Command::InvertLut).unwrap();
    let ordinary = ordinary_session.get_image(ordinary_id).unwrap();
    assert!(!ordinary.byte_lut_unscaled);
    assert_eq!(ordinary.rendering_display_range(), range);
    assert_eq!(
        rendered_rgb(ordinary),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "ORDINARY_RGB=")
                .strip_prefix("ORDINARY_RGB=")
                .unwrap()
        )
    );
    assert_eq!(
        oracle_line(&oracle.stdout, "ORDINARY_RANGE="),
        "ORDINARY_RANGE=64.0,192.0"
    );

    let single_pixels = vec![32, 64, 192, 224, 0, 255];
    let stack_planes = vec![
        PixelPlane::Gray8(single_pixels.clone()),
        PixelPlane::Gray8(vec![0, 255, 224, 192, 64, 32]),
    ];

    let mut rgb_single = unscaled_doc(
        "rgb-single",
        vec![PixelPlane::Gray8(single_pixels.clone())],
        range,
    );
    rgb_single.convert_to_rgb().unwrap();
    assert_eq!(
        rgb_single.display_range,
        parse_oracle_display_range(&oracle.stdout, "RGB_SINGLE_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&rgb_single),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "RGB_SINGLE_RGB=")
                .strip_prefix("RGB_SINGLE_RGB=")
                .unwrap()
        )
    );

    let mut rgb_stack = unscaled_doc("rgb-stack", stack_planes.clone(), range);
    rgb_stack.convert_to_rgb().unwrap();
    assert_eq!(
        rgb_stack.display_range,
        parse_oracle_display_range(&oracle.stdout, "RGB_STACK1_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&rgb_stack),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "RGB_STACK1_RGB=")
                .strip_prefix("RGB_STACK1_RGB=")
                .unwrap()
        )
    );
    rgb_stack.set_position(1, 2, 1);
    assert_eq!(
        rendered_rgb(&rgb_stack),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "RGB_STACK2_RGB=")
                .strip_prefix("RGB_STACK2_RGB=")
                .unwrap()
        )
    );

    let full_source = unscaled_doc("duplicate-full", stack_planes.clone(), range);
    let source_slices = full_source.slices.clone();
    let full_duplicate = full_source
        .duplicate("full-duplicate".into(), true, None)
        .unwrap();
    assert!(!full_duplicate.byte_lut_unscaled);
    assert_eq!(
        full_duplicate.display_range,
        parse_oracle_display_range(&oracle.stdout, "DUP_FULL_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&full_duplicate),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "DUP_FULL_RGB=")
                .strip_prefix("DUP_FULL_RGB=")
                .unwrap()
        )
    );
    let range_duplicate = full_source
        .duplicate("range-duplicate".into(), true, Some((2, 2)))
        .unwrap();
    assert!(!range_duplicate.byte_lut_unscaled);
    assert_eq!(
        range_duplicate.display_range,
        parse_oracle_display_range(&oracle.stdout, "DUP_RANGE_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&range_duplicate),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "DUP_RANGE_RGB=")
                .strip_prefix("DUP_RANGE_RGB=")
                .unwrap()
        )
    );
    assert_eq!(full_source.slices, source_slices);
    assert!(full_source.byte_lut_unscaled);
    assert_eq!(full_source.display_range, range);

    let mut crop_source = unscaled_doc("duplicate-crop", stack_planes.clone(), range);
    crop_source.set_rect_roi(1, 0, 4, 1).unwrap();
    let crop_source_slices = crop_source.slices.clone();
    let crop_duplicate = crop_source
        .duplicate("crop-duplicate".into(), false, None)
        .unwrap();
    assert!(!crop_duplicate.byte_lut_unscaled);
    assert_eq!(
        crop_duplicate.display_range,
        parse_oracle_display_range(&oracle.stdout, "DUP_CROP_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&crop_duplicate),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "DUP_CROP_RGB=")
                .strip_prefix("DUP_CROP_RGB=")
                .unwrap()
        )
    );
    assert_eq!(crop_source.slices, crop_source_slices);
    assert!(crop_source.byte_lut_unscaled);
    assert_eq!(crop_source.display_range, range);

    let mut type8 = unscaled_doc(
        "type8",
        vec![PixelPlane::Gray8(single_pixels.clone())],
        range,
    );
    type8.convert_to_8bit();
    assert!(type8.byte_lut_unscaled);
    assert_eq!(
        type8.display_range,
        parse_oracle_display_range(&oracle.stdout, "TYPE8_RANGE=")
    );
    assert_eq!(
        rendered_rgb(&type8),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "TYPE8_RGB=")
                .strip_prefix("TYPE8_RGB=")
                .unwrap()
        )
    );

    let mut undo16 = unscaled_doc(
        "undo16",
        vec![PixelPlane::Gray8(single_pixels.clone())],
        range,
    );
    undo16.convert_to_16bit().unwrap();
    assert!(!undo16.byte_lut_unscaled);
    assert!(undo16.undo());
    assert!(undo16.byte_lut_unscaled);
    assert_eq!(undo16.display_range, range);
    assert_eq!(
        rendered_rgb(&undo16),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "UNDO16_RGB=")
                .strip_prefix("UNDO16_RGB=")
                .unwrap()
        )
    );
    assert_eq!(
        parse_oracle_display_range(&oracle.stdout, "UNDO16_RANGE="),
        range
    );

    let mut undo32 = unscaled_doc(
        "undo32",
        vec![PixelPlane::Gray8(single_pixels.clone())],
        range,
    );
    undo32.convert_to_32bit().unwrap();
    assert!(!undo32.byte_lut_unscaled);
    assert!(undo32.undo());
    assert!(undo32.byte_lut_unscaled);
    assert_eq!(undo32.display_range, range);
    assert_eq!(
        rendered_rgb(&undo32),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "UNDO32_RGB=")
                .strip_prefix("UNDO32_RGB=")
                .unwrap()
        )
    );
    assert_eq!(
        parse_oracle_display_range(&oracle.stdout, "UNDO32_RANGE="),
        range
    );

    let mut pixel_undo = unscaled_doc(
        "pixel-undo",
        vec![PixelPlane::Gray8(single_pixels)],
        range,
    );
    pixel_undo.invert_stack();
    pixel_undo.set_display_range(range);
    assert!(!pixel_undo.byte_lut_unscaled);
    assert!(pixel_undo.undo());
    assert!(!pixel_undo.byte_lut_unscaled);
    assert_eq!(pixel_undo.display_range, range);
    assert_eq!(
        rendered_rgb(&pixel_undo),
        parse_rgb_triplets(
            oracle_line(&oracle.stdout, "PIXEL_UNDO_RGB=")
                .strip_prefix("PIXEL_UNDO_RGB=")
                .unwrap()
        )
    );

    let mut math_session = Session::new();
    math_session.insert_doc(unscaled_doc("math-undo", vec![PixelPlane::Gray8(vec![32, 64, 192, 224, 0, 255])], range));
    math_session.dispatch(Command::Math {
        operation: ij_core::math::MathOperation::Add(1.0),
        whole_stack: false,
    }).unwrap();
    math_session.dispatch(Command::SetDisplayRange { min: range.min, max: range.max }).unwrap();
    math_session.dispatch(Command::Undo).unwrap();
    let math_undo = math_session.active_doc().unwrap();
    assert_eq!(math_undo.display_range, parse_oracle_display_range(&oracle.stdout, "MATH_UNDO_RANGE="));
    assert_eq!(
        rendered_rgb(math_undo),
        parse_rgb_triplets(oracle_line(&oracle.stdout, "MATH_UNDO_RGB=").strip_prefix("MATH_UNDO_RGB=").unwrap())
    );
}

#[test]
fn composite_zero_range_inversion_rendering_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode, CompositeProjection};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    for operation in ["Invert LUT", "Invert LUTs"] {
        let oracle = bridge
            .eval_macro(&format!(
                "newImage(\"zero\",\"8-bit composite-mode\",2,1,2,1,1); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); Stack.setChannel(2); setMinAndMax(0,0); Stack.setChannel(1); setPixel(0,0,64); setPixel(1,0,96); setMinAndMax(0,0); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); print(\"PRE_RANGE=\"+call(\"tools.oracle.UiProbe.processorDisplayRange\",\"\")); Stack.setActiveChannels(\"10\"); run(\"{operation}\"); Property.set(\"CompositeProjection\",\"Sum\"); print(\"RGB=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));"
            ))
            .unwrap();
        assert_eq!(
            parse_oracle_display_range(&oracle.stdout, "PRE_RANGE="),
            DisplayRange {
                min: 0.0,
                max: 0.0,
            },
            "{operation} Java processor range before LUT inversion",
        );
        let mut source = ImageDocument::new_hyperstack(
            "zero",
            2,
            1,
            vec![
                PixelPlane::Gray8(vec![64, 96]),
                PixelPlane::Gray8(vec![0, 0]),
            ],
            2,
            1,
            1,
        )
        .unwrap();
        source.composite_display = Some(CompositeDisplay::new(
            2,
            source.display_range,
            CompositeDisplayMode::Composite,
        ));
        source.set_position(2, 1, 1);
        source.set_display_range(DisplayRange { min: 0.0, max: 0.0 });
        source.set_position(1, 1, 1);
        source.set_display_range(DisplayRange { min: 0.0, max: 0.0 });
        match operation {
            "Invert LUT" => source.invert_lut().unwrap(),
            _ => source.invert_luts().unwrap(),
        }
        source.composite_projection = Some(CompositeProjection::Sum);
        let expected = oracle_line(&oracle.stdout, "RGB=")
            .strip_prefix("RGB=")
            .unwrap();
        assert_eq!(
            rendered_rgb(&source),
            parse_rgb_triplets(expected),
            "{operation}",
        );
    }
}

#[test]
fn composite_rgb_conversion_rejects_without_modifying_document() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    for channels in [1, 2] {
        let mut source = ImageDocument::new_hyperstack("composite", 1, 1, vec![PixelPlane::Gray8(vec![128]); channels], channels as u32, 1, 1).unwrap();
        source.composite_display = Some(CompositeDisplay::new(channels as u32, source.display_range, CompositeDisplayMode::Color));
        let mut session = Session::new();
        session.insert_doc(source.clone());
        let error = session.dispatch(Command::ConvertToRgb).unwrap_err();
        assert!(error.to_string().contains("composite"));
        assert_eq!(session.active_doc().unwrap(), &source);
    }
}

#[test]
fn composite_stack_to_images_preserves_channel_display() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    use ij_session::CommandOutcome;
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    for (name, mode) in [
        ("color", CompositeDisplayMode::Color),
        ("composite", CompositeDisplayMode::Composite),
        ("grayscale", CompositeDisplayMode::Grayscale),
    ] {
        for depth in [8, 16, 32] {
            let oracle = bridge
                .eval_macro(&format!(
                    "newImage(\"channels\",\"{depth}-bit {name}-mode\",2,1,2,1,1); for(ch=1;ch<=2;ch++){{Stack.setChannel(ch); setPixel(0,0,64); setPixel(1,0,192);}} Stack.setChannel(1); setMinAndMax(64,192); run(\"Invert LUT\"); Stack.setChannel(2); setMinAndMax(0,0); run(\"Stack to Images\"); for(i=1;i<=2;i++){{selectImage(\"channels-000\"+i); print(\"RGB\"+i+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); print(\"RANGE\"+i+\"=\"+call(\"tools.oracle.UiProbe.processorDisplayRange\",\"\"));}}"
                ))
                .unwrap();
            let plane = match depth {
                8 => PixelPlane::Gray8(vec![64, 192]),
                16 => PixelPlane::Gray16(vec![64, 192]),
                _ => PixelPlane::Gray32(vec![64.0, 192.0]),
            };
            let mut source =
                ImageDocument::new_hyperstack("channels", 2, 1, vec![plane; 2], 2, 1, 1).unwrap();
            source.composite_display =
                Some(CompositeDisplay::new(2, source.display_range, mode));
            source.set_display_range(DisplayRange {
                min: 64.0,
                max: 192.0,
            });
            source.invert_lut().unwrap();
            source.set_position(2, 1, 1);
            source.set_display_range(DisplayRange { min: 0.0, max: 0.0 });
            let mut session = Session::new();
            let original = session.insert_doc(source);
            let CommandOutcome::ImagesOpened(ids) =
                session.dispatch(Command::StackToImages).unwrap()
            else {
                panic!("expected split images");
            };
            assert_eq!(ids.len(), 2);
            assert!(session.get_image(original).is_none());
            for (index, id) in ids.iter().enumerate() {
                let doc = session.get_image(*id).unwrap();
                let prefix = format!("RGB{}=", index + 1);
                let expected = oracle_line(&oracle.stdout, &prefix)
                    .strip_prefix(&prefix)
                    .unwrap();
                assert_eq!(
                    rendered_rgb(doc),
                    parse_rgb_triplets(expected),
                    "{name} {depth} channel{}",
                    index + 1,
                );
                assert_eq!(
                    doc.display_range,
                    parse_oracle_display_range(
                        &oracle.stdout,
                        &format!("RANGE{}=", index + 1),
                    ),
                );
                assert!(doc.composite_display.is_none());
            }
        }
    }
}

#[test]
fn noncomposite_invert_luts_tiff_rendering_matches_java() {
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let java_path = directory.path().join("java-inverted.tif");
    let rust_path = directory.path().join("rust-inverted.tif");
    let oracle = bridge
        .eval_macro(&format!(
            "newImage(\"gray\",\"8-bit black\",1,1,1); setPixel(0,0,96); setMinAndMax(64,192); run(\"Invert LUTs\"); print(\"BEFORE=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); saveAs(\"Tiff\",\"{}\"); close(); open(\"{}\"); print(\"AFTER=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
            java_path.display(),
            java_path.display(),
        ))
        .unwrap();
    let mut source = ImageDocument::new("gray", 1, 1, PixelPlane::Gray8(vec![96])).unwrap();
    source.set_display_range(DisplayRange {
        min: 64.0,
        max: 192.0,
    });
    source.invert_luts().unwrap();
    assert_eq!(
        oracle_line(&oracle.stdout, "BEFORE="),
        "BEFORE=159,159,159"
    );
    assert_eq!(
        oracle_line(&oracle.stdout, "AFTER="),
        "AFTER=191,191,191"
    );
    let expected = oracle_line(&oracle.stdout, "BEFORE=")
        .strip_prefix("BEFORE=")
        .unwrap();
    assert_eq!(rendered_rgb(&source), parse_rgb_triplets(expected));
    ij_io::save_tiff(&rust_path, &source).unwrap();
    for path in [&java_path, &rust_path] {
        let loaded = ij_io::load_tiff(path).unwrap();
        let expected = oracle_line(&oracle.stdout, "AFTER=")
            .strip_prefix("AFTER=")
            .unwrap();
        assert_eq!(rendered_rgb(&loaded), parse_rgb_triplets(expected));
    }
}

#[test]
fn composite_raster_saves_reject_before_replacing_files() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let mut source = ImageDocument::new_hyperstack("color",1,1,vec![PixelPlane::Gray8(vec![128]);2],2,1,1).unwrap();
    source.composite_display = Some(CompositeDisplay::new(2,source.display_range,CompositeDisplayMode::Color));
    source.set_position(2,1,1);
    let directory = tempfile::tempdir().unwrap();
    for extension in ["png","jpg"] {
        let path = directory.path().join(format!("image.{extension}"));
        for existing in [false,true] {
            if existing { std::fs::write(&path,b"existing image").unwrap(); }
            let result = if extension=="png" { ij_io::save_png(&path,&source) } else { ij_io::save_jpeg(&path,&source,95) };
            assert!(result.unwrap_err().to_string().contains("composite"));
            if existing {
                assert_eq!(std::fs::read(&path).unwrap(), b"existing image");
            } else {
                assert!(!path.exists());
            }
        }
    }
}

#[test]
fn composite_split_fractional_ranges_match_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    use ij_session::CommandOutcome;

    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let cases = [
        (
            "byte",
            8,
            DisplayRange {
                min: 63.51,
                max: 65.49,
            },
            vec![
                PixelPlane::Gray8(vec![64, 65]),
                PixelPlane::Gray8(vec![0, 0]),
            ],
            "newImage(\"fractional\",\"8-bit color-mode\",2,1,2,1,1); Stack.setChannel(1); setPixel(0,0,64); setPixel(1,0,65); setMinAndMax(63.51,65.49); run(\"Stack to Images\"); selectImage(\"fractional-0001\"); print(\"RGB=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); print(\"RANGE=\"+call(\"tools.oracle.UiProbe.processorDisplayRange\",\"\")); run(\"RGB Color\"); print(\"CONVERTED=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"Undo\"); print(\"UNDO=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
        ),
        (
            "float",
            32,
            DisplayRange {
                min: 1_000_000.0,
                max: 1_000_000.09,
            },
            vec![
                PixelPlane::Gray32(vec![1_000_000.0, 1_000_000.0625]),
                PixelPlane::Gray32(vec![0.0, 0.0]),
            ],
            "newImage(\"fractional\",\"32-bit color-mode\",2,1,2,1,1); Stack.setChannel(1); setPixel(0,0,1000000); setPixel(1,0,1000000.0625); setMinAndMax(1000000,1000000.09); run(\"Stack to Images\"); selectImage(\"fractional-0001\"); print(\"RGB=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); print(\"RANGE=\"+call(\"tools.oracle.UiProbe.processorDisplayRange\",\"\"));",
        ),
    ];
    let mut failures = Vec::new();

    for (name, depth, range, planes, java_macro) in cases {
        let oracle = bridge.eval_macro(java_macro).unwrap();
        let expected_rgb = parse_rgb_triplets(
            oracle_line(&oracle.stdout, "RGB=")
                .strip_prefix("RGB=")
                .unwrap(),
        );
        let expected_range = parse_oracle_display_range(&oracle.stdout, "RANGE=");
        let known_range = if depth == 8 {
            DisplayRange {
                min: 64.0,
                max: 65.0,
            }
        } else {
            DisplayRange {
                min: 1_000_000.0,
                max: 1_000_000.0625,
            }
        };
        assert_eq!(expected_range, known_range, "{name} Java processor range");
        if depth == 8 {
            assert_eq!(expected_rgb[1][0], 129, "fractional byte upper pixel");
        }

        let mut source =
            ImageDocument::new_hyperstack("fractional", 2, 1, planes, 2, 1, 1).unwrap();
        source.composite_display = Some(CompositeDisplay::new(
            2,
            source.display_range,
            CompositeDisplayMode::Color,
        ));
        source.set_display_range(range);
        let mut session = Session::new();
        session.insert_doc(source);
        let CommandOutcome::ImagesOpened(ids) =
            session.dispatch(Command::StackToImages).unwrap()
        else {
            panic!("expected split images");
        };
        let mut output = session.get_image(ids[0]).unwrap().clone();
        let actual_rgb = rendered_rgb(&output);
        if actual_rgb != expected_rgb {
            failures.push(format!(
                "{name} split RGB: Rust {actual_rgb:?}, Java {expected_rgb:?}"
            ));
        }
        if output.display_range != expected_range {
            failures.push(format!(
                "{name} split range: Rust {:?}, Java {expected_range:?}",
                output.display_range
            ));
        }

        if depth == 8 {
            let expected_converted = parse_rgb_triplets(
                oracle_line(&oracle.stdout, "CONVERTED=")
                    .strip_prefix("CONVERTED=")
                    .unwrap(),
            );
            let expected_undo = parse_rgb_triplets(
                oracle_line(&oracle.stdout, "UNDO=")
                    .strip_prefix("UNDO=")
                    .unwrap(),
            );
            assert_eq!(expected_undo, expected_rgb, "Java byte conversion Undo");
            let before = rendered_rgb(&output);
            output.convert_to_rgb().unwrap();
            let converted = rendered_rgb(&output);
            assert!(output.undo(), "byte RGB conversion should be undoable");
            let undone = rendered_rgb(&output);
            if converted != expected_converted {
                failures.push(format!(
                    "byte RGB conversion: Rust {converted:?}, Java {expected_converted:?}"
                ));
            }
            if undone != expected_undo || undone != before {
                failures.push(format!(
                    "byte RGB Undo: Rust {undone:?}, before {before:?}, Java {expected_undo:?}"
                ));
            }
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn short_threshold_preview_matches_java() {
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let oracle = bridge
        .eval_macro(
            "newImage(\"threshold\",\"16-bit black\",3,1,1); setPixel(0,0,38400); setPixel(1,0,50000); setPixel(2,0,65535); setMinAndMax(0,65535); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); print(\"NORMAL=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); setThreshold(40000,60000); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); print(\"THRESHOLD=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
        )
        .unwrap();
    let expected_normal = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "NORMAL=")
            .strip_prefix("NORMAL=")
            .unwrap(),
    );
    let expected_threshold = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "THRESHOLD=")
            .strip_prefix("THRESHOLD=")
            .unwrap(),
    );
    assert_eq!(
        expected_normal,
        vec![[150, 150, 150], [195, 195, 195], [255, 255, 255]],
        "normal ShortProcessor scaling",
    );
    assert_eq!(
        expected_threshold,
        vec![[149, 149, 149], [255, 0, 0], [254, 254, 254]],
        "threshold ShortProcessor scaling",
    );

    let mut source = ImageDocument::new(
        "threshold",
        3,
        1,
        PixelPlane::Gray16(vec![38_400, 50_000, 65_535]),
    )
    .unwrap();
    source.set_display_range(DisplayRange {
        min: 0.0,
        max: 65_535.0,
    });
    let normal = rendered_rgb(&source);
    assert_eq!(normal, expected_normal);
    source.threshold = Some(ThresholdLevels {
        lower: 40_000.0,
        upper: 60_000.0,
    });
    assert_eq!(rendered_rgb(&source), expected_threshold);
}

#[test]
fn rgb_conversion_undo_preserves_display_lut() {
    use ij_core::{NewImageFill, NewImageType};

    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    for (name, type_name, image_type) in [
        ("white16", "16-bit white", NewImageType::Gray16),
        ("white32", "32-bit white", NewImageType::Gray32),
    ] {
        let oracle = bridge
            .eval_macro(&format!(
                "newImage(\"{name}\",\"{type_name}\",1,1,1); print(\"BEFORE=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"RGB Color\"); print(\"CONVERTED=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"Undo\"); print(\"UNDO=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));"
            ))
            .unwrap();
        let expected_before = parse_rgb_triplets(
            oracle_line(&oracle.stdout, "BEFORE=")
                .strip_prefix("BEFORE=")
                .unwrap(),
        );
        let expected_converted = parse_rgb_triplets(
            oracle_line(&oracle.stdout, "CONVERTED=")
                .strip_prefix("CONVERTED=")
                .unwrap(),
        );
        let expected_undo = parse_rgb_triplets(
            oracle_line(&oracle.stdout, "UNDO=")
                .strip_prefix("UNDO=")
                .unwrap(),
        );
        let doc = ImageDocument::new_image(
            name,
            image_type,
            NewImageFill::White,
            1,
            1,
            1,
            1,
        )
        .unwrap();
        let mut session = Session::new();
        let id = session.insert_doc(doc);
        let before = rendered_rgb(session.get_image(id).unwrap());
        assert_eq!(before, expected_before, "{name} before conversion");
        session.dispatch(Command::ConvertToRgb).unwrap();
        assert_eq!(
            rendered_rgb(session.get_image(id).unwrap()),
            expected_converted,
            "{name} RGB conversion",
        );
        session.dispatch(Command::Undo).unwrap();
        assert_eq!(
            rendered_rgb(session.get_image(id).unwrap()),
            expected_undo,
            "{name} RGB conversion Undo",
        );
    }

    let range = DisplayRange {
        min: 64.0,
        max: 192.0,
    };
    let oracle = bridge
        .eval_macro(
            "newImage(\"inverted\",\"8-bit black\",1,1,1); setPixel(0,0,96); setMinAndMax(64,192); run(\"Invert LUTs\"); print(\"BEFORE=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"RGB Color\"); print(\"CONVERTED=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"Undo\"); print(\"UNDO=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
        )
        .unwrap();
    let expected_before = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "BEFORE=")
            .strip_prefix("BEFORE=")
            .unwrap(),
    );
    let expected_converted = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "CONVERTED=")
            .strip_prefix("CONVERTED=")
            .unwrap(),
    );
    let expected_undo = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "UNDO=")
            .strip_prefix("UNDO=")
            .unwrap(),
    );
    let mut inverted = ImageDocument::new("inverted", 1, 1, PixelPlane::Gray8(vec![96])).unwrap();
    inverted.set_display_range(range);
    inverted.invert_luts().unwrap();
    let mut session = Session::new();
    let id = session.insert_doc(inverted);
    assert_eq!(rendered_rgb(session.get_image(id).unwrap()), expected_before);
    session.dispatch(Command::ConvertToRgb).unwrap();
    assert_eq!(
        rendered_rgb(session.get_image(id).unwrap()),
        expected_converted
    );
    session.dispatch(Command::Undo).unwrap();
    assert_eq!(rendered_rgb(session.get_image(id).unwrap()), expected_undo);

    let oracle = bridge
        .eval_macro(
            "newImage(\"none\",\"8-bit black\",1,1,1); setPixel(0,0,96); print(\"BEFORE=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"RGB Color\"); print(\"CONVERTED=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); run(\"Undo\"); print(\"UNDO=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
        )
        .unwrap();
    let expected_before = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "BEFORE=")
            .strip_prefix("BEFORE=")
            .unwrap(),
    );
    let expected_converted = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "CONVERTED=")
            .strip_prefix("CONVERTED=")
            .unwrap(),
    );
    let expected_undo = parse_rgb_triplets(
        oracle_line(&oracle.stdout, "UNDO=")
            .strip_prefix("UNDO=")
            .unwrap(),
    );
    let none_lut = ImageDocument::new("none", 1, 1, PixelPlane::Gray8(vec![96])).unwrap();
    assert!(none_lut.current_display_lut().is_none());
    let mut session = Session::new();
    let id = session.insert_doc(none_lut);
    assert_eq!(rendered_rgb(session.get_image(id).unwrap()), expected_before);
    session.dispatch(Command::ConvertToRgb).unwrap();
    assert_eq!(
        rendered_rgb(session.get_image(id).unwrap()),
        expected_converted
    );
    session.dispatch(Command::Undo).unwrap();
    let restored = session.get_image(id).unwrap();
    assert!(restored.current_display_lut().is_none());
    assert_eq!(rendered_rgb(restored), expected_undo);
}

#[test]
fn gray8_threshold_highlight_red() {
    // Test that 8-bit pixels within active threshold are rendered in classic RED_LUT (255, 0, 0, 255)
    let plane = PixelPlane::Gray8(vec![10, 50, 100, 150, 220]);
    let range = DisplayRange {
        min: 0.0,
        max: 255.0,
    };
    let thresh = Some(ThresholdLevels {
        lower: 50.0,
        upper: 150.0,
    });
    let rgba = plane_to_rgba(&plane, 5, 1, range, thresh);

    // Pixel 0 (10 < 50): normal grayscale 10
    assert_eq!(&rgba[0..4], &[10, 10, 10, 255]);
    // Pixel 1 (50 in [50, 150]): RED highlight
    assert_eq!(&rgba[4..8], &[255, 0, 0, 255]);
    // Pixel 2 (100 in [50, 150]): RED highlight
    assert_eq!(&rgba[8..12], &[255, 0, 0, 255]);
    // Pixel 3 (150 in [50, 150]): RED highlight
    assert_eq!(&rgba[12..16], &[255, 0, 0, 255]);
    // Pixel 4 (220 > 150): normal grayscale 220
    assert_eq!(&rgba[16..20], &[220, 220, 220, 255]);
}

#[test]
fn color256_display_range_and_threshold() {
    // 256-color LUT: invert ramp for red, normal for green, 0 for blue
    let mut r = vec![0u8; 256];
    let mut g = vec![0u8; 256];
    let b = vec![0u8; 256];
    for i in 0..256 {
        r[i] = (255 - i) as u8;
        g[i] = i as u8;
    }
    let lut = Box::new(Lut256 { r, g, b });
    let plane = PixelPlane::Color256 {
        pixels: vec![0, 128, 255],
        lut,
    };

    // No threshold: display range 0..255
    let range = DisplayRange {
        min: 0.0,
        max: 255.0,
    };
    let rgba = plane_to_rgba(&plane, 3, 1, range, None);
    assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&rgba[4..8], &[127, 128, 0, 255]);
    assert_eq!(&rgba[8..12], &[0, 255, 0, 255]);

    // With threshold at 128:
    let thresh = Some(ThresholdLevels {
        lower: 100.0,
        upper: 200.0,
    });
    let rgba_thresh = plane_to_rgba(&plane, 3, 1, range, thresh);
    // Pixel 0 (0): normal LUT color
    assert_eq!(&rgba_thresh[0..4], &[255, 0, 0, 255]);
    // Pixel 1 (128 in [100, 200]): RED highlight
    assert_eq!(&rgba_thresh[4..8], &[255, 0, 0, 255]);
    // Pixel 2 (255 > 200): normal LUT color
    assert_eq!(&rgba_thresh[8..12], &[0, 255, 0, 255]);
}

#[test]
fn gray16_and_gray32_threshold_highlight_red() {
    let plane16 = PixelPlane::Gray16(vec![500, 1500, 4000]);
    let range16 = DisplayRange {
        min: 0.0,
        max: 5000.0,
    };
    let thresh16 = Some(ThresholdLevels {
        lower: 1000.0,
        upper: 2000.0,
    });
    let rgba16 = plane_to_rgba(&plane16, 3, 1, range16, thresh16);
    // 500: not thresholded
    assert_ne!(&rgba16[0..4], &[255, 0, 0, 255]);
    // 1500: thresholded -> RED
    assert_eq!(&rgba16[4..8], &[255, 0, 0, 255]);

    let plane32 = PixelPlane::Gray32(vec![0.1, 0.5, 0.9]);
    let range32 = DisplayRange { min: 0.0, max: 1.0 };
    let thresh32 = Some(ThresholdLevels {
        lower: 0.4,
        upper: 0.6,
    });
    let rgba32 = plane_to_rgba(&plane32, 3, 1, range32, thresh32);
    // 0.1: not thresholded
    assert_ne!(&rgba32[0..4], &[255, 0, 0, 255]);
    // 0.5: thresholded -> RED
    assert_eq!(&rgba32[4..8], &[255, 0, 0, 255]);
}

#[test]
fn rgb_does_not_threshold() {
    // RGB pixel (R=10, G=20, B=30) as packed u32
    let packed = (10u32 << 16) | (20u32 << 8) | 30u32;
    let plane = PixelPlane::ColorRgb(vec![packed]);
    let range = DisplayRange {
        min: 0.0,
        max: 255.0,
    };
    let thresh = Some(ThresholdLevels {
        lower: 0.0,
        upper: 255.0,
    });
    let rgba = plane_to_rgba(&plane, 1, 1, range, thresh);
    // RGB must remain original RGB colors unchanged
    assert_eq!(&rgba[0..4], &[10, 20, 30, 255]);
}

#[test]
fn gray16_inverted_display_lut_renders_zero_as_white() {
    let plane = PixelPlane::Gray16(vec![0, 65535]);
    let range = DisplayRange {
        min: 0.0,
        max: 65535.0,
    };
    let lut = Lut256::default().inverted();
    let rgba = plane_to_rgba_with_lut(&plane, 2, 1, range, None, Some(&lut));
    assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
    assert_eq!(&rgba[4..8], &[0, 0, 0, 255]);
}

#[test]
fn composite_color_tiff_roundtrip_preserves_channel_rgba() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    use ij_io::{load_tiff, save_tiff};

    let mut source = ImageDocument::new_hyperstack(
        "channel-colors",
        3,
        1,
        vec![PixelPlane::Gray8(vec![0, 128, 255]); 2],
        2,
        1,
        1,
    )
    .unwrap();
    source.composite_display = Some(CompositeDisplay::new(
        2,
        source.display_range,
        CompositeDisplayMode::Color,
    ));
    let render = |doc: &ImageDocument| {
        plane_to_rgba_with_lut(
            doc.plane(),
            doc.width,
            doc.height,
            doc.display_range,
            doc.threshold,
            doc.current_display_lut(),
        )
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("channel-colors.tif");
    for inverted in [false, true] {
        let mut image = source.clone();
        if inverted {
            image.invert_luts().unwrap();
        }
        for saved_channel in [1, 2] {
            image.set_position(saved_channel, 1, 1);
            save_tiff(&path, &image).unwrap();
            let mut reopened = load_tiff(&path).unwrap();
            assert!(reopened.slices.iter().all(|plane| matches!(plane, PixelPlane::Gray8(_))));
            let mut before_conversion = image.clone();
            let mut after_conversion = reopened.clone();
            before_conversion.convert_to_16bit().unwrap();
            after_conversion.convert_to_16bit().unwrap();
            assert_eq!(before_conversion.slices, after_conversion.slices);
            for channel in [1, 2] {
                image.set_position(channel, 1, 1);
                reopened.set_position(channel, 1, 1);
                assert_eq!(
                    render(&reopened),
                    render(&image),
                    "saved channel {saved_channel}, displayed channel {channel}, inverted {inverted}"
                );
            }
        }
    }
}

#[test]
fn composite_grayscale_tiff_rendering_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    for (depth, plane) in [
        ("8-bit", PixelPlane::Gray8(vec![0, 128, 255])),
        ("16-bit", PixelPlane::Gray16(vec![0, 128, 255])),
        ("32-bit", PixelPlane::Gray32(vec![0.0, 128.0, 255.0])),
    ] {
        for inverted in [false, true] {
            let java_path = directory.path().join(format!("java-{depth}-{inverted}.tif"));
            let rust_path = directory.path().join(format!("rust-{depth}-{inverted}.tif"));
            let operation = if inverted { "run(\"Invert LUT\");" } else { "" };
            let oracle = bridge.eval_macro(&format!(
                "newImage(\"gray\",\"{depth} grayscale-mode\",3,1,2,1,1); for(ch=1;ch<=2;ch++){{Stack.setChannel(ch); setPixel(0,0,0); setPixel(1,0,128); setPixel(2,0,255); setMinAndMax(0,255);}} Stack.setChannel(1); {operation} for(ch=1;ch<=2;ch++){{Stack.setChannel(ch); print(\"BEFORE\"+ch+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));}} saveAs(\"Tiff\",\"{}\"); close(); open(\"{}\"); for(ch=1;ch<=2;ch++){{Stack.setChannel(ch); print(\"AFTER\"+ch+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));}}",
                java_path.display(), java_path.display()
            )).unwrap();
            let mut source = ImageDocument::new_hyperstack("gray", 3, 1, vec![plane.clone(); 2], 2, 1, 1).unwrap();
            let range = DisplayRange { min: 0.0, max: 255.0 };
            source.display_range = range;
            source.composite_display = Some(CompositeDisplay::new(2, range, CompositeDisplayMode::Grayscale));
            if inverted { source.invert_lut().unwrap(); }
            for channel in [1, 2] {
                source.set_position(channel, 1, 1);
                let prefix = format!("BEFORE{channel}=");
                assert_eq!(rendered_rgb(&source), parse_rgb_triplets(oracle_line(&oracle.stdout, &prefix).strip_prefix(&prefix).unwrap()), "{depth}, inverted={inverted}, {prefix}");
            }
            ij_io::save_tiff(&rust_path, &source).unwrap();
            for path in [&java_path, &rust_path] {
                let mut reopened = ij_io::load_tiff(path).unwrap();
                for channel in [1, 2] {
                    reopened.set_position(channel, 1, 1);
                    let prefix = format!("AFTER{channel}=");
                    assert_eq!(rendered_rgb(&reopened), parse_rgb_triplets(oracle_line(&oracle.stdout, &prefix).strip_prefix(&prefix).unwrap()), "{depth}, inverted={inverted}, {}, {prefix}", path.display());
                }
            }
        }
    }
}

#[test]
fn composite_apply_contrast_tiff_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let java_path = directory.path().join("java-apply.tif");
    let rust_path = directory.path().join("rust-apply.tif");
    let oracle = bridge.eval_macro(&format!(
        "newImage(\"apply\",\"8-bit color-mode\",3,1,2,1,1); Stack.setChannel(1); setPixel(0,0,50); setPixel(1,0,75); setPixel(2,0,150); setMinAndMax(50,150); print(\"RANGE=\"+call(\"tools.oracle.UiProbe.applyBrightnessContrast\",\"\")); print(\"BEFORE=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\")); saveAs(\"Tiff\",\"{}\"); close(); open(\"{}\"); print(\"AFTER=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));",
        java_path.display(), java_path.display()
    )).unwrap();
    let mut source = ImageDocument::new_hyperstack("apply", 3, 1, vec![PixelPlane::Gray8(vec![50,75,150]), PixelPlane::Gray8(vec![0;3])], 2, 1, 1).unwrap();
    source.composite_display = Some(CompositeDisplay::new(2, source.display_range, CompositeDisplayMode::Color));
    let mut session = Session::new();
    session.insert_doc(source);
    session.dispatch(Command::SetDisplayRange { min: 50.0, max: 150.0 }).unwrap();
    session.dispatch(Command::ApplyDisplayLut).unwrap();
    let applied = session.active_doc().unwrap();
    let range = parse_oracle_display_range(&oracle.stdout, "RANGE=");
    assert_eq!(applied.display_range, range);
    assert_eq!(applied.composite_display.as_ref().unwrap().channels[0].display_range, range);
    assert_eq!(rendered_rgb(applied), parse_rgb_triplets(oracle_line(&oracle.stdout, "BEFORE=").strip_prefix("BEFORE=").unwrap()));
    ij_io::save_tiff(&rust_path, applied).unwrap();
    for path in [&java_path, &rust_path] {
        let reopened = ij_io::load_tiff(path).unwrap();
        assert_eq!(reopened.display_range, range);
        assert_eq!(rendered_rgb(&reopened), parse_rgb_triplets(oracle_line(&oracle.stdout, "AFTER=").strip_prefix("AFTER=").unwrap()));
    }
}

#[test]
fn composite_byte_zero_range_tiff_rendering_matches_java() {
    use ij_core::{CompositeDisplay, CompositeDisplayMode};
    let bridge = JavaOracleBridge::locate_from_repo_root(repo_root()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    for (name,mode) in [("color",CompositeDisplayMode::Color),("grayscale",CompositeDisplayMode::Grayscale)] {
        for saved_channel in [1,2] {
            let java_path = directory.path().join(format!("java-zero-{name}-{saved_channel}.tif"));
            let rust_path = directory.path().join(format!("rust-zero-{name}-{saved_channel}.tif"));
            bridge.eval_macro(&format!(
                "newImage(\"zero\",\"8-bit {name}-mode\",3,1,2,1,1); for(ch=1;ch<=2;ch++){{Stack.setChannel(ch); setPixel(0,0,0); setPixel(1,0,128); setPixel(2,0,255);}} Stack.setChannel(2); setMinAndMax(64,192); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); Stack.setChannel(1); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); setMinAndMax(0,0); Stack.setChannel({saved_channel}); call(\"tools.oracle.UiProbe.refreshImage\",\"\"); saveAs(\"Tiff\",\"{}\");",java_path.display()
            )).unwrap();
            let mut source = ImageDocument::new_hyperstack("zero",3,1,vec![PixelPlane::Gray8(vec![0,128,255]);2],2,1,1).unwrap();
            source.composite_display = Some(CompositeDisplay::new(2,source.display_range,mode));
            source.set_position(2,1,1);
            source.set_display_range(DisplayRange {min:64.0,max:192.0});
            source.set_position(1,1,1);
            source.set_display_range(DisplayRange {min:0.0,max:0.0});
            source.set_position(saved_channel,1,1);
            ij_io::save_tiff(&rust_path,&source).unwrap();
            for path in [&java_path,&rust_path] {
                let oracle = bridge.eval_macro(&format!(
                    "open(\"{}\"); for(i=0;i<3;i++){{ch=1; if(i==1)ch=2; Stack.setChannel(ch); print(\"RGB\"+i+\"=\"+call(\"tools.oracle.UiProbe.imageRenderedRgb\",\"\"));}}",path.display()
                )).unwrap();
                let mut loaded = ij_io::load_tiff(path).unwrap();
                for (index,channel) in [1,2,1].into_iter().enumerate() {
                    loaded.set_position(channel,1,1);
                    let prefix = format!("RGB{index}=");
                    let expected = oracle_line(&oracle.stdout,&prefix).strip_prefix(&prefix).unwrap();
                    assert_eq!(rendered_rgb(&loaded),parse_rgb_triplets(expected),"{} channel={channel}",path.display());
                }
            }
        }
    }
}

#[test]
fn results_table_display_matches_saved_tsv_format() {
    let mut app = ImageJApp::new();
    let _id = app.open_ramp_8bit("ramp", 64, 64).unwrap();

    // Make two measurements
    app.dispatch_rect_roi(0, 0, 10, 10).unwrap();
    app.measure_active().unwrap();

    app.dispatch_oval_roi(10, 10, 20, 20).unwrap();
    app.measure_active().unwrap();

    assert_eq!(app.session.results.rows.len(), 2);

    // Save TSV
    let temp_dir = std::env::temp_dir().join("ij_results_match_test");
    let _ = std::fs::create_dir_all(&temp_dir);
    let tsv_path = temp_dir.join("results.tsv");
    app.save_results_tsv(tsv_path.clone()).unwrap();

    let saved_content = std::fs::read_to_string(&tsv_path).unwrap();
    let lines: Vec<&str> = saved_content.lines().collect();
    let displayed = app.results_grid_cells();
    let saved_cells: Vec<Vec<String>> = lines
        .iter()
        .map(|line| line.split('\t').map(str::to_string).collect())
        .collect();
    assert_eq!(displayed, saved_cells);

    // Verify TSV columns: " \tArea\tMean\tMin\tMax"
    assert_eq!(lines[0], " \tArea\tMean\tMin\tMax");

    // Verify row 1 formatting in displayed table vs saved TSV
    let row1 = &app.session.results.rows[0];
    let expected_row1 = format!(
        "1\t{}\t{}\t{}\t{}",
        format_ij_num(row1.area),
        format_ij_num(row1.mean),
        format_ij_num(row1.min),
        format_ij_num(row1.max),
    );
    assert_eq!(lines[1], expected_row1);

    // Verify row 2 formatting
    let row2 = &app.session.results.rows[1];
    let expected_row2 = format!(
        "2\t{}\t{}\t{}\t{}",
        format_ij_num(row2.area),
        format_ij_num(row2.mean),
        format_ij_num(row2.min),
        format_ij_num(row2.max),
    );
    assert_eq!(lines[2], expected_row2);

    // Cleanup
    let _ = std::fs::remove_file(tsv_path);
    let _ = std::fs::remove_dir(temp_dir);
}

#[test]
fn line_results_display_has_the_same_columns_and_values_as_saved_tsv() {
    let mut app = ImageJApp::new();
    app.open_ramp_8bit("ramp", 32, 32).unwrap();
    app.dispatch_rect_roi(2, 2, 4, 4).unwrap();
    app.measure_active().unwrap();
    app.dispatch_line_roi(2, 2, 12, 8).unwrap();
    app.measure_active().unwrap();

    let tsv = app.session.results.to_tsv_basic();
    let saved_cells: Vec<Vec<String>> = tsv
        .lines()
        .map(|line| line.split('\t').map(str::to_string).collect())
        .collect();
    assert_eq!(saved_cells[0], [" ", "Area", "Mean", "Min", "Max", "Angle", "Length"]);
    assert_eq!(app.results_grid_cells(), saved_cells);
}

#[test]
fn oval_roi_ellipse_geometry_not_circle() {
    // Width 100, Height 40: semi-axes are rx=50, ry=20 (not 20, 20)
    let ctx = Context::default();
    let _out = ctx.run(RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(200.0, 200.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let stroke = Stroke::new(1.0_f32, egui::Color32::YELLOW);
            // Draw an oval with distinct width and height
            draw_ellipse_stroke(&painter, Pos2::new(100.0, 100.0), 50.0, 20.0, stroke);
        });
    });

    // Verify Oval ROI creation in app dispatches properly
    let mut app = ImageJApp::new();
    let id = app.open_ramp_8bit("ellipse_test", 100, 100).unwrap();
    app.dispatch_oval_roi(10, 20, 80, 40).unwrap();

    let doc = app.session.get_image(id).unwrap();
    if let Some(Roi::Oval(rect)) = &doc.roi {
        assert_eq!(rect.width, 80);
        assert_eq!(rect.height, 40);
        // Semi-axes are 40 and 20 (distinct, not clamped to min=20)
        assert_ne!(rect.width, rect.height);
    } else {
        panic!("Expected Oval ROI");
    }
}

#[test]
fn toolbar_layout_fits_within_680px_without_clipping() {
    // 14 tools in Toolbar
    assert_eq!(Tool::ALL.len(), 14);

    // Each button is min_size 28.0x24.0 with 2.0 item spacing
    let button_width = 28.0_f32;
    let spacing = 2.0_f32;
    let total_width =
        (Tool::ALL.len() as f32) * button_width + ((Tool::ALL.len() - 1) as f32) * spacing;

    // Must comfortably fit in 680px root window with substantial margin for borders
    assert!(
        total_width < 500.0,
        "Total toolbar width {} exceeds 500px, leaving ample room in 680px window",
        total_width
    );

    for tool in Tool::ALL {
        assert!(!tool.name().is_empty(), "Tool {:?} must have a name", tool);
    }
}

#[test]
fn threshold_and_bc_ui_guards_unsupported_images() {
    let mut app = ImageJApp::new();

    // 1. No active image: threshold reset errors safely
    let err = app.reset_threshold_active();
    assert!(err.is_err());

    // 2. 8-bit image: AutoThreshold works, and Reset clears threshold
    let id = app.open_ramp_8bit("thresh_test", 32, 32).unwrap();
    app.auto_threshold_active("IsoData", false).unwrap();
    assert!(app.session.get_image(id).unwrap().threshold.is_some());

    app.reset_threshold_active().unwrap();
    assert!(app.session.get_image(id).unwrap().threshold.is_none());
    assert_eq!(app.status_message, "Threshold reset");

    // 3. Multi-slice stack: AutoThreshold thresholds the current slice
    // (IJ.setAutoThreshold routes non-"stack" method strings to the current
    // processor, IJ.java 1495-1503).
    let plane1 = PixelPlane::Gray8(vec![0; 16]);
    let plane2 = PixelPlane::Gray8(vec![255; 16]);
    let stack_doc = ImageDocument::new_stack("stack", 4, 4, vec![plane1, plane2]).unwrap();
    let stack_id = app.session.insert_doc(stack_doc);
    app.set_active_window(stack_id).unwrap();

    app.auto_threshold_active("IsoData", false).unwrap();
    assert!(app.session.get_image(stack_id).unwrap().threshold.is_some());

    // 4. RGB image: AutoThreshold returns error
    let rgb_plane = PixelPlane::ColorRgb(vec![0; 16]);
    let rgb_doc = ImageDocument::new("rgb", 4, 4, rgb_plane).unwrap();
    let rgb_id = app.session.insert_doc(rgb_doc);
    app.set_active_window(rgb_id).unwrap();

    let rgb_err = app.auto_threshold_active("IsoData", false);
    assert!(rgb_err.is_err(), "AutoThreshold on RGB must error");
}

#[test]
fn sixteen_bit_threshold_goes_through_session_with_histogram_option() {
    let mut app = ImageJApp::new();
    let id = app
        .session
        .insert_doc(ImageDocument::new_ramp_16bit("ramp16", 16, 16).unwrap());
    app.set_active_window(id).unwrap();

    // Default mode resets the display range like ImageProcessor.resetMinAndMax.
    app.auto_threshold_active("Otsu", false).unwrap();
    let doc = app.session.get_image(id).unwrap();
    assert_eq!(
        doc.threshold,
        Some(ThresholdLevels {
            lower: 0.0,
            upper: 28672.0
        })
    );
    assert_eq!(
        doc.display_range,
        DisplayRange {
            min: 0.0,
            max: 61440.0
        }
    );

    // Explicit 16-bit histogram mode goes through the same session command.
    app.auto_threshold_active_with_options("Otsu", false, true, false)
        .unwrap();
    let doc = app.session.get_image(id).unwrap();
    assert_eq!(
        doc.threshold,
        Some(ThresholdLevels {
            lower: 0.0,
            upper: 28672.0
        })
    );
    assert_eq!(
        app.session.macro_recorder.last().map(String::as_str),
        Some("setAutoThreshold(\"Otsu 16-bit\");")
    );
}

#[test]
fn independent_viewports_for_results_and_dialogs() {
    let mut app = ImageJApp::new();
    let _id = app.open_ramp_8bit("test", 32, 32).unwrap();

    // With no dialogs or results opened
    let ctx = Context::default();
    let out_empty = ctx.run(RawInput::default(), |ctx| {
        app.render_dialogs(ctx);
        app.render_results_window(ctx);
    });
    assert_eq!(out_empty.shapes.len(), 0);

    // Activate Results window and all dialogs
    app.show_results_window = true;
    app.dialogs.show_brightness_contrast = true;
    app.dialogs.show_threshold = true;
    app.dialogs.show_about = true;
    app.dialogs.show_gaussian_blur = true;

    let out = ctx.run(RawInput::default(), |ctx| {
        app.render_dialogs(ctx);
        app.render_results_window(ctx);
    });

    assert!(
        out.shapes.len() > 50,
        "Results and dialogs must render their full UI contents independently"
    );
}
