//! The frame around the map: menu bar, tabs, filter panel header, seed table, status bar, start page.

use std::sync::atomic::Ordering;

use eframe::egui;
use egui::{Align2, Color32, Key, Rect, RichText, Sense, Stroke};
use goats::cubiomes::Pos;
use goats::filter::{version_name, version_number, Filter, SeedInfo};

use super::map::Kind as Structure;
use super::workspace::{Collection, Entry};
use super::*;

const REPOSITORY: &str = "https://github.com/MrIsid/GoATS-filter";

pub struct Prompt {
    text: String,
    error: String,
}

/// The list of every command, narrowed by typing.
#[derive(Default)]
pub struct Palette {
    text: String,
    chosen: usize,
    /// The row the list was last scrolled to; None when the list is new or has changed.
    in_view: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Help {
    Shortcuts,
    About,
}

/// What every row of the filter panel needs to know.
pub struct Look {
    pub version: i64,
    /// The form as it was at the start of the frame, for the summaries.
    pub filter: Filter,
    /// The filter to switch on and open now.
    pub open: Option<&'static str>,
}

/// Every filter, by the title of its row.
const FILTERS: [&str; 14] = [
    "Buried treasure",
    "Shipwreck",
    "Ruined portal",
    "Village",
    "Desert temple",
    "Jungle temple",
    "Lava pool",
    "Magma ravine",
    "Spawn point",
    "Stronghold",
    "Bastion",
    "Fortress",
    "End cage",
    "Zero cycle tower",
];

/// "-272 528" or "-272, 528" as a place on the map.
fn parse_place(text: &str) -> Option<(i32, i32)> {
    let mut parts = text.split([' ', ',', ';']).filter(|part| !part.is_empty());
    let (x, z) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let world = -30_000_000..=30_000_000;
    (parts.next().is_none() && world.contains(&x) && world.contains(&z)).then_some((x, z))
}

fn shortcut(modifiers: egui::Modifiers, key: Key) -> egui::KeyboardShortcut {
    egui::KeyboardShortcut::new(modifiers, key)
}

const NONE: egui::Modifiers = egui::Modifiers::NONE;
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

/// Every shortcut, longer ones first: Ctrl+S would also match Ctrl+Shift+S.
pub fn shortcuts() -> Vec<(egui::KeyboardShortcut, Action, &'static str)> {
    vec![
        (command(Key::K), Action::Palette, "Search seeds, filters and commands"),
        (command_shift(Key::S), Action::SaveAs, "Save the workspace as"),
        (command_shift(Key::L), Action::Collections, "Show or hide collections"),
        (command(Key::N), Action::New, "New workspace"),
        (command(Key::O), Action::Open, "Open a workspace"),
        (command(Key::S), Action::Save, "Save the workspace"),
        (command(Key::W), Action::CloseActive, "Close the workspace"),
        (command_shift(Key::Tab), Action::Previous, "Previous workspace"),
        (command(Key::Tab), Action::Next, "Next workspace"),
        (command(Key::G), Action::Palette, "Go to a seed"),
        (command(Key::B), Action::ToggleFilters, "Show or hide the filters"),
        (command(Key::J), Action::ToggleSeeds, "Show or hide the found seeds"),
        (command(Key::M), Action::ToggleMap, "Show or hide the map"),
        (shortcut(SHIFT, Key::F5), Action::Stop, "Stop the search"),
        (shortcut(NONE, Key::F5), Action::Start, "Start the search"),
    ]
}

/// The icon of a structure as a texture, loaded once.
fn icon(ctx: &egui::Context, kind: Structure) -> egui::TextureHandle {
    let id = egui::Id::new(("icon", kind));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let texture = ctx.load_texture("icon", icons::image(kind), egui::TextureOptions::NEAREST);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

fn structure_of(title: &str) -> Option<Structure> {
    Some(match title {
        "Buried treasure" => Structure::Treasure,
        "Shipwreck" => Structure::Shipwreck,
        "Ruined portal" => Structure::RuinedPortal,
        "Village" => Structure::Village,
        "Desert temple" => Structure::DesertPyramid,
        "Jungle temple" => Structure::JunglePyramid,
        "Lava pool" => Structure::LavaPool,
        "Magma ravine" => Structure::MagmaRavine,
        "Spawn point" => Structure::Spawn,
        "Stronghold" => Structure::Stronghold,
        "Bastion" => Structure::Bastion,
        "Fortress" => Structure::Fortress,
        _ => return None,
    })
}

/// The settings of a filter in a few words, for its closed row.
fn summary(title: &str, f: &Filter) -> String {
    let within = |chunks: i32| format!("within {chunks} chunk{}", if chunks == 1 { "" } else { "s" });
    let quadrants = |mask: i32| match mask.count_ones() {
        4 => String::new(),
        n => format!("{n} of 4 quadrants"),
    };
    let loot = |items: &[(&str, i32)]| {
        let wanted: Vec<String> = items
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| format!("{count}+ {name}"))
            .collect();
        wanted.join(", ")
    };
    let when = |on: bool, text: &str| if on { text.to_owned() } else { String::new() };
    let parts = match title {
        "Buried treasure" => {
            let l = &f.bt_loot;
            vec![
                within(f.bt_range),
                loot(&[
                    ("iron", l.iron),
                    ("gold", l.gold),
                    ("TNT", l.tnt),
                    ("emerald", l.emerald),
                    ("diamond", l.diamond),
                    ("fish", l.food),
                ]),
                quadrants(f.bt_quadrants),
            ]
        }
        "Shipwreck" => {
            let l = &f.ship_loot;
            vec![
                within(f.ship_range),
                loot(&[
                    ("iron", l.iron),
                    ("gold", l.gold),
                    ("emerald", l.emerald),
                    ("diamond", l.diamond),
                    ("carrot", l.carrot),
                    ("wheat", l.wheat),
                    ("TNT", l.tnt),
                ]),
                quadrants(f.ship_quadrants),
            ]
        }
        "Ruined portal" => {
            let l = &f.rp_loot;
            let e = l.enchant;
            let enchanted = goats::loot::enchantment_name(e.enchant).map(|name| {
                let item = goats::loot::golden_item(e.item).map_or("any item".to_owned(), game_name);
                format!("{} {}+ on {}", game_name(name), e.level, item.to_lowercase())
            });
            let enchanted = enchanted.unwrap_or_default();
            vec![
                within(f.rp_range),
                when(f.lava_portal, "with lava"),
                loot(&[
                    ("iron", l.iron),
                    ("gold", l.gold),
                    ("obsidian", l.obby),
                    ("looting", l.looting),
                ]),
                when(l.light != 0, "fire source"),
                enchanted,
            ]
        }
        "Village" => vec![within(f.village_range), quadrants(f.village_quadrants)],
        "Desert temple" => {
            let l = &f.dt_loot;
            vec![
                within(f.dt_range),
                loot(&[
                    ("iron", l.iron),
                    ("gold", l.gold),
                    ("diamond", l.diamond),
                    ("emerald", l.emerald),
                    ("gunpowder", l.gunpowder),
                    ("enchanted apple", l.god_apple),
                ]),
                quadrants(f.dt_quadrants),
            ]
        }
        "Jungle temple" => vec![within(f.jt_range), quadrants(f.jt_quadrants)],
        "Lava pool" => vec![within(f.lava_range), format!("{}+ pools", f.pool_minimum)],
        "Magma ravine" => vec![within(f.ravine_range), quadrants(f.ravine_quadrants)],
        "Spawn point" => vec![format!("within {} blocks", f.sp_range), when(f.sp_accuracy, "exact")],
        "Stronghold" => vec![
            format!("within {} blocks", f.sh_range_from_ref),
            when(f.check_sh_ocean, "deep ocean"),
        ],
        "Bastion" => vec![within(f.bast_range), quadrants(f.bast_quadrants)],
        "Fortress" => vec![
            within(f.fort_range),
            when(f.double_spawner, "double spawner"),
            quadrants(f.fort_quadrants),
        ],
        "End cage" => vec![format!("{} blocks high at most", f.cage_limit)],
        _ => Vec::new(),
    };
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{00B7} ")
}

/// A small heading over a group of rows.
pub fn group(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.label(RichText::new(title).small().strong().color(theme().faint));
    });
}

