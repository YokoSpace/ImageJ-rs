use ij_app::ImageJApp;
use ij_session::Command;
use std::fs;

#[test]
fn results_save_error_identifies_the_target_and_os_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("Measurements.tsv");
    let mut app = ImageJApp::new();
    app.open_ramp_8bit("measurement", 16, 16).unwrap();
    app.session.dispatch(Command::Measure).unwrap();
    let table = app.session.results.to_tsv();

    let err = app.save_results_tsv(path.clone()).unwrap_err();
    let ij_session::SessionError::File(cause) = err else {
        panic!("expected an OS write error, got {err:?}");
    };
    assert_eq!(cause.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(
        app.dialogs.last_error.take().unwrap(),
        format!(
            "Failed to save results \"{}\": file error: {cause}",
            path.display()
        )
    );
    assert_eq!(
        app.status_message,
        format!("Save results failed: file error: {cause}")
    );
    assert_eq!(app.session.results.to_tsv(), table);
    fs::create_dir(path.parent().unwrap()).unwrap();
    app.save_results_tsv(path.clone()).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), table);
}

#[test]
fn results_retry_publishes_complete_table_without_truncating_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Results.tsv");
    let old = dir.path().join("previous.tsv");
    let mut app = ImageJApp::new();
    app.open_ramp_8bit("measurement", 16, 16).unwrap();
    app.dispatch_rect_roi(2, 3, 8, 6).unwrap();
    app.session.dispatch(Command::Measure).unwrap();
    let before = app.session.macro_recorder.clone();
    let table = app.session.results.to_tsv();
    // ImageJ 1.54u ResultsTable.saveAs uses headings followed by numbered rows.
    assert_eq!(table, " \tArea\tMean\tMin\tMax\n1\t48\t88\t32\t144\n");

    fs::create_dir(&path).unwrap();
    assert!(app.save_results_tsv(path.clone()).is_err());
    assert!(path.is_dir());
    let message = app.dialogs.last_error.take().unwrap();
    assert!(message.contains("Failed to save results"), "{message}");
    assert!(!message.contains("TIFF"), "{message}");
    assert_eq!(app.session.results.to_tsv(), table);
    assert_eq!(app.session.macro_recorder, before);
    fs::remove_dir(&path).unwrap();

    app.save_results_tsv(path.clone()).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), table);
    // A second name for the old inode makes an in-place truncate observable.
    fs::hard_link(&path, &old).unwrap();
    app.session.dispatch(Command::Measure).unwrap();
    let count = app.session.macro_recorder.len();
    app.save_results_tsv(path.clone()).unwrap();
    assert_eq!(fs::read_to_string(old).unwrap(), table);
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved, format!("{table}2\t48\t88\t32\t144\n"));
    assert_eq!(app.session.results.to_tsv(), saved);
    assert_eq!(app.session.macro_recorder.len(), count + 1);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}
