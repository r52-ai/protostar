// SPDX-License-Identifier: MIT OR Apache-2.0
//! The workspace switch in the header: Flow, Focus and Motion (ui-design.md,
//! Layout; ADRs 0064 and 0065), and the layout menu at its end. It is the one
//! place that says which layout is in use. A switch moves the panes and
//! nothing else, and each is found as it was left.

use egui::{FontFamily, FontId, Rect, Sense, Stroke, Ui, Vec2, vec2};

use crate::app::App;
use crate::controls;
use crate::icons;
use crate::layout::WORKSPACES;
use crate::theme::{self, token};

/// What each is for, as its button's tip says.
pub(crate) fn about(name: &str) -> &'static str {
    match name {
        "Flow" => "Build and follow a comp: the graph the full height, the settings across under the viewer.",
        "Focus" => "Adjust the picture: the viewer as large as it goes, the settings down the side.",
        _ => "Change it over time: the graph, the viewer and the settings over a full-width timeline.",
    }
}

const HEIGHT: f32 = 24.0;
const PAD: f32 = 2.0;
/// The layout menu's button.
const MORE: f32 = 28.0;

fn font(on: bool) -> FontId {
    FontId::new(theme::UI_SIZE, if on { theme::semibold() } else { FontFamily::Proportional })
}

fn wide(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font(true), token::TEXT).size().x
}

impl App {
    /// A layout in use that isn't a workspace, as the switch names it.
    fn other_layout(&self) -> Option<String> {
        let workspace = WORKSPACES.contains(&self.layout.current.as_str()) && !self.layout.is_own();
        (!workspace).then(|| self.layout.title())
    }

    /// How wide the switch is, with names or with icons alone.
    pub(crate) fn switch_width(&self, ui: &Ui, names: bool) -> f32 {
        let one = |n: &str| if names { wide(ui, n) + 24.0 } else { 32.0 };
        let other = self.other_layout().map_or(0.0, |n| wide(ui, &n).min(110.0) + 24.0);
        WORKSPACES.iter().map(|n| one(n)).sum::<f32>() + other + MORE + 2.0 * PAD
    }

    /// Draws the switch in `rect`, which is [`App::switch_width`] wide.
    pub(crate) fn workspace_switch(&mut self, ui: &mut Ui, rect: Rect, names: bool) {
        let box_ = Rect::from_center_size(rect.center(), vec2(rect.width(), HEIGHT + 2.0 * PAD));
        ui.painter().rect_filled(box_, theme::RADIUS, token::FIELD);
        let other = self.other_layout();
        let changed = self.layout.changed();
        let mut x = box_.min.x + PAD;
        let mut pick = None;
        for name in WORKSPACES.into_iter().map(str::to_owned).chain(other.clone()) {
            let is_other = other.as_ref() == Some(&name) && x > box_.min.x + PAD + 60.0;
            let on = if other.is_some() { is_other } else { self.layout.current == name };
            let names = names || is_other;
            let w = if names { wide(ui, &name).min(if is_other { 110.0 } else { f32::MAX }) + 24.0 } else { 32.0 };
            let r = Rect::from_min_size(egui::pos2(x, box_.min.y + PAD), vec2(w, HEIGHT));
            x += w;
            let resp = ui.interact(r, ui.scope_id().with(("workspace", &name, is_other)), Sense::click());
            let label = if is_other { format!("{name} layout") } else { format!("{name} workspace") };
            resp.widget_info(|| {
                let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, on, &label);
                info.current_text_value = (on && changed).then(|| "panes moved".to_owned());
                info
            });
            let ink = if on {
                token::ACCENT
            } else if resp.hovered() || resp.has_focus() {
                token::TEXT
            } else {
                token::MUTED
            };
            let p = ui.painter();
            if on {
                p.rect_filled(r, 3.0, token::SURFACE_2);
            }
            if resp.has_focus() {
                p.rect_stroke(r, 3.0, Stroke::new(1.0, token::TEXT), egui::StrokeKind::Inside);
            }
            if names {
                let text = controls::elide(p, &name, font(on), ink, w - 22.0);
                p.galley(r.center() - text.size() / 2.0, text, ink);
            } else {
                icons::workspace(p, Rect::from_center_size(r.center(), Vec2::splat(16.0)), &name, ink);
            }
            if on && changed {
                // Its panes have been moved: a broken line, unlike the dot
                // of a comp that isn't saved.
                let line = [r.left_bottom() + vec2(9.0, -2.5), r.right_bottom() + vec2(-9.0, -2.5)];
                p.extend(egui::Shape::dashed_line(&line, Stroke::new(1.0, token::ACCENT), 3.0, 3.0));
            }
            let about = if is_other { "The layout in use." } else { about(&name) };
            let tip = if on && changed {
                "\nYou have moved its panes. Reset layout, in the menu beside it, puts them back."
            } else {
                ""
            };
            let resp = resp.on_hover_text(format!("{about}{tip}"));
            let over = self.library.on;
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && (!on || over) {
                self.library.on = false;
                if !is_other {
                    pick = Some(name);
                }
            }
        }
        let more = Rect::from_min_max(egui::pos2(x, box_.min.y + PAD), box_.max - vec2(PAD, PAD));
        self.layout_menu(ui, more);
        if let Some(n) = pick {
            self.use_layout(&n);
        }
    }
}
