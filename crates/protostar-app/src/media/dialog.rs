// SPDX-License-Identifier: MIT OR Apache-2.0
//! Review Read paths and propose a replacement before making any edits.
use std::collections::BTreeMap;
use std::path::Path;

use egui::{Context, RichText, Ui};

use super::{Check, Edit, Media, Preview, Source, Task};
use crate::theme::token;

impl Media {
    pub fn show(&mut self) {
        self.open = true;
        if !self.reads.is_empty() && self.pending.is_none() {
            self.start(Task::Monitor);
        }
    }

    pub fn close(&mut self) {
        if self.edit.is_some() {
            self.cancel();
        }
        self.edit = None;
        self.open = false;
        self.error = None;
    }

    pub fn notice(&mut self, ui: &mut Ui) {
        if self.dismissed || self.open {
            return;
        }
        let bad = self.checks.values().filter(|r| r.problem.is_some()).count();
        if bad == 0 && self.changed.is_empty() {
            return;
        }
        egui::Panel::top("media changes")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(token::SURFACE_1).inner_margin(egui::Margin::symmetric(10, 4)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if bad > 0 {
                        ui.colored_label(token::WARN, format!("Missing or incomplete media · {bad}"));
                    } else {
                        ui.colored_label(token::TEXT, "Media changed · Preview refreshed");
                    }
                    if ui.small_button("Review media").clicked() {
                        self.show();
                    }
                    if ui.small_button("Dismiss").clicked() {
                        self.dismissed = true;
                    }
                });
            });
    }

    pub fn dialog(&mut self, ctx: &Context, vars: &BTreeMap<String, String>, file_dialogs: bool) -> bool {
        if !self.open {
            return false;
        }
        let mut close = false;
        let mut refresh = false;
        let id = egui::Id::unique("media relink");
        let screen = ctx.content_rect().size();
        // Keep the fields and actions under the pointer as results arrive.
        let top = ((screen.y - 540.) * 0.42).max(8.);
        let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, egui::vec2(0., top));
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            ui.set_width((screen.x - 64.).clamp(300., 680.));
            ui.horizontal(|ui| {
                ui.heading("Media & relink");
                let count = self.reads.len();
                ui.colored_label(token::MUTED, format!("{count} {}", if count == 1 { "Read" } else { "Reads" }));
                if self.pending.is_some() {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
            ui.separator();
            if self.reads.is_empty() {
                ui.label("Set a Read file to check its media here.");
            } else if self.edit.is_some() {
                self.editor(ui, vars, file_dialogs);
            } else {
                refresh = self.inventory(ui);
            }
            if let Some(error) = &self.error {
                ui.colored_label(token::ERROR, error);
            }
        });
        if close || modal.should_close() {
            self.dismissed = true;
            self.changed.clear();
            self.close();
        }
        refresh
    }

    fn inventory(&mut self, ui: &mut Ui) -> bool {
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(self.pending.is_none(), egui::Button::new("Check now")).clicked() {
                self.start(Task::Monitor);
            }
            let reload = "Force a fresh read even if file dates and sizes are unchanged (U).";
            if ui.button("Reload media").on_hover_text(reload).clicked() {
                self.cancel();
                self.start(Task::Monitor);
                refresh = true;
            }
            let help = "Relink every matching Read, including inside groups.";
            if ui.button("Replace folder…").on_hover_text(help).clicked() {
                let root = Path::new(&self.reads[0].full).parent().unwrap_or(Path::new(""));
                let from = root.to_string_lossy().into_owned();
                self.cancel();
                self.edit = Some(Edit { from, ..Edit::default() });
            }
        });
        ui.add_space(4.);
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("media list")
            .max_height(ui.ctx().content_rect().height() * 0.52)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for source in &self.reads {
                    ui.push_id(source.id, |ui| {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(&source.name);
                            if self.changed.contains(&source.full) {
                                ui.colored_label(token::ACCENT, "Changed");
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Relink…").clicked() {
                                    selected = Some(Edit {
                                        one: Some(source.id),
                                        from: source.path.clone(),
                                        to: String::new(),
                                    });
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            if let Some(check) = self.checks.get(&source.full) {
                                status(ui, check);
                            } else {
                                ui.weak("Checking…");
                            }
                        });
                        path_label(ui, &source.path, &source.full);
                    });
                }
            });
        ui.separator();
        let note =
            "Checks file dates, sizes and sequence gaps every 5 seconds. Use Reload media if dates were preserved.";
        ui.label(RichText::new(note).small().color(token::MUTED));
        if let Some(edit) = selected {
            self.cancel();
            self.edit = Some(edit);
        }
        refresh
    }

    fn editor(&mut self, ui: &mut Ui, vars: &BTreeMap<String, String>, file_dialogs: bool) {
        let mut edit = self.edit.clone().unwrap();
        let folder = edit.one.is_none();
        let applying = self.pending == Some(Task::Apply);
        ui.add_enabled_ui(!applying, |ui| {
            if folder {
                ui.strong("Replace a folder and keep its subfolders");
                ui.weak("Matches expanded Read paths and replaces their prefix, including variables.");
                field(ui, "Original folder", &mut edit.from, true, file_dialogs);
            } else {
                ui.strong("Relink one Read");
                path_label(ui, &edit.from, &edit.from);
            }
            field(ui, if folder { "New folder" } else { "New path" }, &mut edit.to, folder, file_dialogs);
        });
        if self.edit.as_ref() != Some(&edit) {
            self.cancel();
            self.edit = Some(edit.clone());
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back").clicked() {
                self.cancel();
                self.edit = None;
            } else if ui.add_enabled(self.pending.is_none(), egui::Button::new("Preview")).clicked() {
                self.cancel();
                match edit.targets(&self.reads, vars) {
                    Ok(targets) => {
                        self.preview = Some(Preview { targets, checks: BTreeMap::new() });
                        self.start(Task::Preview);
                    }
                    Err(e) => self.error = Some(e),
                }
            } else if ui
                .add_enabled(
                    self.pending.is_none() && self.preview.as_ref().is_some_and(Preview::valid),
                    egui::Button::new("Apply relink"),
                )
                .clicked()
            {
                self.start(Task::Apply);
            }
        });
        if let Some(preview) = &self.preview
            && self.pending != Some(Task::Preview)
        {
            ui.separator();
            ui.strong(format!("Review changes · {}", preview.targets.len()));
            egui::ScrollArea::vertical()
                .id_salt("media preview")
                .max_height(ui.ctx().content_rect().height() * 0.32)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for target in &preview.targets {
                        let old = self.reads.iter().find(|s| s.id == target.id).unwrap();
                        ui.separator();
                        ui.strong(&old.name);
                        row(ui, "From", old, self.checks.get(&old.full));
                        row(ui, "To", target, preview.checks.get(&target.full));
                    }
                });
            if preview.valid() {
                ui.weak("First image checked. Timing and grades stay in place. Undo restores all paths together.");
            } else {
                ui.colored_label(token::WARN, "Fix unavailable files and gaps before applying.");
            }
        }
    }
}

