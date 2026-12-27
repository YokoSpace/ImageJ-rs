use super::{ImageJApp, ImageView};
use ij_core::ImageDocument;
use ij_io::{
    ImageFileFormat, IoError,
    sequence::{self, Export, Selection},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, TryRecvError},
    },
};

pub struct SequenceDialog {
    pub directory: String,
    pub name: String,
    pub filter: String,
    pub start: usize,
    pub count: usize,
    pub step: usize,
    pub digits: usize,
    pub labels: bool,
    pub format: ImageFileFormat,
    source: Option<ImageDocument>,
    conflicts: Vec<PathBuf>,
}
impl SequenceDialog {
    fn recording(&self) -> String {
        use ij_session::{macro_option, macro_string};
        let dir = macro_string(&self.directory);
        if self.source.is_some() {
            let format = format!("{:?}", self.format).to_uppercase();
            format!(
                r#"run("Image Sequence... ", "dir=[{dir}] format={format} name={} start={} digits={}{}");"#,
                macro_string(&macro_option(&self.name)), self.start, self.digits,
                if self.labels { " use" } else { "" }
            )
        } else {
            format!(
                r#"File.openSequence("{dir}", "start={} count={} step={} filter={}");"#,
                self.start, self.count, self.step, macro_string(&macro_option(&self.filter))
            )
        }
    }

    fn export(&self) -> Export<'_> {
        Export {
            format: self.format,
            name: Some(&self.name),
            start: self.start,
            digits: self.digits,
        }
    }
    fn run(
        self,
        overwrite: bool,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Option<ImageDocument>, IoError> {
        let dir = PathBuf::from(&self.directory);
        if let Some(doc) = &self.source {
            sequence::save_with_labels(
                &dir,
                doc,
                &self.export(),
                self.labels,
                overwrite,
                progress,
            )?;
            Ok(None)
        } else {
            sequence::open_sequence(
                &dir,
                &Selection {
                    filter: &self.filter,
                    start: self.start,
                    count: self.count,
                    step: self.step,
                },
                progress,
            )
            .map(Some)
        }
    }
}

pub(super) struct Job {
    recording: String,
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicUsize>,
    result: mpsc::Receiver<Result<Option<ImageDocument>, IoError>>,
}

impl ImageJApp {
    pub(crate) fn open_sequence_dialog(&mut self, save: bool) {
        if self.sequence_job.is_some() || self.sequence.is_some() {
            return;
        }
        let source = if save {
            self.session.active_doc().ok().cloned()
        } else {
            None
        };
        let name = source
            .as_ref()
            .map(|d| {
                d.title
                    .rsplit_once('.')
                    .map_or(d.title.as_str(), |p| p.0)
                    .to_owned()
            })
            .unwrap_or_default();
        let hyper = source.as_ref().is_some_and(ImageDocument::is_hyperstack);
        self.sequence = Some(SequenceDialog {
            directory: String::new(),
            name,
            filter: String::new(),
            start: usize::from(!save),
            count: 0,
            step: 1,
            digits: if hyper { 3 } else { 4 },
            labels: false,
            format: ImageFileFormat::Tiff,
            source,
            conflicts: Vec::new(),
        });
    }
    pub fn cancel_sequence(&mut self) {
        self.sequence = None;
        if let Some(job) = &self.sequence_job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn sequence_running(&self) -> bool {
        self.sequence_job.is_some()
    }
    pub fn submit_sequence(&mut self) {
        let Some(mut dialog) = self.sequence.take() else {
            return;
        };
        let dir = PathBuf::from(&dialog.directory);
        if !dir.is_dir() {
            self.dialogs.last_error = Some("Directory not found".into());
            self.sequence = Some(dialog);
            return;
        }
        let mut overwrite = false;
        if let Some(doc) = &dialog.source {
            let plan = if dialog.labels {
                sequence::label_destinations
            } else {
                sequence::destinations
            };
            let paths = match plan(&dir, doc, &dialog.export()) {
                Ok(paths) => paths,
                Err(e) => {
                    self.dialogs.last_error = Some(e.to_string());
                    self.sequence = Some(dialog);
                    return;
                }
            };
            let conflicts: Vec<_> = paths.into_iter().filter(|p| p.exists()).collect();
            if !conflicts.is_empty() && conflicts != dialog.conflicts {
                dialog.conflicts = conflicts;
                self.sequence = Some(dialog);
                return;
            }
            overwrite = !conflicts.is_empty();
        }
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicUsize::new(0));
        self.sequence_job = Some(Job {
            recording: dialog.recording(),
            cancel: cancel.clone(),
            percent: percent.clone(),
            result,
        });
        std::thread::spawn(move || {
            let result = dialog.run(overwrite, |i, n| {
                percent.store(i.saturating_mul(100) / n.max(1), Ordering::Relaxed);
                !cancel.load(Ordering::Relaxed)
            });
            let _ = tx.send(result);
        });
    }

