// SPDX-License-Identifier: MIT OR Apache-2.0
//! The docked panes on screen, and the header's menu of layouts
//! (ui-design.md, Layout; ADR 0052). A tab is dragged to move its pane; an
//! edge between panes is dragged to size them; the layout's menu names and
//! recalls the result.

use std::collections::HashMap;

use egui::{Align2, Color32, FontId, Response, RichText, Sense, Stroke, Ui, WidgetText, vec2};
use egui_tiles::{Behavior, EditAction, SimplificationOptions, TabState, Tabs, TileId, Tiles, UiResponse};

use crate::app::App;
use crate::ask::Ask;
use crate::icons;
use crate::layout::{self, BUILT_IN, Pane, WORKSPACES};
use crate::theme::{self, token};

/// The panes while they draw. The tree is out of the app meanwhile, so what
/// the panes ask for waits until it is back.
struct Dock<'a> {
    app: &'a mut App,
    asks: Vec<Ask>,
    open: Option<(TileId, Pane)>,
    close: Option<Pane>,
    /// How each tab bar's tabs fit, by its pane's tile. Found before the
    /// panes are drawn: while one is, it isn't among the tiles.
    fits: HashMap<TileId, Fit>,
    /// A tab to bring to the front.
    front: Option<TileId>,
    edited: bool,
}

/// A tab's icon, with the space after it.
const ICON: f32 = 20.0;

/// The tabs of a pane as they fit: whether with their icons, and which have
/// no room at all.
#[derive(Clone, Debug, Default, PartialEq)]
struct Fit {
    /// The tabs with room for their icons.
    icons: Vec<TileId>,
    hidden: Vec<TileId>,
}

/// A tab's width without its icon, the same in front and behind.
fn tab_width(ui: &Ui, pane: Pane) -> f32 {
    let text = ui.painter().layout_no_wrap(pane.label().to_owned(), theme::bold(theme::UI_SIZE), token::TEXT);
    text.size().x + 18.0
}

/// No tab is cut: first the icons go, then the last tabs, but never the one
/// in front.
fn fit_tabs(ui: &Ui, tiles: &Tiles<Pane>, tabs: TileId) -> Fit {
    let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(t))) = tiles.get(tabs) else {
        return Fit::default();
    };
    let Some(rect) = tiles.rect(tabs) else { return Fit::default() };
    let room = rect.width() - 36.0;
    let all: Vec<(TileId, f32)> =
        t.children.iter().filter_map(|id| Some((*id, tab_width(ui, *tiles.get_pane(id)?)))).collect();
    let wide: f32 = all.iter().map(|(_, w)| w).sum();
    if wide + ICON * all.len() as f32 <= room {
        return Fit { icons: all.iter().map(|(id, _)| *id).collect(), hidden: Vec::new() };
    }
    if wide <= room {
        return Fit::default();
    }
    let front = |id: &TileId| t.active == Some(*id);
    let mut left = room - 68.0 - all.iter().find(|(id, _)| front(id)).map_or(0.0, |(_, w)| *w);
    let mut hidden = Vec::new();
    for (id, w) in all.iter().filter(|(id, _)| !front(id)) {
        if hidden.is_empty() && *w <= left {
            left -= w;
        } else {
            hidden.push(*id);
        }
    }
    Fit { icons: Vec::new(), hidden }
}

/// Every tab bar's.
fn fits(ui: &Ui, tree: &egui_tiles::Tree<Pane>) -> HashMap<TileId, Fit> {
    tree.tiles.tile_ids().map(|id| (id, fit_tabs(ui, &tree.tiles, id))).filter(|(_, f)| *f != Fit::default()).collect()
}

impl Behavior<Pane> for Dock<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _tile: TileId, pane: &mut Pane) -> UiResponse {
        let asks = self.app.pane(ui, *pane);
        self.asks.extend(asks);
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> WidgetText {
        pane.label().into()
    }

