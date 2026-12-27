//! How the window arranges itself: side by side when wide, filters over the map at medium width,
//! one screen at a time with a bar at the bottom when narrow, as on a phone.

use super::shell::{bar, progress, quiet_button};
use super::*;
use egui::{Align2, Color32, Rect, RichText, Sense, Stroke};

/// Below these widths, in points, the window is narrow or medium.
const NARROW: f32 = 600.0;
const MEDIUM: f32 = 1000.0;
const LOW: f32 = 480.0;
/// Lower than this, the head of the filter list scrolls away with the list.
const SHORT: f32 = 520.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Narrow,
    Medium,
    Wide,
}

impl Size {
    pub fn of(window: egui::Vec2) -> Size {
        match window.x {
            w if w < NARROW => Size::Narrow,
            // A phone on its side is wide enough for panels but not high enough.
            w if w < MEDIUM && window.y < LOW => Size::Narrow,
            w if w < MEDIUM => Size::Medium,
            _ => Size::Wide,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    Filters,
    Map,
    Seeds,
}

impl Screen {
    const ALL: [Screen; 3] = [Screen::Filters, Screen::Map, Screen::Seeds];

    /// The screen after its shortcut: "to", or the map when "to" is shown already.
    pub fn toggled(self, to: Screen) -> Screen {
        if self == to {
            Screen::Map
        } else {
            to
        }
    }
}

/// Whether controls are sized for fingers.
pub fn is_touch(ui: &egui::Ui) -> bool {
    ui.spacing().interact_size.y > 40.0
}

pub fn dialog_width(ctx: &egui::Context, wanted: f32) -> f32 {
    wanted.min(ctx.screen_rect().width() - 56.0)
}

/// A number to change: by dragging or typing, and with buttons where a finger would scroll instead.
/// Meant for a layout from right to left.
pub fn amount<N: egui::emath::Numeric>(ui: &mut egui::Ui, value: &mut N, range: std::ops::RangeInclusive<N>) {
    let touch = is_touch(ui);
    let mut by = 0.0;
    let (low, high) = (range.start().to_f64(), range.end().to_f64());
    ui.spacing_mut().item_spacing.x = if touch { 4.0 } else { ui.spacing().item_spacing.x };
    if touch && ui.add_enabled(value.to_f64() < high, egui::Button::new("+")).clicked() {
        by = 1.0;
    }
    let field = egui::DragValue::new(value).range(range).clamp_existing_to_range(false);
    ui.add(if touch { field.speed(0.0) } else { field });
    if touch
        && ui
            .add_enabled(value.to_f64() > low, egui::Button::new("\u{2212}"))
            .clicked()
    {
        by = -1.0;
    }
    if by != 0.0 {
        *value = N::from_f64((value.to_f64() + by).clamp(low, high));
    }
}

impl App {
    /// Picks the arrangement and the size of the controls for the window as it is now.
    pub(super) fn fit(&mut self, ctx: &egui::Context) {
        self.size = Size::of(ctx.screen_rect().size());
        self.touched |= ctx.input(|input| input.any_touches());
        let large = self.touched || self.size == Size::Narrow;
        if large != self.large_controls {
            self.large_controls = large;
            apply_theme(ctx, large);
        }
    }

    /// The panels around the map, for wide and medium windows.
    pub(super) fn panels_ui(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        let wide = self.size == Size::Wide;
        egui::TopBottomPanel::top("menu")
            .frame(bar(theme().bar, 0, 0))
            .exact_height(title_bar::HEIGHT)
            .show_separator_line(false)
            .show(ctx, |ui| action = self.menu_ui(ctx, ui).or(action));
        egui::TopBottomPanel::top("tabs")
            .frame(bar(theme().bar, 0, 0))
            .show(ctx, |ui| action = self.tabs_ui(ui).or(action));
        egui::TopBottomPanel::bottom("status")
            .exact_height(24.0)
            .frame(bar(theme().bar, 12, 0))
            .show(ctx, |ui| self.tabs[self.active].status_ui(ui));
        let room = ctx.available_rect();
        if wide {
            egui::SidePanel::left("filters")
                .resizable(true)
                .default_width(310.0)
                .min_width(260.0)
                // Leave room for the map.
                .max_width((room.width() - 320.0).max(260.0))
                .frame(bar(theme().card, 0, 0))
                .show_animated(ctx, self.filters_open, |ui| {
                    action = self.filter_panel_ui(ui).or(action)
                });
        }
        let (tab, collections) = (&mut self.tabs[self.active], &mut self.collections);
        egui::TopBottomPanel::bottom("seeds")
            .resizable(true)
            .default_height(210.0)
            .min_height(90.0)
            .max_height((room.height() * 0.5).clamp(90.0, (room.height() - 160.0).max(90.0)))
            .frame(bar(theme().card, 12, 6))
            .show_animated(ctx, self.seeds_open, |ui| {
                action = tab.seeds_ui(ui, collections).or(action);
                ui.allocate_space(ui.available_size());
            });
        egui::CentralPanel::default()
            .frame(bar(theme().background, 0, 0))
            .show(ctx, |ui| action = self.center_ui(ctx, ui).or(action));
        if !wide {
            action = self.drawer_ui(ctx, room).or(action);
        }
        action
    }

    /// The filters over the left side of the map, with the rest dimmed. A click beside them closes them.
    fn drawer_ui(&mut self, ctx: &egui::Context, room: Rect) -> Option<Action> {
        let how_open = ctx.animate_bool_with_time(egui::Id::new("drawer"), self.drawer_open, 0.16);
        if how_open == 0.0 {
            return None;
        }
        let eased = egui::emath::easing::cubic_out(how_open);
        let shade = egui::Area::new(egui::Id::new("shade"))
            .order(egui::Order::Middle)
            .fixed_pos(room.min)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(room.size(), Sense::click_and_drag());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha((120.0 * eased) as u8));
                response
            });
        let modal = ctx.memory(|memory| memory.top_modal_layer().is_some());
        let escape = !modal && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if shade.inner.clicked() || escape {
            self.drawer_open = false;
        }
        let width = 330.0_f32.min(room.width() - 60.0);
        let mut action = None;
        let drawer = egui::Area::new(egui::Id::new("drawer_area"))
            .order(egui::Order::Middle)
            .constrain(false)
            .fixed_pos(room.min - egui::vec2(width * (1.0 - eased), 0.0))
            .show(ctx, |ui| {
                ui.set_clip_rect(room);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, room.height()), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0.0, theme().card);
                ui.painter()
                    .vline(rect.right(), rect.y_range(), Stroke::new(1.0_f32, theme().line));
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                inside.set_clip_rect(rect.intersect(room));
                action = self.filter_panel_ui(&mut inside);
            });
        ctx.move_to_top(drawer.response.layer_id);
        action
    }

    /// The filters with what belongs to them, as wide as the space they are given.
    fn filter_panel_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let narrow = self.size == Size::Narrow;
        let (tab, threads) = (&mut self.tabs[self.active], &mut self.threads);
        let running = tab.running();
        tab.forecast(ui.ctx(), *threads);
        let open = self.open_filter.take();
        let mut head = |ui: &mut egui::Ui, tab: &mut Tab| {
            bar(theme().card, 12, 10).show(ui, |ui| action = tab.search_ui(ui));
            ui.separator();
        };
        let pinned = ui.available_height() >= SHORT;
        if pinned {
            head(ui, tab);
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if !pinned {
                head(ui, tab);
            }
            ui.push_id(tab.id, |ui| {
                ui.add_enabled_ui(!running, |ui| tab.filters_ui(ui, open));
            });
            // The menu that holds this in a larger window is not shown in a narrow one.
            if narrow {
                ui.add_space(12.0);
                bar(theme().card, 12, 0).show(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("CPU threads");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
                                amount(ui, threads, 1..=cores);
                            });
                        });
                    });
                });
            }
            ui.add_space(12.0);
        });
        action
    }

    /// One screen at a time, with a bar for switching at the bottom.
    pub(super) fn narrow_ui(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        // A bar of its own: the one below is full of controls for fingers.
        egui::TopBottomPanel::top("narrow_title")
            .exact_height(30.0)
            .frame(bar(theme().bar, 0, 0))
            .show_separator_line(false)
            .show(ctx, |ui| {
                let free = title_bar::title_bar(ui, ui.max_rect());
                let left = egui::UiBuilder::new().max_rect(free.shrink2(egui::vec2(12.0, 0.0)));
                ui.new_child(left).horizontal_centered(|ui| {
                    title_bar::logo(ui, 16.0);
                    ui.label(RichText::new("GoATS").small().color(theme().faint));
                });
            });
        egui::TopBottomPanel::top("narrow_top")
            .frame(bar(theme().bar, 4, 2))
            .show(ctx, |ui| action = self.narrow_top_ui(ui).or(action));
        egui::TopBottomPanel::bottom("screens")
            .exact_height(58.0)
            .frame(bar(theme().bar, 0, 0))
            .show(ctx, |ui| action = self.screens_ui(ui).or(action));
        egui::CentralPanel::default()
            .frame(bar(theme().background, 0, 0))
            .show(ctx, |ui| {
                // The screen slides in from the side its button is on.
                let index = Screen::ALL.iter().position(|s| *s == self.screen).unwrap_or(0) as f32;
                let away = index - ctx.animate_value_with_time(egui::Id::new("screen"), index, 0.14);
                let room = ui.max_rect();
                let place = room.translate(egui::vec2(away.clamp(-1.0, 1.0) * 60.0, 0.0));
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(self.screen as usize));
                ui.set_clip_rect(room);
                ui.set_opacity(1.0 - 0.8 * away.abs().min(1.0));
                let then = match self.screen {
                    Screen::Filters => {
                        ui.painter().rect_filled(room, 0.0, theme().card);
                        self.filter_panel_ui(ui)
                    }
                    Screen::Map => self.center_ui(ctx, ui),
                    Screen::Seeds => {
                        ui.painter().rect_filled(room, 0.0, theme().card);
                        let (tab, collections) = (&mut self.tabs[self.active], &mut self.collections);
                        bar(theme().card, 12, 6)
                            .show(ui, |ui| tab.seed_cards_ui(ui, collections))
                            .inner
                    }
                };
                action = then.or(action);
            });
        action
    }

    fn narrow_top_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            if quiet_button(ui, true, RichText::new("\u{2630}").size(20.0))
                .on_hover_text("All commands")
                .clicked()
            {
                action = Some(Action::Palette);
            }
            let tab = &self.tabs[self.active];
            let mark = |tab: &Tab| if tab.dirty() { " \u{2022}" } else { "" };
            let title = RichText::new(format!("{}{}  \u{23F7}", tab.title(), mark(tab))).color(theme().bright);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            ui.menu_button(title, |ui| {
                ui.set_min_width(220.0);
                // The commands under the list stay in view.
                let room = (ui.ctx().screen_rect().height() - 260.0).max(50.0);
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        let text = format!("{}{}", tab.title(), mark(tab));
                        if ui.selectable_label(index == self.active, text).clicked() {
                            action = Some(Action::Select(index));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
                for (text, then) in [
                    ("New workspace", Action::New),
                    ("Save", Action::Save),
                    ("Close workspace", Action::CloseActive),
                ] {
                    if ui.button(text).clicked() {
                        action = Some(then);
                        ui.close_menu();
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tab.running() && quiet_button(ui, true, RichText::new("Stop").color(theme().danger)).clicked() {
                    action = Some(Action::Stop);
                }
            });
        });
        action
    }

    fn screens_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let tab = &self.tabs[self.active];
        let room = ui.max_rect();
        let width = room.width() / Screen::ALL.len() as f32;
        for (index, screen) in Screen::ALL.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                room.min + egui::vec2(width * index as f32, 0.0),
                egui::vec2(width, room.height()),
            );
            let response = ui.interact(rect, ui.id().with(index), Sense::click());
            let on = ui.ctx().animate_bool_responsive(response.id, self.screen == screen);
            let color = theme().faint.lerp_to_gamma(theme().accent, on);
            let painter = ui.painter();
            if response.is_pointer_button_down_on() {
                painter.rect_filled(rect, 0.0, theme().control);
            }
            let center = rect.center() - egui::vec2(0.0, 9.0);
            let line = Stroke::new(1.8_f32, color);
            let at = |x: f32, y: f32| center + egui::vec2(x, y);
            let text = match screen {
                Screen::Filters => {
                    for (y, knob) in [(-6.0, 3.0), (0.0, -4.0), (6.0, 1.0)] {
                        painter.line_segment([at(-9.0, y), at(9.0, y)], line);
                        painter.circle_filled(at(knob, y), 2.8, color);
                    }
                    "Filters".to_owned()
                }
                Screen::Map => {
                    let folds = [at(-9.0, -5.0), at(-3.0, -8.0), at(3.0, -5.0), at(9.0, -8.0)];
                    let mut outline = folds.to_vec();
                    outline.extend(folds.iter().rev().map(|p| *p + egui::vec2(0.0, 13.0)));
                    painter.add(egui::Shape::closed_line(outline, line));
                    for fold in &folds[1..3] {
                        painter.line_segment([*fold, *fold + egui::vec2(0.0, 13.0)], line);
                    }
                    "Map".to_owned()
                }
                Screen::Seeds => {
                    for y in [-6.0, 0.0, 6.0] {
                        painter.circle_filled(at(-8.0, y), 1.6, color);
                        painter.line_segment([at(-4.0, y), at(9.0, y)], line);
                    }
                    match tab.found() {
                        0 => "Seeds".to_owned(),
                        found => format!("Seeds ({found})"),
                    }
                }
            };
            let font = egui::TextStyle::Small.resolve(ui.style());
            painter.text(
                rect.center() + egui::vec2(0.0, 15.0),
                Align2::CENTER_CENTER,
                text,
                font,
                color,
            );
            if response.clicked() {
                action = Some(Action::Show(screen));
            }
        }
        if tab.running() {
            progress(ui, room, tab.share());
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_screens_get_their_arrangement() {
        let size = |width, height| Size::of(egui::vec2(width, height));
        assert_eq!(size(390.0, 844.0), Size::Narrow);
        assert_eq!(size(844.0, 390.0), Size::Narrow);
        assert_eq!(size(820.0, 1180.0), Size::Medium);
        assert_eq!(size(1280.0, 860.0), Size::Wide);
    }
}