    pub(super) fn render_sequence(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.sequence_job {
            let cancelled = job.cancel.load(Ordering::Relaxed);
            match job.result.try_recv() {
                Err(TryRecvError::Empty) => {
                    let fraction = job.percent.load(Ordering::Relaxed) as f32 / 100.;
                    egui::Window::new("Image Sequence")
                        .collapsible(false)
                        .show(ctx, |ui| {
                            ui.add(egui::ProgressBar::new(fraction).show_percentage());
                            if ui
                                .add_enabled(
                                    !cancelled && fraction < 1.,
                                    egui::Button::new("Cancel"),
                                )
                                .clicked()
                            {
                                self.cancel_sequence();
                            }
                        });
                    ctx.request_repaint_after(std::time::Duration::from_millis(40));
                    return;
                }
                Ok(Ok(Some(doc))) if !cancelled && self.pending_close.is_none() => {
                    self.session.macro_recorder.push(job.recording.clone());
                    let view = ImageView::new(doc.width, doc.height);
                    let id = self.session.insert_doc(doc);
                    self.image_views.insert(id, view);
                    self.status_message = "Opened image sequence".into();
                }
                Ok(Ok(None)) if !cancelled => {
                    self.session.macro_recorder.push(job.recording.clone());
                    self.status_message = "Saved image sequence".into();
                }
                _ if cancelled => self.status_message = "Image sequence cancelled".into(),
                Ok(Err(e)) => self.dialogs.last_error = Some(e.to_string()),
                Err(_) => self.dialogs.last_error = Some("Image sequence worker stopped".into()),
                _ => {}
            }
            self.sequence_job = None;
        }
        let Some(d) = &mut self.sequence else { return };
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        let title = if d.source.is_some() {
            "Save Image Sequence"
        } else {
            "Open Image Sequence"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .vscroll(true)
            .show(ctx, |ui| {
                if let Some(path) = d.conflicts.first() {
                    ui.label(format!(
                        "Overwrite {} existing file(s), including {}?",
                        d.conflicts.len(),
                        path.display()
                    ));
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Directory");
                        ui.text_edit_singleline(&mut d.directory);
                        if ui.button("Browse...").clicked() {
                            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                d.directory = path.display().to_string();
                            }
                        }
                    });
                    if let Some(doc) = &d.source {
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            ui.text_edit_singleline(&mut d.name);
                            egui::ComboBox::from_id_salt("sequence_format")
                                .selected_text(format!("{:?}", d.format))
                                .show_ui(ui, |ui| {
                                    for f in [
                                        ImageFileFormat::Bmp,
                                        ImageFileFormat::Gif,
                                        ImageFileFormat::Jpeg,
                                        ImageFileFormat::Png,
                                        ImageFileFormat::Tiff,
                                    ] {
                                        ui.selectable_value(&mut d.format, f, format!("{f:?}"));
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut d.digits)
                                    .range(1..=8)
                                    .prefix("Digits "),
                            );
                            if !doc.is_hyperstack() {
                                ui.add(egui::DragValue::new(&mut d.start).prefix("Start At "));
                                ui.checkbox(&mut d.labels, "Use slice labels as file names");
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.label("File name contains");
                            ui.text_edit_singleline(&mut d.filter);
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut d.start)
                                    .range(1..=i32::MAX)
                                    .prefix("Start "),
                            );
                            ui.add(egui::DragValue::new(&mut d.count).prefix("Count "))
                                .on_hover_text("0 opens all matching files");
                            ui.add(
                                egui::DragValue::new(&mut d.step)
                                    .range(1..=i32::MAX)
                                    .prefix("Step "),
                            );
                        });
                    }
                }
                ui.horizontal(|ui| {
                    submit = ui
                        .button(if d.conflicts.is_empty() {
                            "OK"
                        } else {
                            "Overwrite"
                        })
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if cancel || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel_sequence();
        } else if submit {
            self.submit_sequence();
            ctx.request_repaint();
        }
    }
}
