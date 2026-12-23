// SPDX-License-Identifier: MIT OR Apache-2.0
//! The playback cache's size and its readout by the ruler (ui-design.md,
//! Viewer; ADR 0065): how much of the range is held, how much room it
//! takes, and what to do about it.

use std::sync::{Arc, OnceLock};

use egui::{Align2, FontId, Rect, RichText, Sense, Ui, pos2, vec2};

use crate::play::KEEP;
use crate::theme::{self, token};

const GB: f64 = (1u64 << 30) as f64;

/// The room played frames may take.
#[derive(Clone, Debug, Default)]
pub struct Size {
    /// In GB, as the artist set it; 0 is by the card's memory.
    pub gb: f64,
    /// Pre-render one window when a still frame settles.
    pub look_ahead: bool,
    pub disk: Option<protostar_nodes::proxy_store::ProxyStore>,
    pub proxy_gb: u32,
    card: Arc<OnceLock<Option<u64>>>,
}

/// The size for a card with `memory` bytes: a third of it, as the engine's
/// own cache, the comp being rendered and other programs need the rest.
#[must_use]
pub fn by_card(memory: Option<u64>) -> f64 {
    match memory.map(|m| m as f64 / GB) {
        // Built-in graphics say what they set aside, not what they can use.
        Some(m) if m >= 3.0 => ((m / 3.0 * 2.0).round() / 2.0).min(32.0),
        _ => KEEP as f64 / GB,
    }
}

impl Size {
    /// Asks the system about the card `name`, on a thread.
    pub fn find(&self, name: String) {
        let card = Arc::clone(&self.card);
        // Without a thread the size stays the one for an unknown card.
        let _ = std::thread::Builder::new().name("protostar-card".into()).spawn(move || {
            let _ = card.set(protostar_gpu::card_memory(&name));
        });
    }

    fn card(&self) -> Option<u64> {
        self.card.get().copied().flatten()
    }

    /// The size in force, in GB.
    #[must_use]
    pub fn now(&self) -> f64 {
        if self.gb > 0.0 { self.gb } else { by_card(self.card()) }
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        (self.now() * GB) as usize
    }

    pub fn set_disk_budget(&mut self, gb: u32) {
        self.proxy_gb = gb.min(64);
        if let Some(store) = &self.disk {
            store.set_budget(u64::from(self.proxy_gb) << 30);
        }
    }

    fn disk_controls(&mut self, ui: &mut Ui) {
        let Some(store) = self.disk.clone() else { return };
        ui.separator();
        let stats = store.status();
        let mut enabled = self.proxy_gb != 0;
        ui.horizontal(|ui| {
            let tip = format!(
                "Reuse Half and Quarter Read tiles across sessions. Full resolution uses the originals.\n{}",
                store.folder().display()
            );
            if ui.checkbox(&mut enabled, "EXR disk cache").on_hover_text(tip).changed() {
                self.set_disk_budget(if enabled { 8 } else { 0 });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!stats.busy, egui::Button::new("Purge proxies"))
                    .on_hover_text("Turn off disk caching and remove local proxy tiles. Source files stay untouched.")
                    .clicked()
                {
                    self.proxy_gb = 0;
                    store.purge();
                }
            });
        });
        if self.proxy_gb != 0 {
            ui.horizontal(|ui| {
                ui.label("Limit");
                for gb in [2, 4, 8, 16, 32, 64] {
                    if ui.selectable_label(self.proxy_gb == gb, gb.to_string()).clicked() {
                        self.set_disk_budget(gb);
                    }
                }
                ui.label("GB");
            });
        }
        if let Some(error) = &stats.error {
            ui.label(RichText::new("Disk cache unavailable").color(token::WARN)).on_hover_text(error);
        } else if stats.busy || stats.queued > 0 {
            ui.weak(if stats.busy { "Updating disk cache…" } else { "Saving proxies…" });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        } else if self.proxy_gb > 0 || stats.bytes > 0 {
            let usage = if stats.bytes < 1 << 30 {
                format!("{} MB", stats.bytes.div_ceil(1 << 20))
            } else {
                format!("{:.2} GB", stats.bytes as f64 / GB)
            };
            let note = if self.proxy_gb > 0 {
                format!("{usage} used · {} tiles reused", stats.hits)
            } else {
                format!("{usage} retained on disk")
            };
            ui.weak(note).on_hover_text(format!(
                "This session · {} saved · {} misses · {} skipped",
                stats.writes, stats.misses, stats.skipped
            ));
        }
    }

    /// The most that can be asked for.
    fn most(&self) -> f64 {
        self.card().map_or(64.0, |m| (m as f64 / GB * 0.8).max(by_card(Some(m))).round())
    }
}

