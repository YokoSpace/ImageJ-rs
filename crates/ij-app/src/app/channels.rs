use super::*;
use ij_core::{CompositeDisplayMode as Mode, CompositeProjection as Projection};

const MODES: [(&str, Mode, Option<Projection>); 6] = [
    ("Composite", Mode::Composite, Some(Projection::Sum)),
    ("Color", Mode::Color, None),
    ("Grayscale", Mode::Grayscale, None),
    ("Composite Max", Mode::Composite, Some(Projection::Max)),
    ("Composite Min", Mode::Composite, Some(Projection::Min)),
    (
        "Composite Invert",
        Mode::Composite,
        Some(Projection::Invert),
    ),
];

impl ImageJApp {
    pub(super) fn render_channels_tool(&mut self, ctx: &egui::Context) {
        if !self.dialogs.channels_open {
            return;
        }
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_channels"),
            egui::ViewportBuilder::default()
                .with_title("Channels")
                .with_inner_size([195., 245.]),
            |ctx, class| {
                if class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested())
                {
                    self.dialogs.channels_open = false;
                    return;
                }
                egui::CentralPanel::default().show(ctx, |ui| self.render_channels_content(ui));
            },
        );
    }

    pub fn render_channels_content(&mut self, ui: &mut egui::Ui) {
        let Ok(doc) = self.session.active_doc() else {
            return;
        };
        let Some(display) = &doc.composite_display else {
            ui.label("A composite image is required.");
            return;
        };
        let n = display.channels.len();
        let composite = display.mode == Mode::Composite;
        let projection = composite.then_some(doc.composite_projection.unwrap_or(Projection::Sum));
        let selected = MODES
            .iter()
            .position(|&(_, mode, p)| mode == display.mode && p == projection)
            .unwrap();
        let mut choice = selected;
        egui::ComboBox::from_id_salt("channels_mode")
            .selected_text(MODES[selected].0)
            .width(165.)
            .show_ui(ui, |ui| {
                for (i, &(label, _, p)) in MODES.iter().enumerate() {
                    if i == 3 {
                        ui.separator();
                    }
                    ui.add_enabled_ui(n <= 8 || p.is_none(), |ui| {
                        ui.selectable_value(&mut choice, i, label)
                    });
                }
            });
        let mut toggle = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for i in 0..n {
                let mut checked = if composite {
                    !display.hidden.get(i).copied().unwrap_or(false)
                } else {
                    doc.get_channel() as usize == i + 1
                };
                if ui
                    .checkbox(&mut checked, format!("Channel {}", i + 1))
                    .changed()
                {
                    toggle = Some(i);
                }
            }
        });
        if choice != selected {
            let (_, mode, p) = MODES[choice];
            if let Err(err) = self.change_channel_mode(mode, p) {
                self.dialogs.last_error = Some(err.to_string());
            }
        } else if let Some(i) = toggle {
            let (z, t) = (doc.get_slice(), doc.get_frame());
            if composite {
                let mut hidden = display.hidden;
                hidden[i] = !hidden[i];
                let mask: String = hidden[..n]
                    .iter()
                    .map(|&h| if h { '0' } else { '1' })
                    .collect();
                self.session
                    .active_doc_mut()
                    .unwrap()
                    .composite_display
                    .as_mut()
                    .unwrap()
                    .hidden = hidden;
                self.session
                    .macro_recorder
                    .push(format!("Stack.setActiveChannels(\"{mask}\");"));
            } else if self
                .navigate_position_active((i + 1) as i32, z as i32, t as i32)
                .is_ok()
            {
                self.session
                    .macro_recorder
                    .push(format!("Stack.setChannel({});", i + 1));
            }
        }
    }

    fn change_channel_mode(
        &mut self,
        mode: Mode,
        p: Option<Projection>,
    ) -> Result<(), SessionError> {
        let doc = self.session.active_doc_mut()?;
        if let Some(projection) = p {
            if projection != Projection::Sum || doc.composite_projection.is_some() {
                doc.composite_projection = p;
            }
            if matches!(projection, Projection::Min | Projection::Invert)
                != doc.current_lut_is_inverted()
            {
                doc.invert_luts()?;
            }
        }
        if mode == Mode::Grayscale {
            doc.display_lut = None;
        }
        let display = doc.composite_display.as_mut().unwrap();
        if display.mode != Mode::Composite || mode != Mode::Composite {
            display.hidden.fill(false);
        }
        display.mode = mode;
        // Channels.java 230-247 records a literal "null" for single-channel modes.
        let property = p.map_or_else(|| "null".into(), |p| format!("{p:?}"));
        self.session.macro_recorder.push(format!(
            "Property.set(\"CompositeProjection\", \"{property}\");"
        ));
        self.session.macro_recorder.push(format!(
            "Stack.setDisplayMode(\"{}\");",
            format!("{mode:?}").to_lowercase()
        ));
        Ok(())
    }
}
