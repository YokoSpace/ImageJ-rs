use super::*;
use ij_core::enhance::EnhanceOptions;

impl ImageJApp {
    pub(crate) fn open_enhance_dialog(&mut self) {
        if let Some(id) = self.active_image_id() {
            self.dialogs.enhance = Some((id, self.dialogs.enhance_defaults));
        }
    }

    pub fn resolve_enhance_dialog(&mut self, apply: bool) {
        let Some((id, options)) = self.dialogs.enhance.take() else {
            return;
        };
        if !apply {
            self.session
                .macro_recorder
                .push(r#"run("Enhance Contrast...");"#.into());
            return;
        }
        if self.active_image_id() != Some(id) {
            self.dialogs.last_error = Some("Activate the source image".into());
            return;
        }
        if self.reject_while_closing("Enhance Contrast").is_some() {
            return;
        }
        self.dialogs.enhance_defaults = EnhanceOptions {
            saturated: options.saturated.clamp(0., 100.),
            equalize: options.equalize,
            ..Default::default()
        };
        match self.session.dispatch(Command::EnhanceContrast { options }) {
            Ok(_) => {
                self.status_message = "Enhance Contrast".into();
                if options.equalize
                    && self
                        .session
                        .get_image(id)
                        .is_some_and(|doc| matches!(doc.plane(), PixelPlane::Gray32(_)))
                {
                    self.dialogs.last_error =
                        Some("Equalization of 32-bit images not supported.".into());
                }
            }
            Err(e) => self.dialogs.last_error = Some(e.to_string()),
        }
    }

    pub(super) fn render_enhance_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, mut options)) = self.dialogs.enhance else {
            return;
        };
        let Some(doc) = self.session.get_image(id) else {
            self.dialogs.enhance = None;
            return;
        };
        let composite = doc.composite_display.is_some();
        let rgb = matches!(doc.plane(), PixelPlane::ColorRgb(_));
        let mut answer = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_enhance_contrast"),
            egui::ViewportBuilder::default()
                .with_title("Enhance Contrast")
                .with_inner_size([310., 215.])
                .with_resizable(false),
            |ctx, class| {
                if (class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested()))
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    answer = Some(false);
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Saturated pixels:");
                        ui.add(
                            egui::DragValue::new(&mut options.saturated)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix(" %"),
                        );
                    });
                    if !rgb && !composite {
                        ui.checkbox(&mut options.normalize, "Normalize");
                    }
                    if !composite && doc.roi.as_ref().is_some_and(|r| r.is_area()) {
                        ui.checkbox(
                            &mut options.update,
                            if rgb {
                                "Update entire image"
                            } else {
                                "Update all when normalizing"
                            },
                        );
                    }
                    ui.checkbox(&mut options.equalize, "Equalize histogram");
                    if !composite && doc.stack_size() > 1 {
                        ui.checkbox(
                            &mut options.process_all,
                            format!("Process all {} slices", doc.stack_size()),
                        );
                        ui.checkbox(&mut options.use_stack_histogram, "Use stack histogram");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked()
                            || (answer.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            options.classic = ui.input(|i| i.modifiers.alt);
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            },
        );
        self.dialogs.enhance = Some((id, options));
        if let Some(apply) = answer {
            self.resolve_enhance_dialog(apply);
        }
    }
}
