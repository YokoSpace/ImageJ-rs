use ij_app::{
    action::{MenuKind, MENU_TREE},
    app::ImageJApp,
};
use ij_core::{ImageDocument, PixelPlane};
#[test]
fn fft_menu_keeps_coefficients_by_image_id() {
    let MenuKind::Submenu(process) = MENU_TREE
        .iter()
        .find(|m| m.label == "Process")
        .unwrap()
        .kind
    else {
        panic!()
    };
    let MenuKind::Submenu(fft) = process.iter().find(|m| m.label == "FFT").unwrap().kind else {
        panic!()
    };
    let action = |label| {
        let MenuKind::Item(a) = fft.iter().find(|m| m.label == label).unwrap().kind else {
            panic!()
        };
        a
    };
    let mut app = ImageJApp::new();
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| {
        let mut ids = vec![];
        for value in [13, 92] {
            app.session.insert_doc(
                ImageDocument::new("same", 5, 3, PixelPlane::Gray8(vec![value; 15])).unwrap(),
            );
            app.perform(action("FFT"), ctx);
            assert_eq!(app.session.active_doc().unwrap().width, 8);
            app.session.active_doc_mut().unwrap().title = "same spectrum".into();
            ids.push(app.session.active_image_id().unwrap());
        }
        for (id, value) in ids.into_iter().zip([13, 92]) {
            app.session.set_active_image(id).unwrap();
            app.perform(action("Inverse FFT"), ctx);
            let inv = app.session.active_doc().unwrap();
            assert_eq!(inv.title, "Inverse FFT of same spectrum");
            assert_eq!(inv.plane(), &PixelPlane::Gray8(vec![value; 15]));
        }
        app.perform(action("Inverse FFT"), ctx);
        assert_eq!(
            app.dialogs.last_error.as_deref(),
            Some("Frequency domain image required")
        );
    });
}
