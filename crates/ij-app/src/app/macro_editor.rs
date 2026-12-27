use super::*;
use ij_bridge::{JavaOracleBridge, MacroSnapshot};
use std::{
    io::{self, Write},
    path::Path,
};

struct Job {
    cancel: CancellationToken,
    result: Receiver<Result<MacroSnapshot, String>>,
    revisions: Vec<(ImageId, u64)>,
    active: Option<ImageId>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub struct MacroEditor {
    pub open: bool,
    pub source: String,
    saved: String,
    path: Option<PathBuf>,
    pub argument: String,
    pub status: String,
    pub log: String,
    pub results: String,
    pub record_focus: bool,
    pub confirm_close: bool,
    quit: bool,
    job: Option<Job>,
}

impl MacroEditor {
    pub fn dirty(&self) -> bool {
        self.source != self.saved
    }
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.cancel.cancel();
        }
    }
    pub fn load(&mut self, path: &Path) -> io::Result<()> {
        let text = std::fs::read_to_string(path)?;
        self.source = text
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        self.saved = self.source.clone();
        self.path = Some(path.into());
        Ok(())
    }
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        for line in self.source.lines() {
            writeln!(tmp, "{line}")?;
        }
        tmp.persist(path)?;
        self.saved = self.source.clone();
        self.path = Some(path.into());
        Ok(())
    }
    pub(super) fn request_close(&mut self, quit: bool) {
        self.open = true;
        if self.running() {
            self.status = "Stop the macro before closing.".into();
            return;
        }
        self.quit = quit;
        self.confirm_close = self.dirty();
        if !self.confirm_close {
            self.open = false;
        }
    }
    fn save_dialog(&mut self, as_new: bool) -> bool {
        let path = self.path.clone().filter(|_| !as_new).or_else(|| {
            rfd::FileDialog::new()
                .add_filter("ImageJ macro", &["ijm"])
                .set_file_name("Macro.ijm")
                .save_file()
        });
        let Some(mut path) = path else { return false };
        if path.extension().is_none() {
            path.set_extension("ijm");
        }
        match self.save(&path) {
            Ok(()) => {
                self.status = "Saved".into();
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }
}

impl ImageJApp {
    pub fn import_recording(&mut self) {
        if !self.macro_editor.source.is_empty() && !self.macro_editor.source.ends_with('\n') {
            self.macro_editor.source.push('\n');
        }
        self.macro_editor
            .source
            .push_str(&self.session.macro_recorder.join("\n"));
    }
    fn macro_revisions(&self) -> Vec<(ImageId, u64)> {
        self.session
            .image_ids()
            .into_iter()
            .map(|id| (id, self.session.image_revision(id)))
            .collect()
    }
    fn macro_blocked(&self) -> bool {
        self.is_plugin_filter_running()
            || self.pending_close.is_some()
            || self.pending_revert.is_some()
            || self.pending_stack_process.is_some()
    }
    pub fn run_macro(&mut self) -> Result<(), String> {
        if self.macro_editor.running() || self.macro_blocked() {
            return Err("Resolve pending operations first".into());
        }
        let bridge = JavaOracleBridge::locate_from_repo_root(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .map_err(|e| e.to_string())?;
        let revisions = self.macro_revisions();
        let active = self.active_image_id();
        let docs: Vec<_> = revisions
            .iter()
            .map(|(id, _)| (id.0, self.session.get_image(*id).unwrap().clone()))
            .collect();
        let editor = &mut self.macro_editor;
        let source = editor.source.clone();
        let argument = editor.argument.clone();
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let (tx, result) = channel();
        thread::Builder::new()
            .spawn(move || {
                let inputs: Vec<_> = docs.iter().map(|(id, image)| (*id, image)).collect();
                let out = bridge.run_trusted_batch(
                    &inputs,
                    active.map(|id| id.0),
                    &source,
                    &argument,
                    &token,
                );
                let _ = tx.send(out.map_err(|err| err.to_string()));
            })
            .map_err(|e| e.to_string())?;
        editor.job = Some(Job {
            cancel,
            result,
            revisions,
            active,
        });
        editor.status = "Running…".into();
        Ok(())
    }

    pub fn poll_macro(&mut self) {
        let Some(job) = &self.macro_editor.job else {
            return;
        };
        let result = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("Macro worker stopped".into()),
            Ok(result) => result,
        };
        let job = self.macro_editor.job.take().unwrap();
        if job.cancel.is_cancelled() {
            self.macro_editor.status = "Cancelled".into();
            return;
        }
        if self.macro_blocked()
            || job.active != self.active_image_id()
            || job.revisions != self.macro_revisions()
        {
            self.macro_editor.status = "Images changed. Macro output discarded.".into();
            return;
        }
        let out = match result {
            Ok(out) => out,
            Err(e) => {
                self.macro_editor.status = e;
                return;
            }
        };
        for &(id, _) in &job.revisions {
            if !out.windows.iter().any(|w| w.input_id == Some(id.0)) {
                self.close_window(id);
            }
        }
        let mut selected = None;
        for (i, window) in out.windows.into_iter().enumerate() {
            let mut doc = window.image;
            let size = (doc.width, doc.height);
            let id = if let Some(input) = window.input_id {
                let id = ImageId(input);
                let old = self.session.get_image(id).unwrap();
                // Java runs in a fresh process. Never reuse a stale Undo snapshot
                // after a pixel edit, resize or processor switch (ImagePlus.java:1997).
                doc.inherit_snapshot_from(old);
                if *old != doc {
                    if (old.width, old.height) != size {
                        self.image_views.remove(&id);
                    }
                    *self.session.get_image_mut(id).unwrap() = doc;
                    self.texture_cache.remove(&id);
                    self.session.set_dirty(id, true);
                }
                id
            } else {
                let id = self.session.insert_doc(doc);
                self.session.set_dirty(id, true);
                id
            };
            self.image_views
                .entry(id)
                .or_insert_with(|| ImageView::new(size.0, size.1));
            if Some(i) == out.active {
                selected = Some(id);
            }
        }
        if let Some(id) = selected {
            let _ = self.session.set_active_image(id);
        }
        self.macro_editor.results = out.results_tsv;
        self.macro_editor.log = out.log;
        self.macro_editor.status = format!("Finished {}", out.return_value);
    }
    pub(super) fn show_macro_editor(&mut self, ctx: &egui::Context) {
        if self.macro_editor.running() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        if !self.macro_editor.open {
            return;
        }
        let title = self
            .macro_editor
            .path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("Macro.ijm");
        let title = format!(
            "{}{} — Macro Editor",
            title,
            if self.macro_editor.dirty() { " *" } else { "" }
        );
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("macro_editor"),
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([680., 560.]),
            |ctx, class| {
                if class != egui::ViewportClass::Embedded
                    && ctx.input(|i| i.viewport().close_requested())
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.macro_editor.request_close(false);
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    if self.macro_editor.confirm_close {
                        ui.heading("Save changes to the macro?");
                        ui.horizontal(|ui| {
                            let save = ui.button("Save").clicked();
                            let discard = ui.button("Discard").clicked();
                            if discard || (save && self.macro_editor.save_dialog(false)) {
                                let quit = self.macro_editor.quit;
                                self.macro_editor.confirm_close = false;
                                self.macro_editor.open = false;
                                self.macro_editor.source = self.macro_editor.saved.clone();
                                if quit {
                                    self.request_quit();
                                }
                            } else if ui.button("Cancel").clicked() {
                                self.macro_editor.confirm_close = false;
                            }
                        });
                        ui.label(&self.macro_editor.status);
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        let editor = &mut self.macro_editor;
                        if ui
                            .add_enabled(
                                !editor.dirty() && !editor.running(),
                                egui::Button::new("Open…"),
                            )
                            .on_disabled_hover_text("Save or close your current edits first.")
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("ImageJ macro", &["ijm"])
                                .pick_file()
                            {
                                if let Err(e) = editor.load(&path) {
                                    editor.status = e.to_string();
                                }
                            }
                        }
                        if ui.button("Save").clicked() {
                            editor.save_dialog(false);
                        }
                        if ui.button("Save As…").clicked() {
                            editor.save_dialog(true);
                        }
                        if ui.button("Append recording").clicked() {
                            self.import_recording();
                        }
                        ui.checkbox(&mut self.macro_editor.record_focus, "Record focus");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Argument");
                        ui.text_edit_singleline(&mut self.macro_editor.argument);
                        if self.macro_editor.running() {
                            if ui.button("Stop").clicked() {
                                self.macro_editor.cancel();
                            }
                        } else if ui.button("Run trusted macro").clicked() {
                            if let Err(e) = self.run_macro() {
                                self.macro_editor.status = e;
                            }
                        }
                    });
                    ui.label("Macros can change files and close images. Run only code you trust.");
                    egui::ScrollArea::vertical()
                        .id_salt("source")
                        .max_height(ui.available_height() * 0.55)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.macro_editor.source)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(15),
                            );
                        });
                    egui::ScrollArea::both().id_salt("output").show(ui, |ui| {
                        ui.label(&self.macro_editor.status);
                        ui.strong("Log");
                        ui.monospace(&self.macro_editor.log);
                        ui.strong("Results");
                        ui.monospace(&self.macro_editor.results);
                    });
                });
            },
        );
    }
}
