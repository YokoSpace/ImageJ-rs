use super::*;
use crate::dialogs::MergeChannelsDialog;
use ij_session::MergeChannelsOptions;

const COLORS: [&str; 7] = ["red", "green", "blue", "gray", "cyan", "magenta", "yellow"];
const NONE: &str = "*None*";

fn initial_sources(choices: &[(ImageId, String)]) -> [Option<ImageId>; 7] {
    let mut sources = [None; 7];
    let mut family = String::new();
    for (i, color) in COLORS.iter().enumerate() {
        // RGBStackMerge.getName prefers the newest C1- group, then RGB suffixes.
        let prefix = format!("C{}", i + 1);
        let mut candidates = choices
            .iter()
            .rev()
            .filter(|(_, name)| name.contains(&family));
        if let Some((id, name)) = candidates
            .clone()
            .find(|(_, name)| name.starts_with(&prefix))
        {
            if i == 0 {
                if name.chars().count() < 3 {
                    continue;
                }
                family = name.chars().skip(3).collect();
            }
            sources[i] = Some(*id);
        } else if let Some((id, name)) = candidates.find(|(_, name)| name.contains(color)) {
            if i == 0 {
                let (prefix, _) = name.split_once(color).unwrap();
                family = prefix.to_owned();
                family.pop();
            }
            sources[i] = Some(*id);
        } else if i == 0 {
            break;
        }
    }
    sources
}

impl ImageJApp {
    pub fn open_merge_channels_dialog(&mut self) {
        let choices: Vec<_> = self
            .session
            .image_ids()
            .into_iter()
            .filter_map(|id| {
                self.session
                    .get_image(id)
                    .map(|doc| (id, doc.title.clone()))
            })
            .collect();
        if choices.is_empty() {
            self.dialogs.last_error = Some("No images are open.".into());
            return;
        }
        self.dialogs.merge_channels = Some(MergeChannelsDialog {
            options: MergeChannelsOptions {
                sources: initial_sources(&choices),
                ..self.dialogs.merge_channels_defaults
            },
            choices,
        });
    }

    pub fn cancel_merge_channels_dialog(&mut self) {
        if self.dialogs.merge_channels.take().is_some() {
            // Executer.saveCommand runs even when the dialog returns before its getters.
            self.session
                .macro_recorder
                .push("run(\"Merge Channels...\");".into());
        }
    }

    pub fn apply_merge_channels_dialog(
        &mut self,
        ctx: &egui::Context,
    ) -> Result<Option<ImageId>, String> {
        let Some(dialog) = self.dialogs.merge_channels.take() else {
            return Ok(None);
        };
        if let Some(error) = self.reject_while_closing("Merge Channels") {
            return Err(error.to_string());
        }
        let options = dialog.options;
        self.dialogs.merge_channels_defaults = MergeChannelsOptions {
            sources: [None; 7],
            ..options
        };
        let candidates: Vec<_> = options
            .sources
            .iter()
            .flatten()
            .copied()
            .filter(|&id| {
                self.session
                    .get_image(id)
                    .and_then(|d| d.composite_display.as_ref())
                    .is_some_and(|d| d.mode != ij_core::CompositeDisplayMode::Composite)
            })
            .collect();
        let result = self
            .session
            .dispatch(Command::MergeChannels { options })
            .map_err(|err| match err {
                SessionError::Core(e) => e.to_string(),
                SessionError::NoActiveImage => "Source image is no longer open.".into(),
                other => other.to_string(),
            })?;
        if let CommandOutcome::ImageOpened(id) = result {
            self.prune_closed_image_views();
            if let Some(doc) = self.session.get_image(id) {
                self.image_views
                    .insert(id, ImageView::new(doc.width, doc.height));
                self.status_message = format!("Created \"{}\"", doc.title);
            }
            self.activate_image_window(id, ctx)
                .map_err(|e| e.to_string())?;
            return Ok(Some(id));
        }
        if let Some(id) = candidates.into_iter().find(|&id| {
            self.session
                .get_image(id)
                .and_then(|d| d.composite_display.as_ref())
                .is_some_and(|d| d.mode == ij_core::CompositeDisplayMode::Composite)
        }) {
            self.set_active_window(id).map_err(|e| e.to_string())?;
            self.dialogs.channels_open = true;
        }
        Ok(None)
    }

    pub fn render_merge_channels_content(&mut self, ui: &mut egui::Ui) {
        let Some(dialog) = self.dialogs.merge_channels.as_mut() else {
            return;
        };
        let options = &mut dialog.options;
        egui::Grid::new("channel_sources")
            .num_columns(2)
            .show(ui, |ui| {
                for (i, slot) in options.sources.iter_mut().enumerate() {
                    ui.label(format!("C{} ({}):", i + 1, COLORS[i]));
                    let selected = dialog
                        .choices
                        .iter()
                        .find(|(id, _)| Some(*id) == *slot)
                        .map_or(NONE, |(_, name)| name.as_str());
                    egui::ComboBox::from_id_salt(("merge_source", i))
                        .width(250.0)
                        .truncate()
                        .selected_text(selected)
                        .show_ui(ui, |ui| {
                            for (id, title) in &dialog.choices {
                                ui.selectable_value(slot, Some(*id), title);
                            }
                            ui.selectable_value(slot, None, NONE);
                        })
                        .response
                        .on_hover_text(selected);
                    ui.end_row();
                }
            });
        ui.add_space(5.0);
        ui.checkbox(&mut options.create_composite, "Create composite");
        ui.checkbox(&mut options.keep, "Keep source images");
        ui.checkbox(&mut options.ignore_luts, "Ignore source LUTs");
    }

    pub(super) fn render_merge_channels_dialog(&mut self, ctx: &egui::Context) {
        if self.dialogs.merge_channels.is_none() {
            return;
        }
        let mut apply = false;
        let mut cancel = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("ij_merge_channels_dialog"),
            egui::ViewportBuilder::default()
                .with_title("Merge Channels")
                .with_inner_size([370.0, 285.0])
                .with_resizable(false),
            |ctx, class| {
                cancel = !matches!(class, egui::ViewportClass::Embedded)
                    && ctx.input(|i| i.viewport().close_requested());
                if !ctx.memory(|m| m.any_popup_open()) {
                    cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
                    apply = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.render_merge_channels_content(ui);
                    ui.separator();
                    ui.horizontal(|ui| {
                        apply |= ui.button("OK").clicked();
                        cancel |= ui.button("Cancel").clicked();
                    });
                });
            },
        );
        if cancel {
            self.cancel_merge_channels_dialog();
        } else if apply && let Err(error) = self.apply_merge_channels_dialog(ctx) {
            self.dialogs.last_error = Some(error);
        }
    }
}