/// A row of a menu that shows or hides something: a tick while shown, its icon and its name.
pub fn check_row(ui: &mut egui::Ui, on: bool, icon: &egui::TextureHandle, text: &str) -> egui::Response {
    let height = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 4.0, theme().control);
    }
    let font = egui::TextStyle::Button.resolve(ui.style());
    let at = |x: f32| rect.left_center() + egui::vec2(x, 0.0);
    if on {
        painter.text(
            at(14.0),
            Align2::CENTER_CENTER,
            "\u{2714}",
            font.clone(),
            theme().accent,
        );
    }
    let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    let tint = Color32::WHITE.gamma_multiply(if on { 1.0 } else { 0.4 });
    painter.image(
        icon.id(),
        Rect::from_center_size(at(36.0), egui::vec2(16.0, 16.0)),
        uv,
        tint,
    );
    painter.text(
        at(52.0),
        Align2::LEFT_CENTER,
        text,
        font,
        if on { theme().text } else { theme().faint },
    );
    response
}

fn chevron(painter: &egui::Painter, center: egui::Pos2, how_open: f32, color: Color32) {
    let turn = egui::emath::Rot2::from_angle(how_open * std::f32::consts::FRAC_PI_2);
    let points = [(-2.0, -4.0), (2.0, 0.0), (-2.0, 4.0)].map(|(x, y)| center + turn * egui::vec2(x, y));
    painter.line(points.to_vec(), Stroke::new(1.5_f32, color));
}

/// One filter: a row with its switch, and its settings below while the row is open.
/// Filters the version cannot have are switched off.
pub fn section(
    ui: &mut egui::Ui,
    look: &Look,
    title: &str,
    hint: &str,
    enabled: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let first = first_version(title);
    let available = look.version >= first;
    if !available {
        *enabled = false;
    }
    let id = ui.make_persistent_id(("filter", title));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    if !*enabled {
        state.set_open(false);
    }
    let (rect, row) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(30.0)),
        Sense::click(),
    );
    // Drawn under the switch once it is known how the row reacts.
    let behind = ui.painter().add(egui::Shape::Noop);
    let size = if is_touch(ui) {
        egui::vec2(44.0, 26.0)
    } else {
        egui::vec2(28.0, 16.0)
    };
    let switch = Rect::from_center_size(rect.right_center() - egui::vec2(10.0 + size.x / 2.0, 0.0), size);
    let mut on = *enabled;
    let toggled = ui
        .add_enabled_ui(available, |ui| ui.put(switch, |ui: &mut egui::Ui| toggle(ui, &mut on)))
        .inner
        .clicked();
    if look.open == Some(title) && available {
        *enabled = true;
        state.set_open(true);
        row.scroll_to_me(Some(egui::Align::Center));
    }
    if toggled || (row.clicked() && available && !*enabled) {
        *enabled = !*enabled;
        state.set_open(*enabled);
    } else if row.clicked() && available {
        state.toggle(ui);
    }

    let how_open = state.openness(ui.ctx());
    let hover = ui.ctx().animate_bool_responsive(row.id, row.hovered() && available);
    let painter = ui.painter();
    let fill = theme().control.gamma_multiply(0.6 * hover.max(how_open * 0.7));
    painter.set(behind, egui::epaint::RectShape::filled(rect, 0.0, fill));
    if *enabled {
        let bar = Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
        painter.rect_filled(bar, 0.0, theme().accent);
        chevron(
            painter,
            rect.left_center() + egui::vec2(15.0, 0.0),
            how_open,
            theme().faint,
        );
    }
    let strength = match (available, *enabled) {
        (false, _) => 0.3,
        (true, false) => 0.75,
        (true, true) => 1.0,
    };
    if let Some(kind) = structure_of(title) {
        let at = Rect::from_center_size(rect.left_center() + egui::vec2(36.0, 0.0), egui::vec2(16.0, 16.0));
        let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.image(
            icon(ui.ctx(), kind).id(),
            at,
            uv,
            Color32::WHITE.gamma_multiply(strength),
        );
    }
    let color = if *enabled {
        theme().bright
    } else {
        theme().text.gamma_multiply(strength.max(0.4))
    };
    painter.text(
        rect.left_center() + egui::vec2(52.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    if available {
        row.on_hover_text(hint);
    } else {
        row.on_hover_text(format!("Needs Minecraft 1.{first} or later."));
    }

    if *enabled && !state.is_open() {
        let text = summary(title, &look.filter);
        if !text.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(52.0);
                ui.add(egui::Label::new(RichText::new(&text).small().color(theme().faint)).truncate());
            });
            ui.add_space(4.0);
        }
    }
    state.show_body_unindented(ui, |ui| {
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 28,
                right: 12,
                top: 6,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                body(ui);
            });
    });
}

/// The columns of the seed table for a filter: what each switched-on filter recorded.
type Column = (&'static str, fn(&SeedInfo) -> String);

fn positions(list: &[Pos]) -> String {
    let list: Vec<String> = list.iter().map(|p| format!("{}, {}", p.x, p.z)).collect();
    list.join("  |  ")
}

fn columns(filter: &Filter) -> Vec<Column> {
    let all: [(bool, Column); 12] = [
        (filter.spawn_point, ("Spawn", |i| positions(&[i.spawn_point]))),
        (
            filter.buried_treasure,
            ("Treasure", |i| positions(i.buried_treasures.as_slice())),
        ),
        (
            filter.buried_treasure && filter.check_bt_loot,
            ("Treasure loot", |i| {
                let l = i.bt_loot;
                let items = [
                    (l.iron, "iron"),
                    (l.gold, "gold"),
                    (l.diamond, "diamond"),
                    (l.emerald, "emerald"),
                    (l.tnt, "TNT"),
                    (l.food, "fish"),
                ];
                let items: Vec<String> = items
                    .iter()
                    .filter(|(count, _)| *count > 0)
                    .map(|(count, name)| format!("{count} {name}"))
                    .collect();
                items.join(", ")
            }),
        ),
        (filter.shipwreck, ("Shipwreck", |i| positions(i.shipwrecks.as_slice()))),
        (
            filter.ruined_portal,
            ("Portal", |i| positions(i.ruined_portal.as_slice())),
        ),
        (filter.village, ("Village", |i| positions(i.villages.as_slice()))),
        (
            filter.desert_temple,
            ("Desert temple", |i| positions(i.desert_temples.as_slice())),
        ),
        (
            filter.jungle_temple,
            ("Jungle temple", |i| positions(i.jungle_temples.as_slice())),
        ),
        (filter.lava_pool, ("Lava pool", |i| positions(i.lava_pools.as_slice()))),
        (
            filter.magma_ravine,
            ("Magma ravine", |i| positions(i.magma_ravines.as_slice())),
        ),
        (filter.bastion, ("Bastion", |i| positions(i.bastions.as_slice()))),
        (filter.fortress, ("Fortress", |i| positions(i.fortresses.as_slice()))),
    ];
    all.into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, column)| column)
        .collect()
}

pub fn bar(fill: Color32, x: i8, y: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(x, y))
}