    fn tab_ui(
        &mut self,
        tiles: &mut Tiles<Pane>,
        ui: &mut Ui,
        id: egui::Id,
        tile: TileId,
        state: &TabState,
    ) -> Response {
        let Some(pane) = tiles.get_pane(&tile).copied() else {
            return ui.interact(egui::Rect::NOTHING, id, Sense::hover());
        };
        if self.fits.values().any(|f| f.hidden.contains(&tile)) {
            // It is in the menu at the end.
            return ui.interact(egui::Rect::NOTHING, id, Sense::hover());
        }
        let font =
            FontId::new(theme::UI_SIZE, if state.active { theme::semibold() } else { egui::FontFamily::Proportional });
        let text = ui.painter().layout_no_wrap(pane.label().to_owned(), font, Color32::PLACEHOLDER);
        let icon = if self.fits.values().any(|f| f.icons.contains(&tile)) { ICON } else { 0.0 };
        let (_, rect) = ui.allocate_space(vec2(tab_width(ui, pane) + icon, ui.available_height()));
        let r = ui.interact(rect, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, state.active, pane.label()));
        if ui.is_rect_visible(rect) && !state.is_being_dragged {
            let colour = if state.active || r.hovered() || r.has_focus() { token::TEXT } else { token::MUTED };
            if icon > 0.0 {
                let at = egui::pos2(rect.min.x + 16.0, rect.center().y);
                icons::pane(ui.painter(), egui::Rect::from_center_size(at, egui::Vec2::splat(14.0)), pane, colour);
            }
            let at = Align2::CENTER_CENTER.align_size_within_rect(text.size(), rect.with_min_x(rect.min.x + icon)).min;
            ui.painter().galley(at, text, colour);
            if state.active {
                // Under the front tab: lit where the keys go, which is the
                // pane the pointer was last over.
                let line = rect.x_range().shrink(6.0);
                let ink = if self.app.has_keys(pane) { token::ACCENT } else { token::MUTED.gamma_multiply(0.6) };
                ui.painter().hline(line, rect.max.y - 1.0, Stroke::new(2.0, ink));
            }
            if r.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(2.0),
                    5.0,
                    Stroke::new(1.5, token::TEXT),
                    egui::StrokeKind::Inside,
                );
            }
        }
        r.context_menu(|ui| {
            if ui.button(format!("Close {}", pane.label())).clicked() {
                self.close = Some(pane);
            }
        });
        r
    }

    /// The panes the layout doesn't have, to open in this place.
    fn top_bar_right_ui(&mut self, tiles: &Tiles<Pane>, ui: &mut Ui, tile: TileId, _tabs: &Tabs, _scroll: &mut f32) {
        ui.add_space(4.0);
        let more = egui::Button::new(RichText::new("+").size(16.0).color(token::MUTED)).frame(false);
        let menu = egui::containers::menu::MenuButton::from_button(more);
        let (r, _) = menu.ui(ui, |ui| {
            let mut any = false;
            for p in Pane::ALL {
                if tiles.find_pane(&p).is_none() {
                    any = true;
                    if ui.button(p.label()).clicked() {
                        self.open = Some((tile, p));
                    }
                }
            }
            if !any {
                ui.label(RichText::new("Every pane is open.").color(token::MUTED));
            }
        });
        r.on_hover_text("Open a pane here. Drag a tab to move one.")
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add a pane"));
        // The tabs there is no room for.
        let hidden = self.fits.get(&tile).map(|f| f.hidden.clone()).unwrap_or_default();
        if hidden.is_empty() {
            return;
        }
        // In a very narrow pane the caret alone.
        let short = ui.max_rect().width() < 200.0;
        let more = RichText::new(if short { "    " } else { "More     " }).color(token::MUTED);
        let more = ui.add(egui::Button::new(more).frame_when_inactive(false));
        more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "More tabs"));
        crate::controls::caret(ui.painter(), more.rect.right_center() - vec2(12.0, 0.0), token::MUTED);
        egui::Popup::menu(&more).show(|ui| {
            ui.set_min_width(130.0);
            for id in hidden {
                let Some(pane) = tiles.get_pane(&id) else { continue };
                if ui.button(pane.label()).clicked() {
                    self.front = Some(id);
                }
            }
        });
        more.on_hover_text("The tabs there is no room for");
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        28.0
    }

    fn gap_width(&self, _style: &egui::Style) -> f32 {
        4.0
    }

    fn min_size(&self) -> f32 {
        120.0
    }

    fn simplification_options(&self) -> SimplificationOptions {
        layout::SIMPLIFY
    }

    fn tab_bar_color(&self, _visuals: &egui::Visuals) -> Color32 {
        token::SURFACE_1
    }

    fn tab_bar_hline_stroke(&self, _visuals: &egui::Visuals) -> Stroke {
        Stroke::NONE
    }

    fn resize_stroke(&self, ui: &Ui, id: egui::Id, state: egui::HighlightState) -> Stroke {
        let idle = Stroke::new(self.gap_width(ui.style()), token::WINDOW);
        ui.resize_line_stroke(id, state, idle)
    }

    fn drag_preview_stroke(&self, _visuals: &egui::Visuals) -> Stroke {
        Stroke::new(1.5, token::ACCENT)
    }

    fn drag_preview_color(&self, _visuals: &egui::Visuals) -> Color32 {
        token::ACCENT.gamma_multiply(0.15)
    }

    fn cycle_tabs_with_keyboard(&self) -> bool {
        false
    }

    fn on_edit(&mut self, _edit: EditAction) {
        self.edited = true;
    }
}