/// What the cache holds, for its readout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    /// Frames of the range held, and the range's length.
    pub frames: usize,
    pub of: usize,
    /// Every frame held, in the range or not, in bytes.
    pub bytes: usize,
    /// A frame didn't fit.
    pub full: bool,
    /// The range is being cached.
    pub filling: bool,
}

/// A size to read, to a tenth of a GB.
fn size(gb: f64) -> String {
    crate::fields::show_number((gb * 10.0).round() / 10.0, 1)
}

impl Held {
    /// Whether the cache being full is why some of the range isn't held.
    #[must_use]
    pub fn short(&self) -> bool {
        self.full && self.frames < self.of
    }

    /// `102 of 225 frames, 1.6 of 8 GB`.
    #[must_use]
    pub fn text(&self, room: f64) -> String {
        let (n, of) = (self.frames, self.of);
        if self.short() {
            format!("{n} of {of} frames, {} GB full", size(room))
        } else {
            format!("{n} of {of} frames, {} of {} GB", size(self.bytes as f64 / GB), size(room))
        }
    }
}

/// What was asked of the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    PlayWhenReady,
    /// Cache the range, or stop caching it.
    Range,
    Clear,
}

/// How much the readout says, by the room there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    All,
    Count,
    Mark,
}

const FONT: f32 = 12.0;

impl Says {
    /// The width it takes: that of its longest text, so the ruler beside it
    /// holds still as the cache fills.
    #[must_use]
    pub fn width(self, ui: &Ui, of: usize, room: f64) -> f32 {
        let text = match self {
            Says::All => format!("Cache {of}/{of} · {0} of {0} GB", size(room.max(1.0).trunc() + 0.5)),
            Says::Count => format!("Cache {of}/{of}"),
            Says::Mark => return 30.0,
        };
        ui.painter().layout_no_wrap(text, FontId::monospace(FONT), token::TEXT).size().x + 36.0
    }
}