/// The line along the top edge of a bar while a search runs: filled by the share found, with a
/// light running over it.
pub fn progress(ui: &egui::Ui, room: Rect, share: Option<f32>) {
    let line = Rect::from_min_size(room.left_top(), egui::vec2(room.width(), 2.0));
    let painter = ui.ctx().layer_painter(ui.layer_id());
    if let Some(share) = share {
        let share = ui
            .ctx()
            .animate_value_with_time(egui::Id::new("share"), share.min(1.0), 0.2);
        let done = Rect::from_min_size(line.min, egui::vec2(line.width() * share, 2.0));
        painter.rect_filled(done, 0.0, theme().accent.gamma_multiply(0.6));
    }
    let at = (ui.input(|input| input.time) / 1.6).fract() as f32 * 1.3 - 0.3;
    let light = Rect::from_min_size(
        line.min + egui::vec2(line.width() * at, 0.0),
        egui::vec2(line.width() * 0.3, 2.0),
    );
    painter.rect_filled(light.intersect(line), 0.0, theme().accent);
    ui.ctx().request_repaint_after(Duration::from_millis(16));
}

/// A button without a frame until the pointer is over it.
pub fn quiet_button(ui: &mut egui::Ui, on: bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        ui.spacing_mut().button_padding = egui::vec2(8.0, 2.0);
        ui.add_enabled(on, egui::Button::new(text))
    })
    .inner
}

impl Tab {
    /// How much of the wanted number of seeds has been found; None for a search without a limit.
    pub fn share(&self) -> Option<f32> {
        let wanted = self.run.as_ref()?.filter.seed_requirement;
        (wanted < u64::MAX - 1).then(|| (self.found() as f64 / wanted.max(1) as f64) as f32)
    }

    pub fn found(&self) -> usize {
        self.run
            .as_ref()
            .map_or(0, |run| run.shared.results.lock().unwrap().len())
    }