fn status(ui: &mut Ui, check: &Check) {
    ui.colored_label(if check.problem.is_some() { token::WARN } else { token::MUTED }, &check.summary);
    if let Some(reason) = &check.problem {
        ui.add(egui::Label::new(RichText::new(reason).color(token::WARN)).truncate()).on_hover_text(reason);
    }
}

fn path_label(ui: &mut Ui, path: &str, full: &str) {
    let tip = if path == full { path.to_owned() } else { format!("{path}\n{full}") };
    ui.add(egui::Label::new(RichText::new(path).monospace().small().color(token::MUTED)).truncate()).on_hover_text(tip);
}

fn row(ui: &mut Ui, label: &str, source: &Source, check: Option<&Check>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        if let Some(check) = check {
            status(ui, check);
        }
    });
    path_label(ui, &source.path, &source.full);
}

fn field(ui: &mut Ui, label: &str, text: &mut String, folder: bool, dialogs: bool) {
    ui.horizontal(|ui| {
        let l = ui.add_sized([110., 22.], egui::Label::new(label));
        let width = ui.available_width() - if dialogs { 86. } else { 0. };
        ui.add(egui::TextEdit::singleline(text).desired_width(width.max(85.)).hint_text(if folder {
            "Folder path"
        } else {
            "File or sequence, e.g. plate.####.exr"
        }))
        .labelled_by(l.id);
        if dialogs && ui.button("Browse…").clicked() {
            let picker = rfd::FileDialog::new().set_title(label);
            if folder {
                if let Some(dir) = picker.pick_folder() {
                    *text = dir.to_string_lossy().replace('\\', "/");
                }
            } else if let Some(file) = picker.pick_file() {
                *text = crate::app::as_sequence(&file);
            }
        }
    });
}
