use super::*;
use crate::dialogs::MaximaDialog;
use ij_session::MaximaOutput::*;

const OUTPUTS: [(ij_session::MaximaOutput, &str); 6] = [
    (SinglePoints, "Single Points"),
    (WithinTolerance, "Maxima Within Tolerance"),
    (Segmented, "Segmented Particles"),
    (PointSelection, "Point Selection"),
    (List, "List"),
    (Count, "Count"),
];

impl ImageJApp {
    pub(crate) fn open_maxima_dialog(&mut self) {
        if self.dialogs.maxima.is_some() {
            return;
        }
        let Some(source) = self.active_image_id() else {
            return;
        };
        let Some(doc) = self.session.get_image(source) else {
            return;
        };
        let (mut options, output) = self
            .dialogs
            .maxima_defaults
            .unwrap_or((Default::default(), PointSelection));
        options.above_threshold &= doc.threshold.is_some();
        self.dialogs.maxima = Some(MaximaDialog {
            source,
            options,
            output,
            preview: false,
            previous: None,
            original_roi: doc.roi.clone(),
            count: 0,
        });
    }

    fn restore_maxima_preview(&mut self, d: &mut MaximaDialog) {
        if d.previous.take().is_some() {
            if let Some(doc) = self.session.get_image_mut(d.source) {
                doc.roi = d.original_roi.clone();
            }
        }
    }

    pub fn resolve_maxima_dialog(&mut self, apply: bool) {
        let Some(mut d) = self.dialogs.maxima.take() else {
            return;
        };
        self.restore_maxima_preview(&mut d);
        if !apply {
            self.session
                .macro_recorder
                .push(r#"run("Find Maxima...");"#.into());
            return;
        }
        if self.active_image_id() != Some(d.source) {
            self.dialogs.last_error = Some("Activate the source image".into());
            return;
        }
        if self.reject_while_closing("Find Maxima").is_some() {
            return;
        }
        d.options.prominence = d.options.prominence.max(0.);
        self.dialogs.maxima_defaults = Some((d.options, d.output));
        match self.session.dispatch(Command::FindMaxima {
            options: d.options,
            output: d.output,
        }) {
            Ok(CommandOutcome::ImageOpened(id)) => {
                if let Some(doc) = self.session.get_image(id) {
                    self.image_views
                        .insert(id, ImageView::new(doc.width, doc.height));
                }
            }
            Ok(_) => {
                if matches!(d.output, List | Count) {
                    self.show_results_window = true
                }
            }
            Err(e) => self.dialogs.last_error = Some(e.to_string()),
        }
    }

    pub(super) fn render_maxima_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.maxima.take() else {
            return;
        };
        let Some(doc) = self.session.get_image(d.source) else {
            return;
        };
        let thresholded = doc.threshold.is_some();
        let inverted = doc.current_lut_is_inverted();
        let mut answer = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_find_maxima"),
            egui::ViewportBuilder::default()
                .with_title("Find Maxima")
                .with_inner_size([350., 270.])
                .with_resizable(false),
            |ctx, class| {
                if (class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested()))
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    answer = Some(false)
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Prominence >");
                        ui.add(
                            egui::DragValue::new(&mut d.options.prominence)
                                .speed(0.1)
                                .fixed_decimals(2)
                                .range(0.0..=f64::MAX),
                        );
                    });
                    ui.checkbox(&mut d.options.strict, "Strict");
                    ui.checkbox(&mut d.options.exclude_edges, "Exclude edge maxima");
                    if thresholded {
                        ui.checkbox(&mut d.options.above_threshold, "Above lower threshold");
                    }
                    ui.checkbox(&mut d.options.light_background, "Light background");
                    if d.options.above_threshold && (inverted ^ d.options.light_background) {
                        d.options.above_threshold = false;
                        self.dialogs.last_error = Some(
                            "Above Lower Threshold cannot be used when finding minima.".into(),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label("Output type:");
                        egui::ComboBox::from_id_salt("maxima_output")
                            .selected_text(OUTPUTS.iter().find(|(m, _)| *m == d.output).unwrap().1)
                            .show_ui(ui, |ui| {
                                for (mode, label) in OUTPUTS {
                                    ui.selectable_value(&mut d.output, mode, label);
                                }
                            });
                    });
                    ui.checkbox(&mut d.preview, "Preview point selection");
                    if d.preview {
                        ui.label(format!("{} Maxima", d.count));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked()
                            || (answer.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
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
        if !d.preview || d.previous != Some(d.options) {
            self.restore_maxima_preview(&mut d);
            if d.preview && answer.is_none() {
                let doc = self.session.get_image_mut(d.source).unwrap();
                match doc.find_maxima(d.options) {
                    Ok(a) => {
                        d.count = a.points.len();
                        if !a.points.is_empty() {
                            doc.roi = Some(Roi::Point(ij_core::PointRoi { points: a.points }));
                        }
                        d.previous = Some(d.options);
                        ctx.request_repaint();
                    }
                    Err(e) => {
                        d.preview = false;
                        self.dialogs.last_error = Some(e.to_string())
                    }
                }
            }
        }
        self.dialogs.maxima = Some(d);
        if let Some(apply) = answer {
            self.resolve_maxima_dialog(apply)
        }
    }
}