impl App {
    /// The panes, as docked.
    pub(crate) fn docked(&mut self, ui: &mut Ui) {
        self.layers.shown = self.layout.shows(Pane::Layers);
        let mut tree = std::mem::replace(&mut self.layout.tree, layout::no_tree());
        let mut dock = Dock {
            app: self,
            asks: Vec::new(),
            open: None,
            close: None,
            fits: fits(ui, &tree),
            front: None,
            edited: false,
        };
        tree.ui(&mut dock, ui);
        if fits(ui, &tree) != dock.fits {
            // The panes changed size: once more, with what fits now.
            ui.ctx().request_discard("tabs that fit");
        }
        let Dock { asks, open, close, front, mut edited, .. } = dock;
        if let Some(id) = front {
            tree.make_active(|t, _| t == id);
            edited = true;
        }
        if let Some((tabs, pane)) = open {
            let id = tree.tiles.insert_pane(pane);
            tree.move_tile_to_container(id, tabs, usize::MAX, false);
            edited = true;
        }
        self.layout.tree = tree;
        if let Some(p) = close {
            self.layout.hide(p);
            edited = true;
        }
        if edited {
            self.save_layout();
        }
        self.refresh_images();
        self.answer(asks, &ui.ctx().clone());
    }

    /// The button at the switch's end, and the layouts under it.
    pub(crate) fn layout_menu(&mut self, ui: &mut Ui, at: egui::Rect) {
        let r = ui.interact(at, ui.scope_id().with("layout menu"), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Layout"));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
        let ink = if r.hovered() || r.has_focus() || open { token::TEXT } else { token::MUTED };
        if r.hovered() || open {
            ui.painter().rect_filled(at, 3.0, token::SURFACE_2);
        }
        if r.has_focus() {
            ui.painter().rect_stroke(at, 3.0, Stroke::new(1.0, token::TEXT), egui::StrokeKind::Inside);
        }
        for i in [-1.0, 0.0, 1.0] {
            ui.painter().circle_filled(at.center() + vec2(i * 5.0, 0.0), 1.5, ink);
        }
        // Typing a name, or closing a pane, keeps it open.
        let menu = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        menu.show(|ui| self.layout_items(ui));
        r.on_hover_text("Layouts: reset this one, save your own, and open or close panes");
    }

    /// The layouts to pick from, saving one, and the panes: the layout
    /// menu's contents, and the Window menu's.
    pub(crate) fn layout_items(&mut self, ui: &mut Ui) {
        ui.set_min_width(220.0);
        let changed = self.layout.changed();
        let name = self.layout.current.clone();
        let is_own = self.layout.is_own();
        // The layout picked, and whether it is the artist's own.
        let mut pick: Option<(String, bool)> = None;
        let mut forget = None;
        let tip = if changed { "Put this layout's panes back" } else { "Its panes are where they belong" };
        let shown = self.layout.title();
        if ui.add_enabled(changed, egui::Button::new(format!("Reset layout {shown}"))).on_hover_text(tip).clicked() {
            self.layout.reset();
            self.save_layout();
            ui.close();
        }
        ui.separator();
        ui.label(RichText::new("Workspaces").small().color(token::MUTED));
        for (i, b) in BUILT_IN.into_iter().enumerate() {
            if i == WORKSPACES.len() {
                ui.label(RichText::new("Other layouts").small().color(token::MUTED));
            }
            let r = ui.selectable_label(name == b && !is_own, b);
            let r = if i < WORKSPACES.len() { r.on_hover_text(crate::workspace::about(b)) } else { r };
            if r.clicked() {
                pick = Some((b.to_owned(), false));
            }
        }
        if !self.layout.saved.is_empty() {
            ui.label(RichText::new("Yours").small().color(token::MUTED));
        }
        for n in &self.layout.saved {
            ui.horizontal(|ui| {
                if ui.selectable_label(name == n.name && is_own, &n.name).clicked() {
                    pick = Some((n.name.clone(), true));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let x = egui::Button::new(RichText::new("×").color(token::MUTED)).frame(false);
                    let r = ui.add(x).on_hover_text("Delete this layout");
                    r.widget_info(|| {
                        let label = format!("Delete the layout {}", n.name);
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                    });
                    if r.clicked() {
                        forget = Some(n.name.clone());
                    }
                });
            });
        }
        ui.separator();
        let own = is_own && self.layout.saved.iter().any(|n| n.name == name);
        if changed && own && ui.button(format!("Save over {name}")).clicked() {
            self.keep_layout(&name);
        }
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.layout_name).hint_text("New layout's name");
            let r =
                ui.add(edit.desired_width(140.0).align(egui::Align2::LEFT_CENTER)).accessible_name("New layout's name");
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Save").accessible_name("Save the layout").clicked() || enter {
                let name = std::mem::take(&mut self.layout_name);
                if !self.keep_layout(&name) {
                    self.layout_name = name;
                }
            }
        });
        if let Some(e) = &self.layout_trouble {
            ui.label(RichText::new(e).small().color(token::WARN));
        }
        ui.separator();
        ui.label(RichText::new("Panes").small().color(token::MUTED));
        for p in Pane::ALL {
            let mut on = self.layout.has(p);
            if ui.checkbox(&mut on, p.label()).changed() {
                if on {
                    self.layout.show(p)
                } else {
                    self.layout.hide(p)
                }
                self.save_layout();
            }
        }
        if let Some(n) = forget {
            self.layout.forget(&n);
            self.save_layout();
        }
        if let Some((n, own)) = pick {
            if own {
                self.layout.switch_own(&n);
                self.save_layout();
            } else {
                self.use_layout(&n);
            }
            ui.close();
        }
    }

    /// Switches to a layout by name.
    pub fn use_layout(&mut self, name: &str) {
        self.layout.switch(name);
        self.save_layout();
    }

    /// Saves the panes as they are under `name`; whether it could.
    fn keep_layout(&mut self, name: &str) -> bool {
        self.layout_trouble = self.layout.keep(name).err();
        if self.layout_trouble.is_none() {
            self.save_layout();
        }
        self.layout_trouble.is_none()
    }
}
