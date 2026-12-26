use super::{ImageId, ImageJApp, PixelPlane};
use ij_core::{DensityCalibration, ImageDocument};

#[derive(Clone, Copy, PartialEq)]
pub enum Function {
    None,
    StraightLine,
    Invert,
    Keep,
}

pub struct CalibrateDialog {
    id: ImageId,
    pub function: Function,
    pub measured: String,
    pub known: String,
    pub unit: String,
    error: String,
}

fn values(text: &str) -> Result<Vec<f64>, &'static str> {
    text.split_whitespace()
        .map(|s| {
            s.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or("Enter finite numbers separated by whitespace.")
        })
        .collect()
}

impl CalibrateDialog {
    fn calibration(&self, doc: &ImageDocument) -> Result<Option<DensityCalibration>, &'static str> {
        let max = match doc.plane() {
            PixelPlane::Gray16(_) => 65535.,
            PixelPlane::Gray8(_) | PixelPlane::Color256 { .. } => 255.,
            _ => return Err("8-bit or 16-bit image required."),
        };
        match self.function {
            Function::None => return Ok(None),
            Function::Keep => return Ok(doc.density.clone()),
            Function::Invert => {
                return Ok(Some(DensityCalibration {
                    coefficients: vec![max, -1.],
                    unit: "Inverted Gray Value".into(),
                    zero_clip: false,
                }));
            }
            Function::StraightLine => {}
        }
        let x = values(&self.measured)?;
        let y = values(&self.known)?;
        if x.len() != y.len() || x.len() < 2 {
            return Err("Enter at least two matching pairs.");
        }
        let n = x.len() as f64;
        let mut sx = 0.;
        let mut sy = 0.;
        let mut xx = 0.;
        let mut xy = 0.;
        for (mut x, y) in x.into_iter().zip(y) {
            if doc.is_signed16() {
                x += 32768.;
            }
            if !(0.0..=max).contains(&x) {
                return Err("Measured value outside image range.");
            }
            sx += x;
            sy += y;
            xx += x * x;
            xy += x * y;
        }
        // CurveFitter.java 916-923 uses zero slope for identical x values.
        let slope = (xy - sx * sy / n) / (xx - sx * sx / n);
        let slope = if slope.is_finite() { slope } else { 0. };
        let d = DensityCalibration {
            coefficients: vec![(sy - slope * sx) / n, slope],
            unit: self.unit.trim().into(),
            zero_clip: false,
        };
        if !d.valid() {
            return Err("Check the unit and calibration values.");
        }
        Ok(Some(d))
    }
}

impl ImageJApp {
    pub fn open_calibrate(&mut self) {
        let Some(id) = self.session.active_image_id() else {
            self.status_message = "No image".into();
            return;
        };
        let Some(doc) = self.session.get_image(id) else {
            return;
        };
        if matches!(doc.plane(), PixelPlane::Gray32(_) | PixelPlane::ColorRgb(_)) {
            self.status_message = "8-bit or 16-bit image required.".into();
            return;
        }
        self.calibrate = Some(CalibrateDialog {
            id,
            function: if doc.density.is_some() {
                Function::Keep
            } else {
                Function::None
            },
            measured: String::new(),
            known: String::new(),
            unit: doc
                .density
                .as_ref()
                .map_or_else(|| "Gray Value".into(), |d| d.unit.clone()),
            error: String::new(),
        });
    }

    pub fn apply_calibrate(&mut self) -> Result<(), &'static str> {
        let dialog = self.calibrate.as_ref().ok_or("Dialog closed.")?;
        let id = dialog.id;
        let doc = self.session.get_image_mut(id).ok_or("Image closed.")?;
        let density = dialog.calibration(doc)?;
        if doc.density != density {
            doc.density = density;
            self.session.bump_image_revision(id);
            self.session.set_dirty(id, true);
        }
        self.calibrate = None;
        Ok(())
    }

    pub fn render_calibrate(&mut self, ctx: &egui::Context) {
        let Some(d) = self.calibrate.as_mut() else {
            return;
        };
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Calibrate")
            .open(&mut open)
            .show(ctx, |ui| {
                if let Some(cal) = self
                    .session
                    .get_image(d.id)
                    .and_then(|doc| doc.density.as_ref())
                {
                    ui.radio_value(
                        &mut d.function,
                        Function::Keep,
                        format!("Keep current ({})", cal.unit),
                    );
                }
                ui.radio_value(&mut d.function, Function::None, "None");
                ui.radio_value(&mut d.function, Function::StraightLine, "Straight Line");
                ui.radio_value(&mut d.function, Function::Invert, "Invert");
                if d.function == Function::StraightLine {
                    ui.label("Unit");
                    ui.text_edit_singleline(&mut d.unit);
                    ui.columns(2, |cols| {
                        cols[0].label("Measured");
                        cols[0].text_edit_multiline(&mut d.measured);
                        cols[1].label("Known");
                        cols[1].text_edit_multiline(&mut d.known);
                    });
                }
                if !d.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &d.error);
                }
                ui.horizontal(|ui| {
                    apply = ui.button("OK").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if !open || cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.calibrate = None;
        } else if apply
            && let Err(e) = self.apply_calibrate()
            && let Some(d) = &mut self.calibrate
        {
            d.error = e.into();
        }
    }
}
