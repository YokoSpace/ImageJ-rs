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

#[test]
fn batch_preserves_identity_order_results_and_active_selection() {
    let bridge = JavaOracleBridge::locate_from_repo_root("../..").unwrap();
    let a = ImageDocument::new("a", 2, 2, PixelPlane::Gray8(vec![1; 4])).unwrap();
    let b = ImageDocument::new("b", 2, 2, PixelPlane::Gray8(vec![2; 4])).unwrap();
    let inputs = [(91, &a), (17, &b)];
    let result = bridge
        .run_trusted_batch(
            &inputs,
            Some(91),
            r#"
        print(getTitle()+" "+getArgument());
        selectImage("b"); run("Invert"); rename("renamed");
        selectImage("a"); run("Duplicate...", "title=copy");
        newImage("last","8-bit black",2,2,1);
        selectImage("a"); close(); selectImage("copy");
        setResult("custom",0,42); setResult("note",0,"text");
        return "finished";
    "#,
            "日本語",
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(
        result
            .windows
            .iter()
            .map(|w| (w.input_id, w.image.title.as_str()))
            .collect::<Vec<_>>(),
        [(Some(17), "renamed"), (None, "copy"), (None, "last")]
    );
    assert_eq!(result.windows[1].unique_name.as_deref(), Some("true"));
    assert_eq!(result.active, Some(1));
    assert_eq!(
        result.windows[0].image.plane(),
        &PixelPlane::Gray8(vec![253; 4])
    );
    assert_eq!(result.windows[1].image.plane(), a.plane());
    assert_eq!(result.log.trim(), "a 日本語");
    assert_eq!(result.return_value, "finished");
    assert_eq!(result.results_tsv, " \tcustom\tnote\n1\t42\ttext\n");
}

#[test]
fn batch_failure_discards_partial_windows_and_results() {
    let bridge = JavaOracleBridge::locate_from_repo_root("../..").unwrap();
    let a = ImageDocument::new("a", 2, 2, PixelPlane::Gray8(vec![1; 4])).unwrap();
    let before = a.clone();
    let token = CancellationToken::new();
    let inputs = [(9, &a)];
    assert!(matches!(
        bridge.run_trusted_batch(
            &inputs,
            Some(9),
            r#"run("Invert"); setResult("x",0,1); exit();"#,
            "",
            &token
        ),
        Err(ij_bridge::BridgeError::MacroAborted { .. })
    ));
    token.cancel();
    assert!(matches!(
        bridge.run_trusted_batch(&inputs, Some(9), "run(\"Invert\");", "", &token),
        Err(ij_bridge::BridgeError::Plugin(
            ij_bridge::PluginBridgeError::Cancelled
        ))
    ));
    assert_eq!(a, before);
    let out = bridge
        .run_trusted_batch(&inputs, Some(9), "close();", "", &CancellationToken::new())
        .unwrap();
    assert!(out.windows.is_empty() && out.active.is_none() && out.results_tsv.is_empty());
}

#[test]
fn cancelled_batch_does_not_publish_intermediate_edits() {
    use ij_bridge::{BridgeError, PluginBridgeError};
    use std::time::{Duration, Instant};
    let bridge = JavaOracleBridge::locate_from_repo_root("../..").unwrap();
    let doc = ImageDocument::new("source", 2, 2, PixelPlane::Gray8(vec![1; 4])).unwrap();
    let before = doc.clone();
    let token = CancellationToken::new();
    let stop = token.clone();
    let marker = tempfile::tempdir().unwrap();
    let path = marker.path().join("started");
    let code = format!(
        r#"run("Invert"); setResult("custom",0,42); newImage("new","8-bit black",2,2,1); File.saveString("ready","{}"); wait(30000);"#,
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
    let result = bridge.run_trusted_batch(&[(1, &doc)], Some(1), &code, "", &token);
    worker.join().unwrap();
    assert!(matches!(
        result,
        Err(BridgeError::Plugin(PluginBridgeError::Cancelled))
    ));
    assert!(start.elapsed() < Duration::from_secs(15));
    assert_eq!(doc, before);
}