/// The readout, a button that opens the cache's menu.
pub fn readout(ui: &mut Ui, held: &Held, says: Says, set: &mut Size) -> Option<Do> {
    let room = set.now();
    let size = vec2(says.width(ui, held.of, room), ui.spacing().interact_size.y);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let told = held.text(room);
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Playback cache");
        info.current_text_value = Some(told.clone());
        info
    });
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect, f32::from(crate::controls::CORNER), token::SURFACE_2);
    }
    // As much of the mark is green as of the range is held, as on the ruler.
    let mark = Rect::from_center_size(pos2(rect.min.x + 9.0, rect.center().y), vec2(8.0, 8.0));
    p.rect_filled(mark, 1.0, token::RAIL);
    let part = held.frames as f32 / held.of.max(1) as f32;
    let top = mark.max.y - mark.height() * part.clamp(0.0, 1.0);
    let full = if held.short() { token::WARN } else { token::OK };
    p.rect_filled(Rect::from_min_max(pos2(mark.min.x, top), mark.max), 1.0, full);
    let ink = if held.short() { token::WARN } else { token::MUTED };
    let text = match says {
        Says::All if held.short() => format!("Cache {}/{} · {} GB full", held.frames, held.of, self::size(room)),
        Says::All => {
            let (has, of) = (self::size(held.bytes as f64 / GB), self::size(room));
            format!("Cache {}/{} · {has} of {of} GB", held.frames, held.of)
        }
        Says::Count => format!("Cache {}/{}", held.frames, held.of),
        Says::Mark => String::new(),
    };
    p.text(pos2(rect.min.x + 18.0, rect.center().y), Align2::LEFT_CENTER, text, FontId::monospace(FONT), ink);
    crate::controls::caret(p, pos2(rect.max.x - 9.0, rect.center().y), ink);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    let tip = format!(
        "{} of the {} frames in the play range are rendered and held, so they play at full speed. The green line on \
         the ruler marks them. Click for more.",
        held.frames, held.of
    );
    let r = if open { r } else { r.on_hover_text(tip) };
    let mut out = None;
    let popup = egui::Popup::from_toggle_button_response(&r);
    let popup = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    popup.layout(egui::Layout::top_down(egui::Align::Min)).show(|ui| {
        ui.set_width(270.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("Playback cache").family(theme::semibold()));
        ui.label(RichText::new(&told).color(token::MUTED));
        if held.short() {
            let text = "It is full: the frames it has play at full speed, and the rest render each time. Give it more \
                        room, shorten the range, or play at a ½ proxy.";
            ui.add(egui::Label::new(RichText::new(text).color(token::WARN)).wrap());
        }
        if ui
            .button("Play when ready")
            .on_hover_text("Check media, prepare a head start, then play while the rest renders (Ctrl+P)")
            .clicked()
        {
            out = Some(Do::PlayWhenReady);
            ui.close();
        }
        ui.horizontal(|ui| {
            let (text, tip) = if held.filling {
                ("Stop caching", "Keeps the frames made so far")
            } else {
                ("Cache the range", "Renders the frames that are missing, without playing")
            };
            let may = held.filling || held.frames < held.of;
            if ui.add_enabled(may, egui::Button::new(text)).on_hover_text(tip).clicked() {
                out = Some(Do::Range);
            }
            let tip = "Lets go of every frame held, and frees the card's memory";
            if ui.add_enabled(held.bytes > 0, egui::Button::new("Clear cache")).on_hover_text(tip).clicked() {
                out = Some(Do::Clear);
            }
        });
        ui.checkbox(&mut set.look_ahead, "Look ahead while paused")
            .on_hover_text("After a short pause, prepare up to eight frames for forward playback.");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Size");
            let mut gb = room;
            let w = &mut ui.visuals_mut().widgets;
            for w in [&mut w.inactive, &mut w.hovered] {
                w.weak_bg_fill = token::FIELD;
            }
            let d = egui::DragValue::new(&mut gb).range(0.5..=set.most()).speed(0.1).max_decimals(1).suffix(" GB");
            if ui.add(d).accessible_name("Cache size").changed() {
                set.gb = gb;
            }
            if set.gb > 0.0 && ui.button("Automatic").on_hover_text("By the graphics card's memory").clicked() {
                set.gb = 0.0;
            }
        });
        let by = match set.card() {
            _ if set.gb > 0.0 => "Your own size.".to_owned(),
            Some(m) if m as f64 / GB >= 3.0 => format!("A third of the graphics card's {:.0} GB.", m as f64 / GB),
            _ => "The usual size: this card doesn't say how much it has.".to_owned(),
        };
        let text = format!("{by} A change to the picture, or to the part of it in view, starts the cache again.");
        ui.add(egui::Label::new(RichText::new(text).small().color(token::MUTED)).wrap());
        set.disk_controls(ui);
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_goes_by_the_card() {
        let gb = |x: f64| Some((x * GB) as u64);
        assert_eq!(by_card(gb(23.9)), 8.0);
        assert_eq!(by_card(gb(8.0)), 2.5);
        assert_eq!(by_card(gb(128.0)), 32.0);
        // Unknown, or graphics with little of their own.
        assert_eq!((by_card(None), by_card(gb(0.1))), (2.0, 2.0));
    }

    #[test]
    fn the_readout_says_how_much_and_when_it_is_full() {
        let h = Held { frames: 102, of: 225, bytes: (1.63 * GB) as usize, ..Held::default() };
        assert_eq!(h.text(8.0), "102 of 225 frames, 1.6 of 8 GB");
        let full = Held { full: true, ..h };
        assert_eq!(full.text(2.0), "102 of 225 frames, 2 GB full");
        // The whole range is held: that nothing more fits is no trouble.
        assert!(!Held { frames: 225, ..full }.short());
    }
}
