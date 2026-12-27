use super::ImageJApp;
use ij_io::RawType::*;

impl ImageJApp {
    pub fn open_raw_dialog(&mut self, path: std::path::PathBuf) {
        self.raw_dialog = Some((
            path,
            ij_io::RawOptions {
                kind: U8,
                width: 512,
                height: 512,
                offset: 0,
                images: 1,
                gap: 0,
                little_endian: false,
            },
        ));
    }

    pub(super) fn render_raw_dialog(&mut self, ctx: &egui::Context) {
        let Some((path, o)) = &mut self.raw_dialog else {
            return;
        };
        let mut read = false;
        let mut cancel = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_raw_dialog"),
            egui::ViewportBuilder::default()
                .with_title("Import Raw")
                .with_inner_size([380., 280.]),
            |ctx, class| {
                if (class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested()))
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    cancel = true;
                    return;
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                        let types = [
                            (U8, "8-bit"),
                            (I16, "16-bit Signed"),
                            (U16, "16-bit Unsigned"),
                            (I32, "32-bit Signed"),
                            (U32, "32-bit Unsigned"),
                            (F32, "32-bit Real"),
                            (F64, "64-bit Real"),
                            (Rgb, "24-bit RGB"),
                            (Bgr, "24-bit BGR"),
                        ];
                        egui::ComboBox::from_label("Image type")
                            .selected_text(types.iter().find(|t| t.0 == o.kind).unwrap().1)
                            .show_ui(ui, |ui| {
                                for (kind, label) in types {
                                    ui.selectable_value(&mut o.kind, kind, label);
                                }
                            });
                        egui::Grid::new("raw-layout").show(ui, |ui| {
                            ui.label("Width");
                            ui.add(egui::DragValue::new(&mut o.width));
                            ui.end_row();
                            ui.label("Height");
                            ui.add(egui::DragValue::new(&mut o.height));
                            ui.end_row();
                            ui.label("Offset to first image (bytes)");
                            ui.add(egui::DragValue::new(&mut o.offset));
                            ui.end_row();
                            ui.label("Number of images");
                            ui.add(egui::DragValue::new(&mut o.images));
                            ui.end_row();
                            ui.label("Gap between images (bytes)");
                            ui.add(egui::DragValue::new(&mut o.gap));
                            ui.end_row();
                        });
                        ui.checkbox(&mut o.little_endian, "Little-endian byte order");
                        ui.horizontal(|ui| {
                            read = ui.button("OK").clicked();
                            cancel = ui.button("Cancel").clicked();
                        });
                    });
                });
            },
        );
        if read {
            let (path, options) = self.raw_dialog.take().unwrap();
            let _ = self.import_raw(path, options);
        } else if cancel {
            self.raw_dialog = None;
        }
    }
}
