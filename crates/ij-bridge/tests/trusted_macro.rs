use ij_bridge::{JavaOracleBridge, plugin::CancellationToken};
use ij_core::{ImageDocument, PixelPlane};

#[test]
fn trusted_macro_collects_after_return() {
    let bridge = JavaOracleBridge::locate_from_repo_root("../..").unwrap();
    let doc = ImageDocument::new("source", 2, 2, PixelPlane::Gray8(vec![0, 1, 127, 255])).unwrap();
    let expected = bridge
        .run_macro_on_image(&doc, r#"run("Invert");"#)
        .unwrap()
        .output_image
        .unwrap();
    let out = bridge
        .run_trusted_macro(
            &doc,
            r#"run("Invert"); return "done";"#,
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(out.output_image.unwrap().plane(), expected.plane());
    assert_eq!(out.stdout, "done");
}

#[test]
fn abort_and_cancel_leave_input_intact_and_allow_rerun() {
    use ij_bridge::{BridgeError, PluginBridgeError};
    use std::time::{Duration, Instant};
    let bridge = JavaOracleBridge::locate_from_repo_root("../..").unwrap();
    let doc = ImageDocument::new("source", 2, 2, PixelPlane::Gray8(vec![0, 1, 127, 255])).unwrap();
    let before = doc.clone();
    for code in [
        r#"run("Invert"); exit();"#,
        r#"run("Invert"); undefinedFunction();"#,
    ] {
        assert!(matches!(
            bridge.run_trusted_macro(&doc, code, &CancellationToken::new()),
            Err(BridgeError::MacroAborted { .. })
        ));
    }
    let token = CancellationToken::new();
    let stop = token.clone();
    let marker = tempfile::tempdir().unwrap();
    let path = marker.path().join("started");
    let code = format!(
        r#"File.saveString("ready","{}"); wait(30000);"#,
        path.display()
    );
    let start = Instant::now();
    let worker = std::thread::spawn(move || {
        while !path.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.cancel();
        assert!(path.exists());
    });
    let result = bridge.run_trusted_macro(&doc, &code, &token);
    worker.join().unwrap();
    assert!(matches!(
        result,
        Err(BridgeError::Plugin(PluginBridgeError::Cancelled))
    ));
    assert!(start.elapsed() < Duration::from_secs(15));
    assert_eq!(doc, before);
    assert_eq!(
        bridge
            .run_trusted_macro(&doc, "run(\"Invert\");", &CancellationToken::new())
            .unwrap()
            .output_image
            .unwrap()
            .plane(),
        &PixelPlane::Gray8(vec![255, 254, 128, 0])
    );
}