    /// The top of the filter panel, always in view: what to search in, how much, and the button.
    pub(super) fn search_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let running = self.running();
        let before = self.version;
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                ui.label("Minecraft");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.version_ui(ui)
                });
            });
            if self.version == 21 {
                ui.label(
                    RichText::new("Exact for 1.21 to 1.21.4. For later releases pick 1.21.11.")
                        .small()
                        .color(theme().faint),
                );
            }
            ui.horizontal(|ui| {
                ui.label("Seeds to find");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut seeds = self.filter.seed_requirement.min(1_000_000) as u32;
                    ui.add_enabled_ui(!self.unlimited, |ui| amount(ui, &mut seeds, 1..=1_000_000));
                    self.filter.seed_requirement = u64::from(seeds);
                    if !is_touch(ui) {
                        ui.checkbox(&mut self.unlimited, "No limit")
                            .on_hover_text("Search until you stop it");
                    }
                });
            });
            // Beside the number there is no room for it in a narrow window with large text.
            if is_touch(ui) {
                ui.horizontal(|ui| {
                    ui.label("Search until stopped");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        toggle(ui, &mut self.unlimited);
                    });
                });
            }
        });
        if self.version != before {
            self.redraw_for_version(ui.ctx());
        }
        ui.add_space(4.0);
        let clicked = if running {
            primary_button(ui, "Stop search", theme().danger).on_hover_text("Shift+F5")
        } else {
            primary_button(ui, "Start search", theme().accent).on_hover_text("F5")
        }
        .clicked();
        if clicked {
            action = Some(if running { Action::Stop } else { Action::Start });
        }
        if !self.message.is_empty() {
            ui.colored_label(theme().danger, &self.message);
        }
        self.forecast_ui(ui);
        action
    }

    /// A map of the user's own seed follows the version; one of a found or kept seed stays with its own.
    fn redraw_for_version(&mut self, ctx: &egui::Context) {
        let Some(map) = self.map.as_ref().filter(|map| map.follows_version) else {
            return;
        };
        let (state, open) = (map.state(), self.map_open);
        self.inspect(ctx, state.seed, None);
        if let Some(map) = &mut self.map {
            map.restore(&state);
        }
        (self.map_open, self.opened) = (open, false);
    }

    fn version_ui(&mut self, ui: &mut egui::Ui) {
        // Not a ComboBox: the bar of its list lies over the entries.
        let button = ui.add(
            egui::Button::new(format!("{}  \u{23F7}", version_name(self.version))).min_size(egui::vec2(96.0, 0.0)),
        );
        let popup = ui.make_persistent_id("minecraft_version");
        if button.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(popup));
        }
        let close = egui::PopupCloseBehavior::CloseOnClickOutside;
        egui::popup_below_widget(ui, popup, &button, close, |ui| {
            ui.set_min_width(150.0);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
            // A bar with a lane of its own, beside the entries.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ui.spacing_mut().scroll.bar_width = 6.0;
            ui.spacing_mut().scroll.bar_outer_margin = 0.0;
            ui.spacing_mut().scroll.bar_inner_margin = 6.0;
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                // Newest first.
                for version in (FIRST_VERSION..=LAST_VERSION).rev() {
                    if menu_item(ui, self.version == version, &version_name(version)).clicked() {
                        self.version = version;
                        self.filter.rp_loot.use_version(version);
                        ui.memory_mut(|memory| memory.close_popup());
                    }
                }
            });
        });
    }

    /// The found seeds as a table. A click shows the seed on the map.
    pub(super) fn seeds_ui(&mut self, ui: &mut egui::Ui, collections: &mut Vec<Collection>) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let mut action = None;
        let found = self.found();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Found seeds").strong().color(theme().bright));
            ui.label(RichText::new(found.to_string()).color(theme().faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quiet_button(ui, true, "\u{00D7}")
                    .on_hover_text("Hide this panel")
                    .clicked()
                {
                    action = Some(Action::ToggleSeeds);
                }
                if quiet_button(ui, found > 0, "Export\u{2026}").clicked() {
                    action = Some(Action::ExportSeeds);
                }
                if quiet_button(ui, found > 0, "Copy all").clicked() {
                    action = Some(Action::CopySeeds);
                }
                ui.add_enabled_ui(found > 0, |ui| {
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                    ui.menu_button("Keep all", |ui| {
                        if let (Some(picked), Some(run)) = (pick_collection(ui, collections), &self.run) {
                            let version = version_number(run.filter.mc_version).unwrap_or(LAST_VERSION);
                            for found in run.shared.results.lock().unwrap().iter() {
                                collections[picked].add(entry(found, version));
                            }
                        }
                    })
                    .response
                    .on_hover_text("Add every seed to a collection");
                });
            });
        });
        let Some(run) = &self.run else {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Seeds appear here once you start a search.").color(theme().faint))
            });
            return action;
        };
        let version = version_number(run.filter.mc_version).unwrap_or(LAST_VERSION);
        let results = run.shared.results.lock().unwrap();
        if results.is_empty() {
            ui.add_space(12.0);
            let text = if run.shared.finished.load(Ordering::Relaxed) {
                "No seed found."
            } else {
                "Searching\u{2026}"
            };
            ui.vertical_centered(|ui| ui.label(RichText::new(text).color(theme().faint)));
            return action;
        }

        let shown = self.map.as_ref().filter(|_| self.map_open).map(|map| map.seed);
        let shown_row = shown.and_then(|seed| results.iter().position(|found| found.seed == seed));
        let mut open = None;
        let mut scroll_to = None;
        // The arrow keys walk through the list while nothing else uses the keyboard.
        if ctx.memory(|memory| memory.focused().is_none() && memory.top_modal_layer().is_none()) {
            let step = ctx.input(|input| {
                i32::from(input.key_pressed(Key::ArrowDown)) - i32::from(input.key_pressed(Key::ArrowUp))
            });
            let to = match shown_row {
                Some(row) => row.saturating_add_signed(step as isize).min(results.len() - 1),
                None => 0,
            };
            if step != 0 && shown_row != Some(to) {
                open = Some(results[to].seed);
                scroll_to = Some(to);
            }
        }

        let columns = columns(&run.filter);
        let expected = run.expected();
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let mut table = egui_extras::TableBuilder::new(ui)
                .id_salt("seeds")
                .striped(true)
                .resizable(true)
                .auto_shrink(false)
                .min_scrolled_height(0.0)
                .sense(Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(egui_extras::Column::exact(28.0))
                .column(egui_extras::Column::initial(190.0).at_least(120.0).clip(true))
                .column(egui_extras::Column::initial(90.0).at_least(60.0).clip(true))
                .column(egui_extras::Column::initial(110.0).at_least(60.0).clip(true));
            for (name, _) in &columns {
                let width = if name.ends_with("loot") { 300.0 } else { 120.0 };
                table = table.column(egui_extras::Column::initial(width).at_least(60.0).clip(true));
            }
            if let Some(row) = scroll_to {
                table = table.scroll_to_row(row, None);
            }
            table
                .column(egui_extras::Column::remainder())
                .header(row_height, |mut header| {
                    header.col(|_| {});
                    let fixed = [
                        ("Seed", ""),
                        (
                            "Took",
                            "Time since the seed before it, or since the start of the search",
                        ),
                        (
                            "Expected",
                            "Average time per seed, estimated before the search. Empty when the search \
                             started before the estimate was ready.",
                        ),
                    ];
                    let names = fixed.into_iter().chain(columns.iter().map(|(name, _)| (*name, "")));
                    for (name, hint) in names {
                        header.col(|ui| {
                            let label = ui.label(RichText::new(name).small().color(theme().faint));
                            if !hint.is_empty() {
                                label.on_hover_text(hint);
                            }
                        });
                    }
                    header.col(|_| {});
                })
                .body(|body| {
                    body.rows(row_height, results.len(), |mut row| {
                        let found = &results[row.index()];
                        row.set_selected(shown == Some(found.seed));
                        // A seed just found lights up for a moment.
                        let age = found.at.map_or(1.0, |at| at.elapsed().as_secs_f32() / 0.8);
                        let glow = |ui: &egui::Ui| {
                            if age < 1.0 {
                                let cell = ui.max_rect().expand2(egui::vec2(4.0, 0.0));
                                ui.painter()
                                    .rect_filled(cell, 0.0, theme().accent.gamma_multiply(0.3 * (1.0 - age)));
                                ui.ctx().request_repaint();
                            }
                        };
                        row.col(|ui| {
                            let kept = collections.iter().any(|c| c.seeds.iter().any(|e| e.seed == found.seed));
                            if kept {
                                ui.label(RichText::new("\u{2605}").color(theme().accent));
                            }
                        });
                        row.col(|ui| {
                            glow(ui);
                            ui.label(RichText::new(found.seed.to_string()).monospace().color(theme().bright));
                        });
                        row.col(|ui| {
                            glow(ui);
                            ui.label(found.took.map_or(String::new(), forecast::took_text));
                        });
                        row.col(|ui| {
                            glow(ui);
                            let text = expected.map_or(String::new(), forecast::expected_text);
                            ui.label(RichText::new(text).color(theme().faint));
                        });
                        for (_, text) in &columns {
                            row.col(|ui| {
                                glow(ui);
                                ui.label(text(&found.info));
                            });
                        }
                        row.col(|_| {});
                        let response = row.response();
                        if response.clicked() {
                            open = Some(found.seed);
                        }
                        response.context_menu(|ui| {
                            if ui.button("Show on the map").clicked() {
                                open = Some(found.seed);
                                ui.close_menu();
                            }
                            if ui.button("Copy seed").clicked() {
                                ctx.copy_text(found.seed.to_string());
                                ui.close_menu();
                            }
                            if ui.button("Copy seed and details").clicked() {
                                ctx.copy_text(format!("{}   {}", found.seed, found.details));
                                ui.close_menu();
                            }
                            ui.menu_button("Keep in a collection", |ui| {
                                if let Some(picked) = pick_collection(ui, collections) {
                                    collections[picked].add(entry(found, version));
                                }
                            });
                        });
                    });
                });
        });
        let mc_version = run.filter.mc_version;
        drop(results);
        if let Some(seed) = open {
            self.inspect(&ctx, seed, Some(mc_version));
        }
        action
    }

    /// The found seeds one under the other, for a narrow window. A tap shows the seed on the map.
    pub(super) fn seed_cards_ui(&mut self, ui: &mut egui::Ui, collections: &mut Vec<Collection>) -> Option<Action> {
        let ctx = ui.ctx().clone();
        let mut action = None;
        let found = self.found();
        ui.horizontal(|ui| {
            // The bar below says it too, when large text leaves no room.
            if ui.available_width() > 310.0 {
                ui.label(RichText::new("Found seeds").strong().color(theme().bright));
            }
            ui.label(RichText::new(found.to_string()).color(theme().faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quiet_button(ui, found > 0, "Export\u{2026}").clicked() {
                    action = Some(Action::ExportSeeds);
                }
                if quiet_button(ui, found > 0, "Copy all").clicked() {
                    action = Some(Action::CopySeeds);
                }
            });
        });
        let Some(run) = &self.run else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Seeds appear here once you start a search.").color(theme().faint));
                if ui.button("Choose filters").clicked() {
                    action = Some(Action::Show(Screen::Filters));
                }
            });
            return action;
        };
        let elapsed = run.elapsed.unwrap_or_else(|| run.started.elapsed()).as_secs_f64();
        let checked = run.shared.control.checked.load(Ordering::Relaxed) as f64;
        let figures = format!(
            "{} checked \u{00B7} {}/s \u{00B7} {}",
            short_count(checked),
            short_count(checked / elapsed.max(0.001)),
            short_time(elapsed)
        );
        ui.label(RichText::new(figures).small().color(theme().faint));
        if let Some((name, time)) = self.time_left() {
            ui.label(RichText::new(format!("{name} {time}")).small().color(theme().faint));
        }
        ui.add_space(4.0);
        let version = version_number(run.filter.mc_version).unwrap_or(LAST_VERSION);
        let results = run.shared.results.lock().unwrap();
        let shown = self.map.as_ref().map(|map| map.seed);
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 6.0;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, 60.0, results.len(), |ui, rows| {
                for found in &results[rows] {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), Sense::click());
                    let fill = if response.is_pointer_button_down_on() {
                        theme().control
                    } else {
                        theme().bar
                    };
                    let line = if shown == Some(found.seed) {
                        theme().accent
                    } else {
                        Color32::TRANSPARENT
                    };
                    let painter = ui.painter();
                    painter.rect(rect, 6.0, fill, Stroke::new(1.0_f32, line), egui::StrokeKind::Inside);
                    let more = Rect::from_min_max(egui::pos2(rect.right() - 52.0, rect.top()), rect.max).shrink(4.0);
                    let kept = collections.iter().any(|c| c.seeds.iter().any(|e| e.seed == found.seed));
                    let seed = format!("{}{}", found.seed, if kept { "  \u{2605}" } else { "" });
                    let clipped = painter.with_clip_rect(rect.with_max_x(more.left()).intersect(ui.clip_rect()));
                    let mono = egui::TextStyle::Monospace.resolve(ui.style());
                    let small = egui::TextStyle::Small.resolve(ui.style());
                    let left = rect.left_center() + egui::vec2(12.0, 0.0);
                    let took = found
                        .took
                        .map(|took| match run.expected() {
                            Some(expected) => format!(
                                "{} (expected {})",
                                forecast::took_text(took),
                                forecast::expected_text(expected)
                            ),
                            None => forecast::took_text(took),
                        })
                        .unwrap_or_default();
                    let below = [took.as_str(), &found.details];
                    let below: Vec<&str> = below.into_iter().filter(|text| !text.is_empty()).collect();
                    let below = below.join(" \u{00B7} ");
                    let up = if below.is_empty() { 0.0 } else { 11.0 };
                    clipped.text(
                        left - egui::vec2(0.0, up),
                        Align2::LEFT_CENTER,
                        seed,
                        mono,
                        theme().bright,
                    );
                    clipped.text(
                        left + egui::vec2(0.0, 11.0),
                        Align2::LEFT_CENTER,
                        &below,
                        small,
                        theme().faint,
                    );
                    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(more).id_salt(found.seed));
                    corner.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    corner.menu_button("\u{2022}\u{2022}\u{2022}", |ui| {
                        if ui.button("Copy seed").clicked() {
                            ctx.copy_text(found.seed.to_string());
                            ui.close_menu();
                        }
                        if ui.button("Copy seed and details").clicked() {
                            ctx.copy_text(format!("{}   {}", found.seed, found.details));
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label(RichText::new("KEEP IN A COLLECTION").small().color(theme().faint));
                        if let Some(picked) = pick_collection(ui, collections) {
                            collections[picked].add(entry(found, version));
                        }
                    });
                    if response.clicked() {
                        open = Some(found.seed);
                    }
                }
            });
        let mc_version = run.filter.mc_version;
        drop(results);
        if let Some(seed) = open {
            self.inspect(&ctx, seed, Some(mc_version));
        }
        action
    }

    /// The bar along the bottom: the search on the left, the place under the pointer on the right.
    pub fn status_ui(&mut self, ui: &mut egui::Ui) {
        let running = self.running();
        let left = self.time_left();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let figure = |ui: &mut egui::Ui, name: &str, value: String| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(RichText::new(name).small().color(theme().faint));
                    ui.label(RichText::new(value).small().color(theme().bright));
                });
            };
            match &mut self.run {
                Some(run) => {
                    // Read the flag again: a search that was just started is not finished.
                    if run.shared.finished.load(Ordering::Relaxed) && run.elapsed.is_none() {
                        run.elapsed = Some(run.started.elapsed());
                    }
                    let elapsed = run.elapsed.unwrap_or_else(|| run.started.elapsed()).as_secs_f64();
                    let checked = run.shared.control.checked.load(Ordering::Relaxed) as f64;
                    let found = run.shared.results.lock().unwrap().len();
                    let (state, color) = if running {
                        ("Searching", theme().accent)
                    } else {
                        ("Finished", theme().faint)
                    };
                    ui.label(RichText::new(state).small().color(color));
                    figure(ui, "Found", found.to_string());
                    figure(ui, "Checked", short_count(checked));
                    figure(ui, "Speed", format!("{}/s", short_count(checked / elapsed.max(0.001))));
                    figure(ui, "Time", short_time(elapsed));
                    if let Some((name, time)) = left {
                        figure(ui, name, time);
                    }
                }
                None => {
                    ui.label(RichText::new("Ready").small().color(theme().faint));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(map) = self.map.as_ref().filter(|_| self.map_open) {
                    let version = version_number(map.mc_version()).map_or(String::new(), version_name);
                    ui.label(
                        RichText::new(format!("Minecraft {version}"))
                            .small()
                            .color(theme().faint),
                    );
                    ui.label(RichText::new(&map.under_pointer).small().color(theme().bright));
                }
            });
        });
        if running {
            progress(ui, ui.max_rect().expand2(egui::vec2(12.0, 0.0)), self.share());
        }
    }
}

