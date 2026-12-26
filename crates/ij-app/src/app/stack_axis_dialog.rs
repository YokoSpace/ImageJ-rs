use super::*;
use crate::dialogs::StackAxisDialog;
use ij_core::stack_edit::StackAxis;

impl ImageJApp {
    pub(crate) fn open_stack_axis_dialog(&mut self, delete: bool) -> bool {
        let Some(source) = self.active_image_id() else {
            return false;
        };
        let Some(doc) = self.session.get_image(source) else {
            return false;
        };
        if !doc.axis_dialog_required(delete) {
            return false;
        }
        self.dialogs.stack_axis = Some(StackAxisDialog {
            source,
            axis: StackAxis::default_for(doc),
            delete,
            prepend: false,
        });
        true
    }

    pub fn resolve_stack_axis_dialog(&mut self, apply: bool) {
        let Some(dialog) = self.dialogs.stack_axis.take() else {
            return;
        };
        let name = if dialog.delete {
            "Delete Slice"
        } else {
            "Add Slice"
        };
        if !apply {
            self.session
                .macro_recorder
                .push(format!(r#"run("{name}");"#));
            return;
        }
        if self.active_image_id() != Some(dialog.source) {
            self.dialogs.last_error = Some("Activate the source image".into());
            return;
        }
        if self.reject_while_closing(name).is_some() {
            return;
        }
        match self.session.dispatch(Command::EditStackAxis {
            axis: dialog.axis,
            delete: dialog.delete,
            prepend: dialog.prepend,
        }) {
            Ok(_) => self.status_message = name.into(),
            Err(e) => self.dialogs.last_error = Some(format!("{name} failed: {e}")),
        }
    }

    pub(super) fn render_stack_axis_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialogs.stack_axis else {
            return;
        };
        let Some(doc) = self.session.get_image(dialog.source) else {
            self.dialogs.stack_axis = None;
            return;
        };
        let mut answer = None;
        let title = if dialog.delete { "Delete" } else { "Add" };
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("stack_axis"),
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([250., 120.])
                .with_resizable(false),
            |ctx, class| {
                if (class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested()))
                    || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    answer = Some(false);
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ComboBox::from_label(if dialog.delete {
                        "Delete current"
                    } else {
                        "Add"
                    })
                    .selected_text(dialog.axis.label())
                    .show_ui(ui, |ui| {
                        for axis in StackAxis::ALL {
                            if !dialog.delete || axis.len_in(doc) > 1 {
                                ui.selectable_value(&mut dialog.axis, axis, axis.label());
                            }
                        }
                    });
                    if !dialog.delete {
                        ui.checkbox(&mut dialog.prepend, "Prepend");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            },
        );
        self.dialogs.stack_axis = Some(dialog);
        if let Some(apply) = answer {
            self.resolve_stack_axis_dialog(apply);
        }
    }
}
