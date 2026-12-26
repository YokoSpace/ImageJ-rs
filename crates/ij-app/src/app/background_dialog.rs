use super::*;
use crate::pixel_render::document_to_rgba;
use crate::dialogs::BackgroundDialog;
use ij_core::BackgroundOptions;

fn preview_pixels(
    doc: &ij_core::ImageDocument,
    options: BackgroundOptions,
) -> Result<Vec<u8>, ij_core::CoreError> {
    // Only composite rendering needs pixels from other planes.
    let mut image = if doc.composite_display.is_some() {
        doc.clone()
    } else {
        let mut plane =
            ij_core::ImageDocument::new("", doc.width, doc.height, doc.plane().clone())?;
        plane.display_lut = doc.current_display_lut().cloned();
        plane.threshold = doc.threshold;
        plane.byte_lut_range = doc.byte_lut_range;
        plane.byte_lut_unscaled = doc.byte_lut_unscaled;
        plane
    };
    image.subtract_background(options, false)?;
    Ok(document_to_rgba(&image))
}

impl ImageJApp {
    pub(crate) fn open_background_dialog(&mut self) {
        if self.dialogs.background.is_some() {
            return;
        }
        let Some(source) = self.active_image_id() else {
            return;
        };
        // BackgroundSubtracter.java uses Prefs.get("bs.background", true) only outside macros.
        let options = self
            .dialogs
            .background_defaults
            .unwrap_or(BackgroundOptions {
                light: true,
                ..Default::default()
            });
        self.dialogs.background = Some(BackgroundDialog {
            source,
            options,
            preview: false,
            preview_pixels: None,
        });
    }

    pub fn resolve_background_dialog(&mut self, apply: bool) {
        let Some(d) = self.dialogs.background.take() else {
            return;
        };
        self.texture_cache.remove(&d.source);
        if !apply {
            self.session
                .macro_recorder
                .push(r#"run("Subtract Background...");"#.into());
            return;
        }
        if self.active_image_id() != Some(d.source) {
            self.dialogs.last_error = Some("Activate the source image".into());
            return;
        }
        if !d.options.radius.is_finite() || d.options.radius <= 0.0001 {
            self.dialogs.background = Some(d);
            return;
        }
        self.dialogs.background_defaults = Some(d.options);
        let _ = self.begin_stack_aware(StackOperation::SubtractBackground(d.options));
    }

    pub(super) fn render_background_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.background.take() else {
            return;
        };
        let Some(doc) = self.session.get_image(d.source) else {
            return;
        };
        let rgb = matches!(doc.plane(), PixelPlane::ColorRgb(_));
        let mut answer = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_subtract_background"),
            egui::ViewportBuilder::default()
                .with_title("Subtract Background")
                .with_inner_size([350., 245.])
                .with_resizable(false),
            |ctx, class| {
                if (class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested()))
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    answer = Some(false)
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    let o = &mut d.options;
                    ui.horizontal(|ui| {
                        ui.label("Rolling ball radius:");
                        ui.add(
                            egui::DragValue::new(&mut o.radius)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .suffix(" pixels"),
                        );
                    });
                    ui.checkbox(&mut o.light, "Light background");
                    if rgb {
                        ui.checkbox(&mut o.separate, "Separate colors");
                    }
                    ui.checkbox(&mut o.create, "Create background (don't subtract)");
                    ui.checkbox(&mut o.sliding, "Sliding paraboloid");
                    ui.checkbox(&mut o.disable_smoothing, "Disable smoothing");
                    ui.checkbox(&mut d.preview, "Preview");
                    let valid = o.radius.is_finite() && o.radius > 0.0001;
                    ui.horizontal(|ui| {
                        if ui.add_enabled(valid, egui::Button::new("OK")).clicked()
                            || (valid
                                && answer.is_none()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            answer = Some(true)
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false)
                        }
                    });
                });
            },
        );
        let revision = self.session.image_revision(d.source);
        let preview = d.preview
            && d.options.radius.is_finite()
            && d.options.radius > 0.0001
            && answer.is_none();
        if d.preview_pixels
            .as_ref()
            .is_some_and(|(r, o, _)| !preview || *r != revision || *o != d.options)
        {
            d.preview_pixels = None;
            self.texture_cache.remove(&d.source);
            ctx.request_repaint();
        }
        if preview && d.preview_pixels.is_none() {
            // Keep preview pixels out of the source, its undo snapshot, and the Recorder.
            match preview_pixels(doc, d.options) {
                Ok(pixels) => {
                    d.preview_pixels = Some((revision, d.options, pixels));
                    self.texture_cache.remove(&d.source);
                    ctx.request_repaint();
                }
                Err(e) => {
                    d.preview = false;
                    self.dialogs.last_error = Some(e.to_string())
                }
            }
        }
        self.dialogs.background = Some(d);
        if let Some(apply) = answer {
            self.resolve_background_dialog(apply)
        }
    }
}