pub enum CardAction {
    Map,
    Remove,
}

/// A kept seed: a click shows it on the map, the rest is in its menu. The note is beside the seed,
/// or under it when "stacked".
pub fn collection_card(ui: &mut egui::Ui, entry: &mut Entry, height: f32, stacked: bool) -> Option<CardAction> {
    let mut action = None;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    let fill = if response.hovered() {
        theme().control
    } else {
        theme().bar
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, fill);
    let top = Rect::from_min_size(rect.min, egui::vec2(rect.width(), if stacked { 56.0 } else { height }));
    let more = Rect::from_min_max(egui::pos2(top.right() - 48.0, top.top()), top.max).shrink(4.0);
    let note = if stacked {
        Rect::from_min_max(egui::pos2(rect.left(), top.bottom()), rect.max).shrink2(egui::vec2(10.0, 6.0))
    } else {
        let left = rect.left() + (rect.width() * 0.55).max(230.0);
        Rect::from_min_max(egui::pos2(left, top.top()), egui::pos2(more.left(), top.bottom()))
            .shrink2(egui::vec2(6.0, 12.0))
    };
    let end = if stacked { more.left() } else { note.left() - 8.0 };
    let clipped = painter.with_clip_rect(rect.with_max_x(end).intersect(ui.clip_rect()));
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    let left = top.left_center() + egui::vec2(12.0, 0.0);
    let seed = entry.seed.to_string();
    clipped.text(
        left - egui::vec2(0.0, 10.0),
        Align2::LEFT_CENTER,
        seed,
        mono,
        theme().bright,
    );
    let about = match entry.details.as_str() {
        "" => version_name(entry.version),
        details => format!("{} \u{00B7} {details}", version_name(entry.version)),
    };
    clipped.text(
        left + egui::vec2(0.0, 10.0),
        Align2::LEFT_CENTER,
        about,
        small,
        theme().faint,
    );
    let mut place = ui.new_child(egui::UiBuilder::new().max_rect(note).id_salt((entry.seed, "note")));
    place.add_sized(
        note.size(),
        egui::TextEdit::singleline(&mut entry.note)
            .hint_text("Add a note")
            .margin(egui::vec2(8.0, if stacked { 10.0 } else { 4.0 })),
    );
    let mut corner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(more)
            .id_salt(entry.seed)
            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
    );
    corner.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    corner.menu_button("\u{2022}\u{2022}\u{2022}", |ui| {
        if ui.button("Show on the map").clicked() {
            action = Some(CardAction::Map);
            ui.close_menu();
        }
        if ui.button("Copy seed").clicked() {
            ui.ctx().copy_text(entry.seed.to_string());
            ui.close_menu();
        }
        if ui.button("Remove from the collection").clicked() {
            action = Some(CardAction::Remove);
            ui.close_menu();
        }
    });
    if response.clicked() {
        action = Some(CardAction::Map);
    }
    action
}

fn entry(found: &Found, version: i64) -> Entry {
    Entry {
        seed: found.seed,
        version,
        note: String::new(),
        details: found.details.clone(),
    }
}

impl App {
    pub(super) fn menu_ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let tab = &self.tabs[self.active];
        let (running, found) = (tab.running(), tab.found() > 0);
        let all = shortcuts();
        let mut item = |ui: &mut egui::Ui, text: &str, on: bool, then: Action| {
            let mut button = egui::Button::new(text);
            if let Some((shortcut, ..)) = all.iter().find(|(_, action, _)| *action == then) {
                button = button.shortcut_text(ctx.format_shortcut(shortcut));
            }
            if ui.add_enabled(on, button).clicked() {
                action = Some(then);
                ui.close_menu();
            }
        };
        let check = |on: bool, text: &str| format!("{}{text}", if on { "\u{2714} " } else { "     " });
        let mut search = false;
        let free = title_bar::title_bar(ui, ui.max_rect()).shrink2(egui::vec2(10.0, 5.0));
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(free));
        egui::menu::bar(ui, |ui| {
            title_bar::logo(ui, 16.0);
            ui.add_space(6.0);
            ui.menu_button("File", |ui| {
                ui.set_min_width(230.0);
                item(ui, "New workspace", true, Action::New);
                item(ui, "Open\u{2026}", true, Action::Open);
                ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
                    ui.menu_button("Open recent", |ui| {
                        for (index, path) in self.recent.iter().enumerate() {
                            item(ui, &path.display().to_string(), true, Action::OpenRecent(index));
                        }
                    });
                });
                ui.separator();
                item(ui, "Save", true, Action::Save);
                item(ui, "Save as\u{2026}", true, Action::SaveAs);
                item(ui, "Export seeds\u{2026}", found, Action::ExportSeeds);
                ui.separator();
                item(ui, "Close workspace", true, Action::CloseActive);
                item(ui, "Exit", true, Action::Exit);
            });
            ui.menu_button("Edit", |ui| {
                ui.set_min_width(230.0);
                item(ui, "Copy all seeds", found, Action::CopySeeds);
                ui.separator();
                item(ui, "Copy filter code", true, Action::CopyCode);
                item(ui, "Load filter code\u{2026}", !running, Action::AskCode);
                item(ui, "Reset filters", !running, Action::ResetFilters);
            });
            ui.menu_button("View", |ui| {
                ui.set_min_width(230.0);
                item(ui, &check(self.filters_open, "Filters"), true, Action::ToggleFilters);
                item(ui, &check(self.seeds_open, "Found seeds"), true, Action::ToggleSeeds);
                item(ui, &check(tab.map_open, "Map"), true, Action::ToggleMap);
                item(
                    ui,
                    &check(self.collections_open, "Collections"),
                    true,
                    Action::Collections,
                );
                ui.separator();
                ui.menu_button("Theme", |ui| {
                    for (index, theme) in theme::THEMES.iter().enumerate() {
                        let on = theme.name == self::theme().name;
                        item(ui, &check(on, theme.name), true, Action::Theme(index));
                    }
                });
                ui.menu_button("Text size", |ui| {
                    for (name, size) in [("Small", 0.85), ("Normal", 1.0), ("Large", 1.25), ("Extra large", 1.5)] {
                        let on = (ctx.zoom_factor() - size).abs() < 0.01;
                        item(ui, &check(on, name), true, Action::TextSize(size));
                    }
                });
            });
            ui.menu_button("Search", |ui| {
                ui.set_min_width(230.0);
                item(ui, "Start", !running, Action::Start);
                item(ui, "Stop", running, Action::Stop);
                ui.separator();
                item(ui, "Go to seed\u{2026}", true, Action::Palette);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label("CPU threads");
                    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
                    ui.add_enabled(!running, egui::Slider::new(&mut self.threads, 1..=cores));
                });
            });
            ui.menu_button("Help", |ui| {
                ui.set_min_width(230.0);
                item(ui, "All commands\u{2026}", true, Action::Palette);
                item(ui, "Keyboard shortcuts", true, Action::Help(Help::Shortcuts));
                if ui.button("GoATS on GitHub").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(REPOSITORY));
                    ui.close_menu();
                }
                item(ui, "About GoATS", true, Action::Help(Help::About));
            });
            // The search field in the middle, if the menus leave room for it.
            let bar = ui.max_rect();
            let width = 420.0_f32.min(bar.right() - ui.cursor().left() - 16.0);
            let left = (ctx.screen_rect().center().x - width / 2.0).max(ui.cursor().left() + 8.0);
            if width >= 140.0 {
                let rect = Rect::from_min_size(
                    egui::pos2(left, bar.top()),
                    egui::vec2(width.min(bar.right() - left), bar.height()),
                );
                let field = ui.interact(rect, ui.id().with("search"), Sense::click());
                let line = if field.hovered() { theme().faint } else { theme().line };
                let painter = ui.painter();
                painter.rect(
                    rect,
                    5.0,
                    theme().background,
                    Stroke::new(1.0_f32, line),
                    egui::StrokeKind::Inside,
                );
                let font = egui::TextStyle::Small.resolve(ui.style());
                let keys = ctx.format_shortcut(&command(Key::K));
                painter.text(
                    rect.right_center() - egui::vec2(10.0, 0.0),
                    Align2::RIGHT_CENTER,
                    keys,
                    font.clone(),
                    theme().faint,
                );
                let clip = painter.with_clip_rect(rect.with_max_x(rect.right() - 60.0));
                let hint = "Search seeds, places, filters, commands";
                clip.text(
                    rect.left_center() + egui::vec2(10.0, 0.0),
                    Align2::LEFT_CENTER,
                    hint,
                    font,
                    theme().faint,
                );
                if field.clicked() {
                    search = true;
                }
            }
        });
        action.or(search.then_some(Action::Palette))
    }

    /// The workspaces as tabs, like files in an editor.
    pub(super) fn tabs_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let font = egui::TextStyle::Body.resolve(ui.style());
                for (index, tab) in self.tabs.iter().enumerate() {
                    let active = index == self.active;
                    let color = if active { theme().bright } else { theme().faint };
                    let text = ui.painter().layout_no_wrap(tab.title(), font.clone(), color);
                    let size = egui::vec2(text.size().x + 50.0, ui.spacing().interact_size.y.max(32.0));
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let hovered = ui.rect_contains_pointer(rect);
                    let how = ui.ctx().animate_bool_responsive(ui.id().with(tab.id), active);
                    let painter = ui.painter();
                    let fill = if hovered && !active {
                        theme().control
                    } else {
                        theme().bar.lerp_to_gamma(theme().background, how)
                    };
                    painter.rect_filled(rect, 0.0, fill);
                    let line = egui::vec2(rect.width() * how, 2.0);
                    painter.rect_filled(
                        Rect::from_center_size(rect.center_top() + egui::vec2(0.0, 1.0), line),
                        0.0,
                        theme().accent.gamma_multiply(how),
                    );
                    painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0_f32, theme().line));
                    let last = egui::Id::new("tab_in_view");
                    if active && ui.data(|data| data.get_temp::<u64>(last)) != Some(tab.id) {
                        ui.data_mut(|data| data.insert_temp(last, tab.id));
                        response.scroll_to_me(None);
                    }
                    let at = rect.left_center() + egui::vec2(16.0, -text.size().y / 2.0);
                    painter.galley(at, text, color);

                    let end =
                        Rect::from_center_size(rect.right_center() - egui::vec2(17.0, 0.0), egui::vec2(18.0, 18.0));
                    let close = ui.interact(end, ui.id().with(("close", tab.id)), Sense::click());
                    let painter = ui.painter();
                    if close.hovered() {
                        painter.rect_filled(end, 4.0, theme().line);
                    }
                    if tab.dirty() && !close.hovered() {
                        painter.circle_filled(end.center(), 4.0, color);
                    } else if hovered || active {
                        let arm = 3.5;
                        for flip in [1.0, -1.0] {
                            let d = egui::vec2(arm, arm * flip);
                            painter.line_segment([end.center() - d, end.center() + d], Stroke::new(1.3_f32, color));
                        }
                    }
                    if close.on_hover_text("Close").clicked() || response.middle_clicked() {
                        action = Some(Action::Close(index));
                    } else if response.clicked() {
                        action = Some(Action::Select(index));
                    }
                    match &tab.path {
                        Some(path) => response.on_hover_text(path.display().to_string()),
                        None => response.on_hover_text("Not saved to a file yet"),
                    };
                }
                ui.add_space(4.0);
                if quiet_button(ui, true, "+").on_hover_text("New workspace").clicked() {
                    action = Some(Action::New);
                }
            });
        });
        action
    }

    /// Shown in the middle while no map is open.
    pub(super) fn start_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let has_map = self.tabs[self.active].map.is_some();
        ui.add_space((ui.available_height() * 0.22).max(16.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(420.0);
            title_bar::logo(ui, 64.0);
            ui.label(RichText::new("GoATS").size(30.0).strong().color(theme().bright));
            ui.label(RichText::new("Find Minecraft seeds by what is near spawn").color(theme().faint));
            ui.add_space(18.0);
            let mut entry = |ui: &mut egui::Ui, text: &str, then: Action| {
                let keys = shortcuts()
                    .iter()
                    .find(|(_, action, _)| *action == then)
                    .map_or(String::new(), |(keys, ..)| ui.ctx().format_shortcut(keys));
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(
                        320.0_f32.min(ui.available_width() - 16.0),
                        ui.spacing().interact_size.y.max(32.0),
                    ),
                    Sense::click(),
                );
                let hover = ui.ctx().animate_bool_responsive(response.id, response.hovered());
                let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                painter.rect_filled(rect, 4.0, theme().control.gamma_multiply(hover));
                let font = egui::TextStyle::Body.resolve(ui.style());
                let keys = painter.text(
                    rect.right_center() - egui::vec2(12.0, 0.0),
                    Align2::RIGHT_CENTER,
                    keys,
                    egui::TextStyle::Small.resolve(ui.style()),
                    theme().faint,
                );
                painter.with_clip_rect(rect.with_max_x(keys.left() - 8.0)).text(
                    rect.left_center() + egui::vec2(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    text,
                    font,
                    theme().text.lerp_to_gamma(theme().bright, hover),
                );
                if response.clicked() {
                    action = Some(then);
                }
            };
            if has_map && self.size != Size::Narrow {
                entry(ui, "Show the map again", Action::ToggleMap);
            }
            if self.size == Size::Wide {
                entry(ui, "Start a search with the filters on the left", Action::Start);
            } else {
                entry(ui, "Choose filters and search", Action::ToggleFilters);
            }
            entry(ui, "Go to a seed or find anything\u{2026}", Action::Palette);
            entry(ui, "Open a workspace\u{2026}", Action::Open);
            if !self.recent.is_empty() {
                ui.add_space(14.0);
                ui.label(RichText::new("RECENT").small().strong().color(theme().faint));
                for (index, path) in self.recent.iter().enumerate().take(5) {
                    let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy();
                    entry(ui, &name, Action::OpenRecent(index));
                }
            }
        });
        action
    }

    pub fn ask_code(&mut self) {
        self.prompt = Some(Prompt {
            text: String::new(),
            error: String::new(),
        });
    }

    /// The window for a filter code to load.
    pub fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &mut self.prompt else { return };
        let mut done = false;
        let mut accept = false;
        let modal = modal(ctx, "prompt").show(ctx, |ui| {
            ui.set_width(sizes::dialog_width(ctx, 400.0));
            ui.label(RichText::new("Load filter code").strong().color(theme().bright));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut prompt.text)
                    .hint_text("Paste a filter code")
                    .margin(egui::vec2(8.0, 6.0))
                    .desired_width(f32::INFINITY),
            );
            accept = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if !accept {
                edit.request_focus();
            }
            if !prompt.error.is_empty() {
                ui.colored_label(theme().danger, &prompt.error);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let filled = !prompt.text.trim().is_empty();
                accept |= ui.add_enabled(filled, egui::Button::new("Load")).clicked();
                done = ui.button("Cancel").clicked();
            });
        });
        done |= modal.should_close();
        if accept && !done {
            let tab = &mut self.tabs[self.active];
            let result = tab
                .load_code(&prompt.text)
                .map_err(|error| format!("Cannot load this code: {error}."));
            match result {
                Ok(()) => done = true,
                Err(error) => prompt.error = error,
            }
        }
        if done {
            self.prompt = None;
        }
    }

    /// Every command that can be used now, with its shortcut.
    fn commands(&self, ctx: &egui::Context) -> Vec<(String, String, Action)> {
        let tab = &self.tabs[self.active];
        let (running, found) = (tab.running(), tab.found() > 0);
        let mut list: Vec<(String, String, Action)> = shortcuts()
            .into_iter()
            .filter(|(_, action, _)| match action {
                Action::Palette => false,
                Action::Start => !running,
                Action::Stop => running,
                _ => true,
            })
            .map(|(keys, action, text)| (text.to_owned(), ctx.format_shortcut(&keys), action))
            .collect();
        // The usual next step first.
        list.sort_by_key(|(_, _, action)| !matches!(action, Action::Start | Action::Stop));
        for (on, text, action) in [
            (found, "Copy all seeds", Action::CopySeeds),
            (found, "Export seeds", Action::ExportSeeds),
            (true, "Copy filter code", Action::CopyCode),
            (!running, "Load filter code", Action::AskCode),
            (!running, "Reset filters", Action::ResetFilters),
            (true, "Keyboard shortcuts", Action::Help(Help::Shortcuts)),
            (true, "About GoATS", Action::Help(Help::About)),
            (true, "Text size: small", Action::TextSize(0.85)),
            (true, "Text size: normal", Action::TextSize(1.0)),
            (true, "Text size: large", Action::TextSize(1.25)),
            (true, "Text size: extra large", Action::TextSize(1.5)),
            (true, "Exit", Action::Exit),
        ] {
            if on {
                list.push((text.to_owned(), String::new(), action));
            }
        }
        let themes = theme::THEMES.iter().enumerate();
        list.extend(
            themes.map(|(index, theme)| (format!("Theme: {}", theme.name), String::new(), Action::Theme(index))),
        );
        if !running {
            let version = tab.version;
            let filters = FILTERS.into_iter().filter(|title| version >= first_version(title));
            list.extend(filters.map(|title| (format!("Filter: {title}"), String::new(), Action::OpenFilter(title))));
        }
        for (kind, pos, away) in tab.map.iter().flat_map(|map| map.nearest()) {
            let text = format!("Nearest on the map: {}", kind.name());
            list.push((
                text,
                format!("{away:.0} blocks from spawn"),
                Action::ShowStructure(kind, pos),
            ));
        }
        for (index, path) in self.recent.iter().enumerate() {
            let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy();
            list.push((format!("Open recent: {name}"), String::new(), Action::OpenRecent(index)));
        }
        list
    }

    /// The command list under the top edge: type to narrow it, or type a seed.
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) -> Option<Action> {
        self.palette.as_ref()?;
        // The map may not be on the screen, and the list needs the spawn point.
        if let Some(map) = &mut self.tabs[self.active].map {
            map.receive();
        }
        let commands = self.commands(ctx);
        let palette = self.palette.as_mut()?;
        let words: Vec<String> = palette
            .text
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let mut list: Vec<(String, String, Action)> = commands
            .into_iter()
            .filter(|(text, ..)| {
                let text = text.to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect();
        if let Some((x, z)) = parse_place(&palette.text).filter(|_| self.tabs[self.active].map.is_some()) {
            list.insert(
                0,
                (
                    format!("Go to {x}, {z} on the map"),
                    String::new(),
                    Action::GoToBlock(x, z),
                ),
            );
        }
        if let Ok(seed) = palette.text.trim().parse::<i64>() {
            list.insert(0, (format!("Go to seed {seed}"), String::new(), Action::GoTo(seed)));
        } else if let Some(seed) = parse_seed(&palette.text) {
            // The game takes any text as a seed.
            let text = palette.text.trim();
            list.push((
                format!("Go to seed \u{201C}{text}\u{201D}"),
                seed.to_string(),
                Action::GoTo(seed),
            ));
        }
        let step = ctx.input_mut(|input| {
            i32::from(input.consume_key(NONE, Key::ArrowDown)) - i32::from(input.consume_key(NONE, Key::ArrowUp))
        });
        let last = list.len().saturating_sub(1);
        palette.chosen = palette.chosen.min(last).saturating_add_signed(step as isize).min(last);

        let mut picked = None;
        let id = egui::Id::new("palette");
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, egui::vec2(0.0, title_bar::HEIGHT + 4.0));
        let frame = egui::Frame::popup(&ctx.style()).inner_margin(8);
        let window = egui::Modal::new(id).area(area).frame(frame).show(ctx, |ui| {
            ui.set_width(sizes::dialog_width(ctx, 480.0));
            let touch = is_touch(ui);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut palette.text)
                    .hint_text("Seed, coordinates, filter, structure or command")
                    .margin(egui::vec2(8.0, if touch { 12.0 } else { 6.0 }))
                    .desired_width(f32::INFINITY),
            );
            if edit.changed() {
                palette.chosen = 0;
                palette.in_view = None;
            }
            if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                picked = list.get(palette.chosen).map(|(.., action)| *action);
            }
            edit.request_focus();
            ui.spacing_mut().item_spacing.y = 1.0;
            let height = (ctx.screen_rect().height() - 180.0).clamp(80.0, 380.0);
            // Without a minimum, a long list opens only a row or two high.
            let area = egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height);
            area.show(ui, |ui| {
                if list.is_empty() {
                    ui.label(RichText::new("Nothing matches.").color(theme().faint));
                }
                for (index, (text, keys, action)) in list.iter().enumerate() {
                    let (rect, row) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(26.0)),
                        Sense::click(),
                    );
                    let chosen = index == palette.chosen;
                    if chosen && palette.in_view != Some(index) {
                        palette.in_view = Some(index);
                        row.scroll_to_me(None);
                    }
                    let fill = match (chosen, row.hovered()) {
                        (true, _) => theme().accent.gamma_multiply(0.25),
                        (false, true) => theme().control,
                        _ => Color32::TRANSPARENT,
                    };
                    let painter = ui.painter();
                    painter.rect_filled(rect, 4.0, fill);
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let color = if chosen { theme().bright } else { theme().text };
                    let (left, right) = (rect.left_center(), rect.right_center());
                    painter.text(left + egui::vec2(8.0, 0.0), Align2::LEFT_CENTER, text, font, color);
                    let font = egui::TextStyle::Small.resolve(ui.style());
                    if !touch {
                        painter.text(
                            right - egui::vec2(8.0, 0.0),
                            Align2::RIGHT_CENTER,
                            keys,
                            font,
                            theme().faint,
                        );
                    }
                    if row.clicked() {
                        picked = Some(*action);
                    }
                }
            });
        });
        if picked.is_some() || window.should_close() {
            self.palette = None;
        }
        picked
    }

    pub fn help_ui(&mut self, ctx: &egui::Context) {
        let Some(help) = self.help else { return };
        let modal = modal(ctx, "help").show(ctx, |ui| {
            ui.set_width(sizes::dialog_width(ctx, 380.0));
            match help {
                Help::Shortcuts => {
                    ui.label(RichText::new("Keyboard shortcuts").strong().color(theme().bright));
                    ui.add_space(6.0);
                    let mut rows: Vec<(String, &str)> = shortcuts()
                        .iter()
                        .map(|(keys, _, text)| (ctx.format_shortcut(keys), *text))
                        .collect();
                    rows.push(("Up / Down".into(), "Previous or next found seed"));
                    let height = ctx.screen_rect().height() - 150.0;
                    egui::ScrollArea::vertical()
                        .max_height(height.max(80.0))
                        .show(ui, |ui| {
                            egui::Grid::new("shortcuts")
                                .num_columns(2)
                                .spacing([24.0, 6.0])
                                .show(ui, |ui| {
                                    for (keys, text) in rows {
                                        ui.label(RichText::new(keys).monospace().color(theme().bright));
                                        ui.label(text);
                                        ui.end_row();
                                    }
                                });
                        });
                }
                Help::About => {
                    ui.label(RichText::new("GoATS").strong().color(theme().bright));
                    ui.label(format!("Minecraft seed finder, version {}", env!("CARGO_PKG_VERSION")));
                    ui.add_space(6.0);
                    ui.label(
                        "GoATS by AeroAstroid. Biomes, structures and map colours: Cubiomes by Cubitect \
                         (MIT licence). FSG filter logic after AndyNovo. Window: egui by Emil Ernerfeldt.",
                    );
                }
            }
            ui.add_space(8.0);
            ui.button("Close").clicked()
        });
        if modal.inner || modal.should_close() {
            self.help = None;
        }
    }

    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|other| other != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(10);
    }

    /// The map with its own toolbar, or the start page.
    pub(super) fn center_ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> Option<Action> {
        let tab = &mut self.tabs[self.active];
        // Only a window with room beside the map can hide it.
        let size = self.size;
        if tab.map.is_none() || (!tab.map_open && size != Size::Narrow) {
            return egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| self.start_ui(ui))
                .inner;
        }
        // Looking at it on a screen of its own shows a hidden map again, also for the workspace file.
        tab.map_open = true;
        let mut inspect = None;
        let mut action = None;
        if let Some(map) = &mut tab.map {
            let (text, seed, mc_version) = (&mut tab.map_seed, map.seed, map.mc_version());
            map.ui(ui, size == Size::Narrow, |ui| {
                if size == Size::Medium && ui.button("Filters").clicked() {
                    action = Some(Action::ToggleFilters);
                }
                if size != Size::Narrow {
                    ui.label(RichText::new("Seed").color(theme().faint));
                }
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(text)
                            .font(egui::TextStyle::Monospace)
                            .margin(egui::vec2(6.0, if is_touch(ui) { 12.0 } else { 3.0 }))
                            .desired_width(match ui.available_width() {
                                _ if size != Size::Narrow => 170.0,
                                // With large text the dimension goes to a second row, so that all digits show.
                                width if width < 330.0 => width - 12.0,
                                width => width - 150.0,
                            }),
                    )
                    .on_hover_text("Type another seed and press Enter to see its map");
                if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    inspect = parse_seed(text).map(|seed| (seed, mc_version));
                } else if !edit.has_focus() {
                    *text = seed.to_string();
                }
                if size != Size::Narrow {
                    if ui.button("Copy").on_hover_text("Copy this seed").clicked() {
                        ctx.copy_text(seed.to_string());
                    }
                    ui.separator();
                }
            });
        }
        if let Some((seed, mc_version)) = inspect.filter(|(seed, _)| tab.map.as_ref().is_some_and(|m| m.seed != *seed))
        {
            // Another seed typed over one that follows the version of the form follows it as well.
            let follows = tab.map.as_ref().is_some_and(|map| map.follows_version);
            tab.inspect(ctx, seed, (!follows).then_some(mc_version));
        }
        // The toolbar has no close button of its own: hiding is in the View menu and on Ctrl+M.
        action
    }
}

/// A thin outline around a floating panel over the map.
pub fn floating() -> egui::Frame {
    egui::Frame::new()
        .fill(theme().card.gamma_multiply(0.97))
        .stroke(Stroke::new(1.0_f32, theme().line))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(12, 10))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_two_numbers_inside_the_world() {
        assert_eq!(parse_place("-272 528"), Some((-272, 528)));
        assert_eq!(parse_place("-272, 528"), Some((-272, 528)));
        assert_eq!(parse_place("573786423194240670"), None);
        assert_eq!(parse_place("1 2 3"), None);
        assert_eq!(parse_place("40000000 0"), None);
    }
}
