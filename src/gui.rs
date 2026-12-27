//! The desktop window: workspaces with their filters, searches, found seeds and maps.

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use theme::theme;

mod forecast;
mod icons;
mod map;
mod shell;
mod sizes;
mod theme;
mod title_bar;
mod workspace;

use eframe::egui;
use goats::cubiomes::Pos;
use goats::filter::{version_number, Filter, RpEnchant, SeedInfo};
use goats::search::{self, Control};
use map::MapView;
use shell::{group, section, Help, Look, Palette, Prompt};
use sizes::{amount, is_touch, Screen, Size};
use workspace::{Collection, Entry, Saved, SavedRun, SavedSeed};

const CODE_KEY: &str = "filter_code";
const THREADS_KEY: &str = "threads";
const SESSION_KEY: &str = "session";
const COLLECTIONS_KEY: &str = "collections";
const RECENT_KEY: &str = "recent_files";
const PANELS_KEY: &str = "panels";
const THEME_KEY: &str = "theme";
/// The ending of workspace files.
const EXTENSION: &str = "goats";
const FIRST_VERSION: i64 = 7;
const LAST_VERSION: i64 = 22;
/// Results kept in the list; a search without a seed limit would otherwise grow without bound.
const MAX_RESULTS: usize = 10_000;

struct Found {
    seed: i64,
    /// When this search found it; None for a seed read from a file.
    at: Option<Instant>,
    /// Seconds since the seed before it, or since the start; None in files of older versions.
    took: Option<f64>,
    details: String,
    info: SeedInfo,
}

#[derive(Default)]
struct Shared {
    control: Control,
    results: Mutex<Vec<Found>>,
    finished: AtomicBool,
}

struct Run {
    shared: Arc<Shared>,
    started: Instant,
    /// Set once the search has ended, to freeze the clock.
    elapsed: Option<Duration>,
    /// The filter of this search, for drawing maps of its seeds.
    filter: Filter,
    /// The same filter as a filter code, for saving.
    code: String,
    /// How many seeds the hash covers, and the hash: seeds are only ever added.
    hashed: Cell<(usize, u64)>,
    /// A finished search as written in the session file, and its number of seeds: writing
    /// thousands of seeds takes longer than a frame.
    text: RefCell<(usize, String)>,
    /// How long it was expected to take per seed.
    estimate: Option<goats::estimate::Estimate>,
}

impl Run {
    /// The seconds a seed was expected to take, if that was known at the start.
    fn expected(&self) -> Option<f64> {
        match self.estimate {
            Some(goats::estimate::Estimate::Every { seconds, .. }) => Some(seconds),
            _ => None,
        }
    }

    fn seeds_hash(&self) -> u64 {
        let results = self.shared.results.lock().unwrap();
        let (count, hash) = self.hashed.get();
        let hash = results[count..]
            .iter()
            .fold(hash, |hash, found| add_seed(hash, found.seed));
        self.hashed.set((results.len(), hash));
        hash
    }
}

/// One workspace: a filter form, its search and its map. Shown as a tab.
struct Tab {
    /// Tells tabs apart while a dialog is open and the tabs move.
    id: u64,
    /// The number in "Untitled 2", for a workspace that has no file yet.
    number: usize,
    path: Option<PathBuf>,
    /// The fingerprint when the file was last written or read; None when that never happened.
    saved: Option<u64>,
    filter: Filter,
    version: i64,
    unlimited: bool,
    /// The text of the seed field over the map.
    map_seed: String,
    message: String,
    run: Option<Run>,
    forecast: Option<forecast::Forecast>,
    map: Option<MapView>,
    map_open: bool,
    /// Set by a new search: the first seed it finds opens on the map, unless the map shows a seed
    /// the user chose.
    show_first: bool,
    /// Set when a seed was opened on purpose, until the window has turned to the map.
    opened: bool,
}

/// What the open file dialog is for.
enum Pending {
    Open,
    Save { tab: u64, then_close: bool },
    ExportSeeds { tab: u64 },
    ImportSeeds { collection: usize },
    ExportCollection { collection: usize },
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    threads: usize,
    collections: Vec<Collection>,
    collections_open: bool,
    filters_open: bool,
    seeds_open: bool,
    size: Size,
    /// Whether controls are sized for fingers, and whether a finger has been seen.
    large_controls: bool,
    touched: bool,
    /// The filters over the map, in a window of medium width.
    drawer_open: bool,
    /// The one part of the window a narrow window shows.
    screen: Screen,
    /// The text of the field that narrows the filter list.
    /// The filter picked in the search field, until its row has opened.
    open_filter: Option<&'static str>,
    /// Workspace files opened or saved lately, newest first.
    recent: Vec<PathBuf>,
    prompt: Option<Prompt>,
    palette: Option<Palette>,
    help: Option<Help>,
    /// The collection shown in the collections window.
    collection: usize,
    /// True after the first click on Delete, which a second click confirms.
    confirm_delete: bool,
    /// The answer of the system file dialog that is open, once it has one.
    dialog: Option<std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>>,
    ctx: egui::Context,
    pending: Option<Pending>,
    /// The tab with unsaved changes that the user asked to close.
    closing: Option<u64>,
    /// A problem with a file, shown until dismissed.
    notice: Option<String>,
    self_test: Option<SelfTest>,
}

/// Drives the window by itself and saves screenshots, to check it on systems nobody sits at.
struct SelfTest {
    dir: std::path::PathBuf,
    step: usize,
    /// Frames spent in this step.
    frames: usize,
    since: Instant,
    outcome: Arc<Mutex<Option<Result<(), String>>>>,
}

fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        image.width() as u32,
        image.height() as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(image.as_raw()).map_err(|e| e.to_string())
}

/// The form's starting values: the defaults of config.py, with every filter switched off.
pub fn default_filter() -> Filter {
    Filter {
        seed_requirement: 10,
        bast_range: 8,
        bast_types: 0b1111,
        bast_quadrants: 0b1111,
        fort_range: 8,
        fort_quadrants: 0b1111,
        sh_range_from_ref: 1300,
        village_range: 8,
        village_biome_code: 0b11111,
        village_quadrants: 0b1111,
        rp_range: 9,
        lava_range: 9,
        pool_minimum: 1,
        bt_range: 1,
        bt_exclude_range: 1,
        bt_minimum: 1,
        bt_maximum: 1,
        bt_quadrants: 0b1111,
        sp_range: 40,
        zero_direction: 0b11,
        zero_towers: 0b11_1111_1111,
        ship_range: 9,
        ship_types: 0b111,
        ship_quadrants: 0b1111,
        ravine_range: 9,
        ravine_quadrants: 0b1111,
        jt_range: 9,
        jt_quadrants: 0b1111,
        dt_range: 9,
        dt_quadrants: 0b1111,
        ..Filter::default()
    }
}

/// Fills the form from a filter code. Settings of filters that the code leaves off keep their defaults.
fn form_from_code(code: &str) -> Result<(Filter, i64), String> {
    let parsed = Filter::parse(code)?;
    let version = version_number(parsed.mc_version).unwrap_or(LAST_VERSION);
    if !(FIRST_VERSION..=LAST_VERSION).contains(&version) {
        return Err(format!("unsupported Minecraft version 1.{version}"));
    }
    let d = default_filter();
    let mut f = parsed.clone();
    macro_rules! keep_defaults {
        ($flag:ident: $($field:ident),+) => {
            if !parsed.$flag { $(f.$field = d.$field;)+ }
        };
    }
    keep_defaults!(bastion: bast_range, bast_types, bast_quadrants);
    keep_defaults!(fortress: fort_range, fort_quadrants);
    keep_defaults!(stronghold: sh_range_from_ref);
    keep_defaults!(village: village_range, village_biome_code, village_quadrants);
    keep_defaults!(ruined_portal: rp_range);
    keep_defaults!(lava_pool: lava_range, pool_minimum);
    keep_defaults!(buried_treasure: bt_range, bt_exclude_range, bt_minimum, bt_maximum, bt_quadrants);
    keep_defaults!(spawn_point: sp_range);
    keep_defaults!(end_towers: zero_direction, zero_towers);
    keep_defaults!(shipwreck: ship_range, ship_types, ship_quadrants);
    keep_defaults!(magma_ravine: ravine_range, ravine_quadrants);
    keep_defaults!(jungle_temple: jt_range, jt_quadrants);
    keep_defaults!(desert_temple: dt_range, dt_quadrants);
    Ok((f, version))
}

/// Everything the filters recorded about a found seed, as text.
fn describe(info: &SeedInfo, filter: &Filter) -> String {
    let mut parts = Vec::new();
    let mut section = |name: &str, positions: &[Pos]| {
        if !positions.is_empty() {
            let list: Vec<String> = positions.iter().map(|p| format!("({}, {})", p.x, p.z)).collect();
            parts.push(format!("{name} {}", list.join(" ")));
        }
    };
    if filter.spawn_point {
        section("Spawn", &[info.spawn_point]);
    }
    section("Treasure", info.buried_treasures.as_slice());
    section("Shipwreck", info.shipwrecks.as_slice());
    section("Portal", info.ruined_portal.as_slice());
    section("Village", info.villages.as_slice());
    section("Jungle temple", info.jungle_temples.as_slice());
    section("Desert temple", info.desert_temples.as_slice());
    section("Magma ravine", info.magma_ravines.as_slice());
    section("Lava pool", info.lava_pools.as_slice());
    section("Bastion", info.bastions.as_slice());
    section("Fortress", info.fortresses.as_slice());
    if filter.buried_treasure && filter.check_bt_loot {
        let l = info.bt_loot;
        parts.push(format!(
            "Loot: {} iron, {} gold, {} diamond, {} emerald, {} TNT, {} fish",
            l.iron, l.gold, l.diamond, l.emerald, l.tnt, l.food
        ));
    }
    parts.join("   ")
}

/// The window's look: the colours of the chosen theme, short animations.
/// "touch" makes everything large enough for a finger.
fn apply_theme(ctx: &egui::Context, touch: bool) {
    use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle};
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(17.0)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
        (TextStyle::Small, FontId::proportional(12.0)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.menu_margin = egui::Margin::same(5);
    style.animation_time = 0.12;
    if touch {
        style.text_styles.insert(TextStyle::Body, FontId::proportional(16.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(16.0));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(15.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(13.0));
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size = egui::vec2(44.0, 44.0);
        style.spacing.icon_width = 22.0;
        style.spacing.icon_width_inner = 14.0;
    }

    let v = &mut style.visuals;
    let colors = theme();
    *v = if colors.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = theme().background;
    v.window_fill = theme().card;
    v.window_stroke = Stroke::new(1.0_f32, theme().line);
    v.extreme_bg_color = colors.field;
    v.faint_bg_color = colors.background.lerp_to_gamma(colors.card, 0.5);
    v.selection.bg_fill = theme().accent.gamma_multiply(0.25);
    v.selection.stroke = Stroke::new(1.0_f32, theme().accent);
    v.hyperlink_color = theme().accent;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    let raised = |by: f32| colors.control.lerp_to_gamma(colors.text, by);
    let hover = raised(0.1);
    for (widget, fill, outline) in [
        (&mut v.widgets.noninteractive, theme().card, theme().line),
        (&mut v.widgets.inactive, theme().control, Color32::TRANSPARENT),
        (&mut v.widgets.hovered, hover, raised(0.26)),
        (&mut v.widgets.active, raised(0.16), theme().accent),
        (&mut v.widgets.open, hover, raised(0.26)),
    ] {
        widget.corner_radius = CornerRadius::same(4);
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0_f32, outline);
        widget.fg_stroke = Stroke::new(1.0_f32, theme().text);
        widget.expansion = 0.0;
    }
    v.widgets.hovered.fg_stroke.color = theme().bright;
    // Text is read, not selected; seeds have Copy buttons.
    style.interaction.selectable_labels = false;
    // The theme chosen here, whatever the system prefers.
    let (own, system) = if colors.dark {
        (egui::Theme::Dark, egui::SystemTheme::Dark)
    } else {
        (egui::Theme::Light, egui::SystemTheme::Light)
    };
    ctx.set_theme(own);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(system));
    ctx.all_styles_mut(|s| *s = style.clone());
}

/// "golden_sword" and "curse" names as text: "Golden sword", "Curse of vanishing".
fn game_name(name: &str) -> String {
    let words = match name {
        "binding_curse" => "curse of binding".to_owned(),
        "vanishing_curse" => "curse of vanishing".to_owned(),
        _ => name.replace('_', " "),
    };
    words[..1].to_uppercase() + &words[1..]
}

/// Picks the enchanted golden item a portal chest must hold.
fn portal_enchantment(ui: &mut egui::Ui, wish: &mut RpEnchant) {
    use goats::loot::{enchantment_name, golden_item, portal_enchantments, GOLDEN_ITEMS};
    ui.label("Enchanted item").on_hover_text(
        "The chest must hold this item. About 1 in 8 portals has other loot in the game than calculated, \
         mostly portals buried in caves.",
    );
    let width = ui.available_width().min(280.0);
    let list = |id: &str, text: String| {
        egui::ComboBox::from_id_salt(id)
            .selected_text(text)
            .width(width)
            .height(320.0)
    };
    let enchant = enchantment_name(wish.enchant).map_or("No enchantment asked for".to_owned(), game_name);
    list("rp_enchantment", enchant).show_ui(ui, |ui| {
        if ui
            .selectable_label(wish.enchant == 0, "No enchantment asked for")
            .clicked()
        {
            *wish = RpEnchant::default();
        }
        for (number, name, _) in portal_enchantments(wish.item) {
            if ui.selectable_label(wish.enchant == number, game_name(name)).clicked() {
                wish.enchant = number;
                wish.level = 1;
            }
        }
    });
    if wish.enchant == 0 {
        return;
    }
    // Only items that can have it.
    let fits = |item: i32| portal_enchantments(item).iter().any(|e| e.0 == wish.enchant);
    let items: Vec<i32> = (1..=GOLDEN_ITEMS.len() as i32).filter(|&item| fits(item)).collect();
    let item = golden_item(wish.item).map_or("On any item".to_owned(), game_name);
    list("rp_item", item).show_ui(ui, |ui| {
        ui.selectable_value(&mut wish.item, 0, "On any item");
        for number in items {
            let name = golden_item(number).map(game_name).unwrap_or_default();
            ui.selectable_value(&mut wish.item, number, name);
        }
    });
    let highest = portal_enchantments(0)
        .iter()
        .find(|e| e.0 == wish.enchant)
        .map_or(1, |e| e.2);
    wish.level = wish.level.clamp(1, highest);
    if highest > 1 {
        number(ui, "Lowest level", &mut wish.level, 1..=highest);
    }
}

/// A sliding on/off switch.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = if is_touch(ui) {
        egui::vec2(44.0, 26.0)
    } else {
        egui::vec2(28.0, 16.0)
    };
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let enabled = ui.is_enabled();
        // On a light theme the white knob needs a darker track.
        let off = if theme().dark {
            theme().control
        } else {
            theme().control.lerp_to_gamma(theme().faint, 0.45)
        };
        let track = if enabled {
            off.lerp_to_gamma(theme().accent, how_on)
        } else {
            theme().control.gamma_multiply(0.5)
        };
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, track);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob = if enabled {
            egui::Color32::WHITE
        } else {
            egui::Color32::GRAY
        };
        let grow = if response.hovered() { 1.0 } else { 0.0 };
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), radius - 3.0 + grow * 0.7, knob);
    }
    response
}

/// A window in the middle that everything else waits for.
fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    egui::Modal::new(egui::Id::new(id)).frame(egui::Frame::popup(&ctx.style()).inner_margin(16))
}

/// A cell of a drop-down list: filled on hover, in the accent colour when chosen.
fn menu_item(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let height = ui.fonts(|fonts| fonts.row_height(&font)) + 10.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool_responsive(response.id, response.hovered());
        let fill = if selected {
            theme().accent.gamma_multiply(0.22)
        } else {
            theme().card.lerp_to_gamma(theme().control, hover)
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let color = if selected {
            theme().accent
        } else {
            ui.visuals().text_color()
        };
        let left = rect.left_center() + egui::vec2(12.0, 0.0);
        ui.painter()
            .text(left, egui::Align2::LEFT_CENTER, text, font.clone(), color);
        if selected {
            let right = rect.right_center() - egui::vec2(12.0, 0.0);
            ui.painter()
                .text(right, egui::Align2::RIGHT_CENTER, "\u{2714}", font, color);
        }
    }
    response
}

/// A count with a unit that grows with it: 950, 12.3 K, 4.5 M, 1.2 B, 3.4 T.
fn short_count(count: f64) -> String {
    const UNITS: [&str; 5] = ["", " K", " M", " B", " T"];
    let mut value = count.max(0.0);
    let mut unit = 0;
    // 999.95 would be shown as 1000.0, so it already belongs to the next unit.
    while value >= 999.95 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0}")
    } else if value < 99.95 {
        format!("{value:.1}{}", UNITS[unit])
    } else {
        format!("{value:.0}{}", UNITS[unit])
    }
}

/// Seconds as "12.3 s", "4 m 05 s" or "2 h 03 m".
fn short_time(seconds: f64) -> String {
    let whole = seconds as u64;
    if whole < 60 {
        format!("{seconds:.1} s")
    } else if whole < 3600 {
        format!("{} m {:02} s", whole / 60, whole % 60)
    } else {
        format!("{} h {:02} m", whole / 3600, whole / 60 % 60)
    }
}

/// The one coloured button of a panel, as wide as the panel.
fn primary_button(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y.max(32.0)),
        egui::Sense::click(),
    );
    let hover = ui.ctx().animate_bool_responsive(response.id, response.hovered());
    let color = ui
        .ctx()
        .animate_value_with_time(response.id.with("hue"), f32::from(color == theme().danger), 0.15);
    let color = theme()
        .accent
        .lerp_to_gamma(theme().danger, color)
        .lerp_to_gamma(egui::Color32::WHITE, 0.12 * hover);
    let rect = if response.is_pointer_button_down_on() {
        rect.shrink(1.0)
    } else {
        rect
    };
    ui.painter().rect_filled(rect, 5.0, color);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(14.5),
        theme().on_accent,
    );
    response
}

fn number(ui: &mut egui::Ui, label: &str, value: &mut i32, range: std::ops::RangeInclusive<i32>) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            amount(ui, value, range);
        });
    });
}

fn bit(ui: &mut egui::Ui, mask: &mut i32, bit: i32, label: &str) {
    let mut on = (*mask >> bit) & 1 != 0;
    if ui.checkbox(&mut on, label).changed() {
        *mask = (*mask & !(1 << bit)) | ((on as i32) << bit);
    }
}

fn flags(ui: &mut egui::Ui, title: &str, mask: &mut i32, items: &[(i32, &str)]) {
    ui.label(title);
    ui.horizontal_wrapped(|ui| {
        for &(b, label) in items {
            bit(ui, mask, b, label);
        }
    });
}

fn quadrants(ui: &mut egui::Ui, mask: &mut i32) {
    flags(
        ui,
        "Quadrants",
        mask,
        &[(0, "-X -Z"), (2, "+X -Z"), (1, "-X +Z"), (3, "+X +Z")],
    );
}

fn loot(ui: &mut egui::Ui, items: &mut [(&str, &mut i32, i32)]) {
    ui.label("Minimum loot");
    // Each filter's grid needs its own id, or they overwrite each other's column widths.
    let id = ui.id().with(("loot", items.first().map(|item| &*item.1 as *const i32)));
    if is_touch(ui) {
        for (label, value, max) in items.iter_mut() {
            number(ui, label, value, 0..=*max);
        }
        return;
    }
    egui::Grid::new(id).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
        for (i, (label, value, max)) in items.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(*value).range(0..=*max));
                ui.label(*label);
            });
            if i % 2 == 1 {
                ui.end_row();
            }
        }
    });
}

/// The first minor version that has the structure a filter looks for.
fn first_version(title: &str) -> i64 {
    match title {
        "Bastion" | "Ruined portal" => 16,
        "Buried treasure" | "Shipwreck" | "Magma ravine" => 13,
        "Zero cycle tower" => 9,
        _ => FIRST_VERSION,
    }
}

impl Tab {
    fn load_code(&mut self, code: &str) -> Result<(), String> {
        let (filter, version) = form_from_code(code)?;
        self.unlimited = filter.seed_requirement >= u64::MAX - 1;
        self.filter = filter;
        if self.unlimited {
            self.filter.seed_requirement = 10;
        }
        self.version = version;
        Ok(())
    }

    fn code(&self) -> Result<String, String> {
        let mut filter = self.filter.clone();
        if self.unlimited {
            filter.seed_requirement = u64::MAX - 1;
        }
        filter.to_code(self.version)
    }

    fn running(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|r| !r.shared.finished.load(Ordering::Relaxed))
    }

    fn start(&mut self, ctx: &egui::Context, threads: usize) {
        let parsed = self
            .code()
            .and_then(|code| Filter::parse(&code).map(|filter| (code, filter)));
        let (code, filter) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                self.message = error;
                return;
            }
        };
        self.message.clear();
        let shared = Arc::new(Shared {
            control: Control {
                background: true,
                ..Control::default()
            },
            ..Shared::default()
        });
        let started = Instant::now();
        self.run = Some(Run {
            shared: shared.clone(),
            started,
            elapsed: None,
            filter: filter.clone(),
            code,
            hashed: Cell::default(),
            text: RefCell::default(),
            estimate: self
                .forecast
                .take()
                .and_then(|forecast| forecast.result_for(&filter, threads)),
        });

        let ctx = ctx.clone();
        let rng_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        std::thread::spawn(move || {
            search::run_with(&filter, threads, rng_seed, &shared.control, |seed, info| {
                let mut results = shared.results.lock().unwrap();
                if results.len() < MAX_RESULTS {
                    let now = Instant::now();
                    let before = results.last().and_then(|found| found.at).unwrap_or(started);
                    results.push(Found {
                        seed,
                        at: Some(now),
                        took: Some((now - before).as_secs_f64()),
                        details: describe(info, &filter),
                        info: *info,
                    });
                } else {
                    shared.control.stop.store(true, Ordering::Relaxed);
                }
                // Seeds can arrive faster than the window can draw them.
                ctx.request_repaint_after(Duration::from_millis(50));
                Ok(())
            });
            shared.finished.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    /// What the file would hold if the workspace were saved now.
    fn snapshot(&self) -> Saved {
        let run = self.run.as_ref().map(|run| SavedRun {
            code: run.code.clone(),
            checked: run.shared.control.checked.load(Ordering::Relaxed),
            seconds: run.elapsed.unwrap_or_else(|| run.started.elapsed()).as_secs_f64(),
            expected: run.expected(),
            seeds: run
                .shared
                .results
                .lock()
                .unwrap()
                .iter()
                .map(|found| SavedSeed {
                    seed: found.seed,
                    took: found.took,
                    info: found.info,
                })
                .collect(),
        });
        Saved {
            code: self.saved_code(),
            run,
            map: self.map.as_ref().filter(|_| self.map_open).map(MapView::state),
        }
    }

    /// Fills the workspace from a file's contents. On an error nothing has changed.
    fn restore(&mut self, ctx: &egui::Context, saved: &Saved) -> Result<(), String> {
        form_from_code(&saved.code)?;
        let run = match &saved.run {
            Some(run) => {
                let filter = Filter::parse(&run.code)?;
                let shared = Shared::default();
                shared.control.checked.store(run.checked, Ordering::Relaxed);
                shared.finished.store(true, Ordering::Relaxed);
                *shared.results.lock().unwrap() = run
                    .seeds
                    .iter()
                    .map(|saved| Found {
                        seed: saved.seed,
                        at: None,
                        took: saved.took,
                        details: describe(&saved.info, &filter),
                        info: saved.info,
                    })
                    .collect();
                Some(Run {
                    shared: Arc::new(shared),
                    started: Instant::now(),
                    elapsed: Some(Duration::try_from_secs_f64(run.seconds).unwrap_or_default()),
                    filter,
                    code: run.code.clone(),
                    hashed: Cell::default(),
                    text: RefCell::default(),
                    estimate: run.expected.map(|seconds| goats::estimate::Estimate::Every {
                        seconds,
                        seeds: 0.0,
                        spread: 0.0,
                    }),
                })
            }
            None => None,
        };
        self.load_code(&saved.code)?;
        self.map = None;
        self.map_open = false;
        self.run = run;
        if let Some(map) = &saved.map {
            // A seed of the search gets its marks back; one typed by hand is drawn for the form's version.
            let searched = self.run.as_ref().and_then(|run| {
                let results = run.shared.results.lock().unwrap();
                results
                    .iter()
                    .any(|found| found.seed == map.seed)
                    .then_some(run.filter.mc_version)
            });
            self.inspect(ctx, map.seed, searched);
            if let Some(view) = &mut self.map {
                view.restore(map);
            }
        }
        self.message.clear();
        Ok(())
    }

    /// The form as a filter code. A form that is not a valid filter yet (a group with nothing
    /// selected) cannot be written, so the searched filter or the default stands in for it.
    fn saved_code(&self) -> String {
        self.code()
            .ok()
            .or_else(|| self.run.as_ref().map(|run| run.code.clone()))
            .or_else(|| default_filter().to_code(self.version).ok())
            .unwrap_or_default()
    }

    /// The workspace as JSON, like snapshot().to_value() but without rewriting a finished search.
    fn session_text(&self) -> String {
        let Some(run) = self
            .run
            .as_ref()
            .filter(|run| run.elapsed.is_some() && run.shared.finished.load(Ordering::Relaxed))
        else {
            return self.snapshot().to_value().to_string();
        };
        let count = run.shared.results.lock().unwrap().len();
        let mut text = run.text.borrow_mut();
        if text.1.is_empty() || text.0 != count {
            let search = self.snapshot().run.map(|run| run.to_value().to_string());
            *text = (count, search.unwrap_or_default());
        }
        let rest = Saved {
            code: self.saved_code(),
            run: None,
            map: self.map.as_ref().filter(|_| self.map_open).map(MapView::state),
        };
        let mut json = rest.to_value().to_string();
        json.pop();
        json + ",\"search\":" + &text.1 + "}"
    }

    /// Changes whenever something that a file holds changes, apart from where the map looks.
    fn fingerprint(&self) -> u64 {
        let run = self.run.as_ref().map(|run| (run.code.as_str(), run.seeds_hash()));
        let map = self.map.as_ref().filter(|_| self.map_open).map(|map| map.seed);
        fingerprint(&self.saved_code(), run, map)
    }

    fn dirty(&self) -> bool {
        // A form that is not a filter yet has no code to compare, so it counts as changed.
        self.code().is_err() || self.saved != Some(self.fingerprint())
    }

    fn title(&self) -> String {
        self.path.as_ref().and_then(|path| path.file_stem()).map_or_else(
            || format!("Untitled {}", self.number),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// The found seeds as a text file, or as a table with what was found.
    fn seeds_text(&self, csv: bool) -> String {
        let Some(run) = &self.run else { return String::new() };
        let results = run.shared.results.lock().unwrap();
        if csv {
            let mut text = String::from("seed,details,seconds,expected_seconds\n");
            for found in results.iter() {
                let seconds = |time: Option<f64>| time.map_or(String::new(), |time| format!("{time:.3}"));
                text += &format!(
                    "{},\"{}\",{},{}\n",
                    found.seed,
                    found.details.replace('"', "\"\""),
                    seconds(found.took),
                    seconds(run.expected())
                );
            }
            text
        } else {
            results.iter().map(|found| format!("{}\n", found.seed)).collect()
        }
    }

    fn filters_ui(&mut self, ui: &mut egui::Ui, open: Option<&'static str>) {
        let v = &Look {
            version: self.version,
            filter: self.filter.clone(),
            open,
        };
        let f = &mut self.filter;
        ui.spacing_mut().item_spacing.y = 0.0;

        let dist = 0..=64;
        group(ui, "OVERWORLD");
        section(
            ui,
            v,
            "Buried treasure",
            "One or more buried treasures near the origin. 1.13+",
            &mut f.buried_treasure,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.bt_range, 0..=16);
                number(ui, "No other treasure within (chunks)", &mut f.bt_exclude_range, 0..=16);
                ui.horizontal(|ui| {
                    ui.label("Treasures, from and to");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        amount(ui, &mut f.bt_maximum, 1..=8);
                        amount(ui, &mut f.bt_minimum, 1..=8);
                    });
                });
                f.bt_exclude_range = f.bt_exclude_range.max(f.bt_range);
                f.bt_maximum = f.bt_maximum.max(f.bt_minimum);
                let l = &mut f.bt_loot;
                loot(
                    ui,
                    &mut [
                        ("iron", &mut l.iron, 32),
                        ("gold", &mut l.gold, 32),
                        ("TNT", &mut l.tnt, 16),
                        ("emerald", &mut l.emerald, 24),
                        ("diamond", &mut l.diamond, 6),
                        ("fish", &mut l.food, 8),
                    ],
                );
                quadrants(ui, &mut f.bt_quadrants);
            },
        );
        section(
            ui,
            v,
            "Shipwreck",
            "A shipwreck in an ocean near the origin. 1.13+",
            &mut f.shipwreck,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.ship_range, dist.clone());
                flags(
                    ui,
                    "Types",
                    &mut f.ship_types,
                    &[(2, "front half"), (1, "back half"), (0, "full ship")],
                );
                let l = &mut f.ship_loot;
                loot(
                    ui,
                    &mut [
                        ("iron", &mut l.iron, 64),
                        ("gold", &mut l.gold, 64),
                        ("emerald", &mut l.emerald, 64),
                        ("diamond", &mut l.diamond, 16),
                        ("carrot", &mut l.carrot, 64),
                        ("wheat", &mut l.wheat, 64),
                        ("TNT", &mut l.tnt, 16),
                    ],
                );
                quadrants(ui, &mut f.ship_quadrants);
            },
        );
        section(
            ui,
            v,
            "Ruined portal",
            "An above-ground ruined portal near the origin. 1.16+",
            &mut f.ruined_portal,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.rp_range, dist.clone());
                ui.checkbox(&mut f.lava_portal, "Portal with lava");
                let l = &mut f.rp_loot;
                let enchantments = v.version >= 21;
                if enchantments && l.looting > 0 {
                    l.enchant = l.wish().unwrap_or_default();
                    l.looting = 0;
                }
                let mut items = vec![
                    ("iron", &mut l.iron, 16),
                    ("gold", &mut l.gold, 64),
                    ("obsidian", &mut l.obby, 16),
                ];
                if !enchantments {
                    items.push(("looting level", &mut l.looting, 3));
                }
                loot(ui, &mut items);
                if enchantments {
                    portal_enchantment(ui, &mut l.enchant);
                }
                let mut light = l.light != 0;
                ui.checkbox(&mut light, "Fire source (fire charge, flint and steel, or flint)");
                l.light = light as i32;
            },
        );
        section(ui, v, "Village", "A village near the origin.", &mut f.village, |ui| {
            number(ui, "Max distance (chunks)", &mut f.village_range, dist.clone());
            flags(
                ui,
                "Biomes",
                &mut f.village_biome_code,
                &[(4, "plains"), (3, "desert"), (2, "savanna"), (1, "taiga"), (0, "snowy")],
            );
            quadrants(ui, &mut f.village_quadrants);
        });
        section(
            ui,
            v,
            "Desert temple",
            "A desert temple near the origin.",
            &mut f.desert_temple,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.dt_range, dist.clone());
                let l = &mut f.dt_loot;
                loot(
                    ui,
                    &mut [
                        ("iron", &mut l.iron, 64),
                        ("gold", &mut l.gold, 64),
                        ("diamond", &mut l.diamond, 24),
                        ("emerald", &mut l.emerald, 24),
                        ("gunpowder", &mut l.gunpowder, 64),
                        ("enchanted apple", &mut l.god_apple, 4),
                    ],
                );
                quadrants(ui, &mut f.dt_quadrants);
            },
        );
        section(
            ui,
            v,
            "Jungle temple",
            "A jungle temple near the origin.",
            &mut f.jungle_temple,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.jt_range, dist.clone());
                quadrants(ui, &mut f.jt_quadrants);
            },
        );
        section(
            ui,
            v,
            "Lava pool",
            "Potential surface lava pools near the origin. Reliable on 1.16 and 1.17 only.",
            &mut f.lava_pool,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.lava_range, dist.clone());
                number(ui, "Min pools", &mut f.pool_minimum, 1..=10);
            },
        );
        section(
            ui,
            v,
            "Magma ravine",
            "A wide ocean ravine with magma near the origin. 1.13+, about 95% accurate.",
            &mut f.magma_ravine,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.ravine_range, dist.clone());
                quadrants(ui, &mut f.ravine_quadrants);
            },
        );
        section(
            ui,
            v,
            "Spawn point",
            "World spawn near the origin. Slow.",
            &mut f.spawn_point,
            |ui| {
                number(ui, "Max distance (blocks)", &mut f.sp_range, 0..=2000);
                ui.checkbox(
                    &mut f.sp_accuracy,
                    "Exact spawn (very slow; otherwise about 80% accurate)",
                );
            },
        );
        section(
            ui,
            v,
            "Stronghold",
            "A stronghold close to the origin, or to the (150, 150) nether blind coordinates.",
            &mut f.stronghold,
            |ui| {
                ui.checkbox(
                    &mut f.fsg_stronghold,
                    "Measure from the (150, 150) blind in the fortress quadrant",
                );
                number(ui, "Max distance (blocks)", &mut f.sh_range_from_ref, 0..=30000);
                ui.checkbox(&mut f.check_sh_ocean, "In a deep ocean");
            },
        );

        group(ui, "NETHER");
        section(
            ui,
            v,
            "Bastion",
            "A bastion near the origin. 1.16+",
            &mut f.bastion,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.bast_range, dist.clone());
                flags(
                    ui,
                    "Types",
                    &mut f.bast_types,
                    &[(3, "bridge"), (2, "treasure"), (1, "stables"), (0, "housing")],
                );
                quadrants(ui, &mut f.bast_quadrants);
            },
        );
        section(
            ui,
            v,
            "Fortress",
            "A fortress near the origin.",
            &mut f.fortress,
            |ui| {
                number(ui, "Max distance (chunks)", &mut f.fort_range, dist.clone());
                ui.checkbox(&mut f.double_spawner, "Two blaze spawners next to each other");
                quadrants(ui, &mut f.fort_quadrants);
            },
        );

        group(ui, "END");
        section(
            ui,
            v,
            "End cage",
            "Limits the height of the obsidian cage at the End spawn.",
            &mut f.end_cage,
            |ui| {
                number(ui, "Max height (0 = no cage)", &mut f.cage_limit, 0..=64);
            },
        );
        section(
            ui,
            v,
            "Zero cycle tower",
            "Dragon direction and tower for a zero cycle. 1.9+",
            &mut f.end_towers,
            |ui| {
                flags(
                    ui,
                    "Dragon direction",
                    &mut f.zero_direction,
                    &[(1, "front"), (0, "back")],
                );
                let towers = [76, 79, 82, 85, 88, 91, 94, 97, 100, 103];
                let items: Vec<(i32, String)> = towers
                    .iter()
                    .enumerate()
                    .map(|(i, height)| (9 - i as i32, height.to_string()))
                    .collect();
                let items: Vec<(i32, &str)> = items.iter().map(|(b, s)| (*b, s.as_str())).collect();
                flags(ui, "Towers", &mut f.zero_towers, &items);
            },
        );
    }
}

/// Tells one saved state of a workspace from another, apart from where the map looks.
/// "run" is the code of the search and the hash of its seeds.
fn fingerprint(code: &str, run: Option<(&str, u64)>, map_seed: Option<i64>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (code, run, map_seed).hash(&mut hasher);
    hasher.finish()
}

fn saved_fingerprint(saved: &Saved) -> u64 {
    let run = saved.run.as_ref().map(|run| {
        let seeds = run.seeds.iter().fold(0, |hash, found| add_seed(hash, found.seed));
        (run.code.as_str(), seeds)
    });
    fingerprint(&saved.code, run, saved.map.as_ref().map(|map| map.seed))
}

fn add_seed(hash: u64, seed: i64) -> u64 {
    (hash.rotate_left(5) ^ seed as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(1)
}

/// Writes a file through a temporary one, so that a failure leaves the old contents in place.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let failed = |e: std::io::Error| format!("Cannot write {}: {e}.", path.display());
    let name = path.file_name().unwrap_or_default();
    // A name of its own, and only ever a new file: nothing that already exists is touched.
    let mut number = std::process::id();
    let (temporary, mut file) = loop {
        let mut temporary = std::ffi::OsString::from(".");
        temporary.push(name);
        temporary.push(format!(".{number}.tmp"));
        let temporary = path.with_file_name(temporary);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => number = number.wrapping_add(1),
            Err(e) => return Err(failed(e)),
        }
    };
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| std::fs::rename(&temporary, path)).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        failed(e)
    })
}

/// The collections as menu entries. Returns the one picked, which may be a new one.
fn pick_collection(ui: &mut egui::Ui, collections: &mut Vec<Collection>) -> Option<usize> {
    let mut picked = None;
    for (index, collection) in collections.iter().enumerate() {
        if ui
            .button(format!("{} ({})", collection.name, collection.seeds.len()))
            .clicked()
        {
            picked = Some(index);
        }
    }
    if !collections.is_empty() {
        ui.separator();
    }
    if ui.button("+ New collection").clicked() {
        collections.push(new_collection(collections));
        picked = Some(collections.len() - 1);
    }
    if picked.is_some() {
        ui.close_menu();
    }
    picked
}

/// An empty collection with a name none of the others has.
fn new_collection(collections: &[Collection]) -> Collection {
    let name = (1..)
        .map(|n| format!("Collection {n}"))
        .find(|name| collections.iter().all(|c| &c.name != name))
        .unwrap_or_default();
    Collection {
        name,
        seeds: Vec::new(),
    }
}

impl Tab {
    fn new(number: usize) -> Tab {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut tab = Tab {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            number,
            path: None,
            saved: None,
            filter: default_filter(),
            version: LAST_VERSION,
            unlimited: false,
            map_seed: String::new(),
            message: String::new(),
            run: None,
            forecast: None,
            map: None,
            map_open: false,
            show_first: false,
            opened: false,
        };
        // A fresh workspace has nothing worth saving.
        tab.saved = Some(tab.fingerprint());
        tab
    }

    /// Shows the map of any seed. A seed of the search keeps the marks of what was found in it;
    /// another one is drawn for the given version, or the version of the form.
    fn inspect(&mut self, ctx: &egui::Context, seed: i64, mc_version: Option<i32>) {
        let version = usize::try_from(self.version).ok();
        let follows_version = mc_version.is_none();
        let mc_version = mc_version.or_else(|| goats::filter::SUPPORTED_VERSIONS.get(version?).copied());
        // The marks of the search belong to the version that was searched.
        let found = self
            .run
            .as_ref()
            .filter(|run| Some(run.filter.mc_version) == mc_version)
            .and_then(|run| {
                let results = run.shared.results.lock().unwrap();
                let found = results.iter().find(|found| found.seed == seed)?;
                Some(MapView::new(ctx, seed, &found.info, &run.filter))
            });
        let map = found.or_else(|| {
            let mut filter = default_filter();
            (filter.mc_version, filter.spawn_point) = (mc_version?, false);
            Some(MapView::new(ctx, seed, &SeedInfo::default(), &filter))
        });
        if let Some(mut map) = map {
            map.follows_version = follows_version;
            self.map = Some(map);
            self.map_open = true;
            self.opened = true;
        }
    }

    fn has_found(&self, seed: i64) -> bool {
        self.run.as_ref().is_some_and(|run| {
            let results = run.shared.results.lock().unwrap();
            results.iter().any(|found| found.seed == seed)
        })
    }

    /// Puts the first found seed on the map without turning to the map or showing a hidden one.
    fn open_first(&mut self, ctx: &egui::Context) {
        let open = self.map_open || self.map.is_none();
        let first = self.run.as_ref().and_then(|run| {
            let results = run.shared.results.lock().unwrap();
            Some((results.first()?.seed, run.filter.mc_version))
        });
        if let Some((seed, mc_version)) = first {
            self.inspect(ctx, seed, Some(mc_version));
            (self.map_open, self.opened) = (open, false);
        }
    }

    /// Hides or shows the map. With no map yet, the first found seed gets one.
    fn toggle_map(&mut self, ctx: &egui::Context) {
        if self.map.is_some() {
            self.map_open = !self.map_open;
            return;
        }
        let first = self.run.as_ref().and_then(|run| {
            let results = run.shared.results.lock().unwrap();
            Some((results.first()?.seed, run.filter.mc_version))
        });
        if let Some((seed, mc_version)) = first {
            self.inspect(ctx, seed, Some(mc_version));
        }
    }

    /// Whether the tab is as new: closing or replacing it loses nothing.
    fn untouched(&self) -> bool {
        self.path.is_none() && self.run.is_none() && !self.dirty()
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.shared.control.stop.store(true, Ordering::Relaxed);
        }
    }
}

fn command(key: egui::Key) -> egui::KeyboardShortcut {
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key)
}

fn command_shift(key: egui::Key) -> egui::KeyboardShortcut {
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, key)
}

/// What kind of file a dialog asks for.
#[derive(Clone, Copy)]
enum Kind {
    Workspace,
    SeedList,
    SeedExport,
}

impl Kind {
    fn filters(self) -> &'static [(&'static str, &'static [&'static str])] {
        match self {
            Kind::Workspace => &[("GoATS workspace", &[EXTENSION])],
            Kind::SeedList => &[("Seed list", &["txt", "csv"])],
            Kind::SeedExport => &[("Seeds as text", &["txt"]), ("Seeds as table (CSV)", &["csv"])],
        }
    }
}

/// A seed as typed: a number, or any text, which the game turns into a number the same way.
fn parse_seed(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.parse().unwrap_or_else(|_| {
        let hash = text
            .encode_utf16()
            .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        i64::from(hash)
    }))
}

/// What a click in the File menu, a tab or a shortcut asks for.
#[derive(Clone, Copy, PartialEq)]
enum Action {
    New,
    Open,
    Save,
    SaveAs,
    Close(usize),
    CloseActive,
    Select(usize),
    Next,
    Previous,
    OpenRecent(usize),
    Exit,
    Start,
    Stop,
    AskCode,
    Palette,
    GoTo(i64),
    GoToBlock(i32, i32),
    ShowStructure(map::Kind, Pos),
    OpenFilter(&'static str),
    Show(Screen),
    TextSize(f32),
    Theme(usize),
    CopyCode,
    CopySeeds,
    ResetFilters,
    ExportSeeds,
    Collections,
    ToggleFilters,
    ToggleSeeds,
    ToggleMap,
    Help(Help),
}

/// What a click in the collections window asks for.
enum CollectionAction {
    Import,
    Export,
    Map(i64, i64),
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        apply_theme(&cc.egui_ctx, false);
        let mut app = App {
            tabs: Vec::new(),
            active: 0,
            threads: cores,
            collections: Vec::new(),
            collections_open: false,
            filters_open: true,
            seeds_open: true,
            size: Size::Wide,
            large_controls: false,
            touched: false,
            drawer_open: false,
            screen: Screen::Filters,
            open_filter: None,
            recent: Vec::new(),
            prompt: None,
            palette: None,
            help: None,
            collection: 0,
            confirm_delete: false,
            dialog: None,
            ctx: cc.egui_ctx.clone(),
            pending: None,
            closing: None,
            notice: None,
            self_test: None,
        };
        if let Some(storage) = cc.storage {
            if let Some(index) = storage.get_string(THEME_KEY).and_then(|name| theme::by_name(&name)) {
                theme::choose(index);
                apply_theme(&cc.egui_ctx, false);
            }
            if let Some(threads) = storage.get_string(THREADS_KEY).and_then(|t| t.parse().ok()) {
                app.threads = usize::clamp(threads, 1, cores.max(1));
            }
            if let Some(collections) = storage.get_string(COLLECTIONS_KEY) {
                app.collections = workspace::collections_from_json(&collections);
            }
            if let Some(recent) = storage.get_string(RECENT_KEY) {
                app.recent = recent.lines().map(PathBuf::from).collect();
            }
            if let Some(panels) = storage.get_string(PANELS_KEY) {
                app.filters_open = !panels.contains("no filters");
                app.seeds_open = !panels.contains("no seeds");
            }
            if let Some(session) = storage.get_string(SESSION_KEY) {
                app.restore_session(&cc.egui_ctx, &session);
            } else if let Some(code) = storage.get_string(CODE_KEY) {
                // Settings of a version that had no workspaces.
                let mut tab = Tab::new(1);
                if tab.load_code(&code).is_ok() {
                    tab.saved = Some(tab.fingerprint());
                    app.tabs.push(tab);
                }
            }
        }
        if app.tabs.is_empty() {
            app.tabs.push(Tab::new(1));
        }
        app.active = app.active.min(app.tabs.len() - 1);
        app
    }

    /// The open tabs as text, so that the next start shows them again, saved or not.
    fn session(&self) -> String {
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .map(|tab| {
                let about = serde_json::json!({
                    "number": tab.number,
                    "path": tab.path.as_ref().map(|path| path.to_string_lossy()),
                    "dirty": tab.dirty(),
                })
                .to_string();
                format!("{},\"workspace\":{}}}", about.trim_end_matches('}'), tab.session_text())
            })
            .collect();
        format!("{{\"active\":{},\"tabs\":[{}]}}", self.active, tabs.join(","))
    }

    fn restore_session(&mut self, ctx: &egui::Context, session: &str) {
        let Ok(session) = serde_json::from_str::<serde_json::Value>(session) else {
            return;
        };
        let tabs = session.get("tabs").and_then(|tabs| tabs.as_array());
        for entry in tabs.into_iter().flatten() {
            let Some(saved) = entry.get("workspace").and_then(|w| Saved::from_value(w).ok()) else {
                continue;
            };
            let number = entry.get("number").and_then(|n| n.as_u64()).unwrap_or(1) as usize;
            let mut tab = Tab::new(number);
            if tab.restore(ctx, &saved).is_err() {
                continue;
            }
            tab.path = entry.get("path").and_then(|p| p.as_str()).map(PathBuf::from);
            let dirty = entry.get("dirty").and_then(|d| d.as_bool()).unwrap_or(true);
            tab.saved = (!dirty).then(|| tab.fingerprint());
            self.tabs.push(tab);
        }
        self.active = session.get("active").and_then(|a| a.as_u64()).unwrap_or(0) as usize;
    }

    fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn new_tab(&mut self) {
        let number = (1..)
            .find(|n| self.tabs.iter().all(|tab| tab.path.is_some() || tab.number != *n))
            .unwrap_or(1);
        self.tabs.push(Tab::new(number));
        self.active = self.tabs.len() - 1;
    }

    /// Writes the workspace of a tab to a file, which becomes the tab's file.
    fn write(&mut self, index: usize, path: &Path) -> Result<(), String> {
        let others = self.tabs.iter().enumerate().filter(|(other, _)| *other != index);
        if others.into_iter().any(|(_, tab)| tab.path.as_deref() == Some(path)) {
            return Err(format!(
                "{} is open in another tab. Close that tab or choose another name.",
                path.display()
            ));
        }
        let tab = &mut self.tabs[index];
        if let Err(error) = tab.code() {
            return Err(format!("The filters cannot be saved yet. {error}"));
        }
        // The fingerprint is of what was written, so seeds found meanwhile still count as unsaved.
        let saved = tab.snapshot();
        write_file(path, &saved.to_json())?;
        tab.path = Some(path.to_path_buf());
        tab.saved = Some(saved_fingerprint(&saved));
        self.remember(path);
        Ok(())
    }

    /// Opens a workspace file in a tab of its own, or shows the tab that already has it.
    fn open(&mut self, ctx: &egui::Context, path: &Path) -> Result<(), String> {
        if let Some(index) = self.tabs.iter().position(|tab| tab.path.as_deref() == Some(path)) {
            self.active = index;
            return Ok(());
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("Cannot read {}: {e}.", path.display()))?;
        let saved = Saved::from_json(&text).map_err(|e| format!("Cannot open {}: {e}.", path.display()))?;
        let mut tab = Tab::new(1);
        tab.restore(ctx, &saved)
            .map_err(|e| format!("Cannot open {}: {e}.", path.display()))?;
        tab.path = Some(path.to_path_buf());
        tab.saved = Some(tab.fingerprint());
        // An empty first tab makes way, as in an editor.
        if self.tabs.len() == 1 && self.tabs[0].untouched() {
            self.tabs.clear();
        }
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.remember(path);
        Ok(())
    }

    /// Opens the file dialog of the system. It runs beside the window, which keeps drawing.
    fn ask(&mut self, pending: Pending, save: bool, name: &str, kind: Kind) {
        if self.dialog.is_some() {
            return;
        }
        let mut dialog = rfd::FileDialog::new();
        for (label, extensions) in kind.filters() {
            dialog = dialog.add_filter(*label, extensions);
        }
        let folder = match &pending {
            Pending::Save { tab, .. } => self.tab_index(*tab).and_then(|index| self.tabs[index].path.clone()),
            _ => None,
        };
        if let Some(folder) = folder.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(folder);
        }
        if save {
            dialog = dialog.set_file_name(format!("{name}.{}", kind.filters()[0].1[0]));
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let asked = Instant::now();
            let path = if save { dialog.save_file() } else { dialog.pick_file() };
            // Without a dialog program Linux answers "nothing chosen" at once; nobody cancels that fast.
            let missing = cfg!(target_os = "linux") && path.is_none() && asked.elapsed() < Duration::from_millis(250);
            let _ = sender.send(if missing {
                Err(
                    "This system has no file dialog. Install zenity or an XDG desktop portal (xdg-desktop-portal) \
                     and try again."
                        .to_owned(),
                )
            } else {
                Ok(path)
            });
            ctx.request_repaint();
        });
        self.dialog = Some(receiver);
        self.pending = Some(pending);
    }

    fn save(&mut self, index: usize, then_close: bool) {
        match self.tabs[index].path.clone() {
            Some(path) => match self.write(index, &path) {
                Ok(()) if then_close => self.remove(index),
                Ok(()) => {}
                Err(error) => self.notice = Some(error),
            },
            None => self.save_as(index, then_close),
        }
    }

    fn save_as(&mut self, index: usize, then_close: bool) {
        let (tab, name) = (self.tabs[index].id, self.tabs[index].title());
        self.ask(Pending::Save { tab, then_close }, true, &name, Kind::Workspace);
    }

    fn remove(&mut self, index: usize) {
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(1));
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    fn close(&mut self, index: usize) {
        if self.tabs[index].dirty() {
            self.active = index;
            self.closing = Some(self.tabs[index].id);
        } else {
            self.remove(index);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::New => self.new_tab(),
            Action::Show(screen) => self.screen = screen,
            Action::TextSize(size) => self.ctx.set_zoom_factor(size),
            Action::Theme(index) => {
                theme::choose(index);
                apply_theme(&self.ctx, self.large_controls);
            }
            Action::ToggleMap if self.size == Size::Narrow => self.screen = Screen::Map,
            Action::ToggleMap => {
                let ctx = self.ctx.clone();
                self.tabs[self.active].toggle_map(&ctx);
            }
            Action::Open => self.ask(Pending::Open, false, "", Kind::Workspace),
            Action::Save => self.save(self.active, false),
            Action::SaveAs => self.save_as(self.active, false),
            Action::Close(index) => self.close(index),
            Action::CloseActive => self.close(self.active),
            Action::Select(index) => self.active = index,
            Action::Next => self.active = (self.active + 1) % self.tabs.len(),
            Action::Previous => self.active = (self.active + self.tabs.len() - 1) % self.tabs.len(),
            Action::OpenRecent(index) => {
                let ctx = self.ctx.clone();
                if let Some(path) = self.recent.get(index).cloned() {
                    if let Err(error) = self.open(&ctx, &path) {
                        self.recent.retain(|other| *other != path);
                        self.notice = Some(error);
                    }
                }
            }
            Action::Exit => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::Start => {
                let ctx = self.ctx.clone();
                let tab = &mut self.tabs[self.active];
                if !tab.running() {
                    let own_seed = tab.map.as_ref().is_some_and(|map| !tab.has_found(map.seed));
                    tab.start(&ctx, self.threads);
                    tab.show_first = tab.message.is_empty() && !own_seed;
                    // A problem with the filters is shown in their panel.
                    let started = tab.message.is_empty();
                    self.filters_open |= !started;
                    self.seeds_open |= started;
                    self.drawer_open = !started && self.size == Size::Medium;
                    self.screen = if started { Screen::Seeds } else { Screen::Filters };
                }
            }
            Action::Stop => {
                if let Some(run) = &self.tabs[self.active].run {
                    run.shared.control.stop.store(true, Ordering::Relaxed);
                }
            }
            Action::AskCode => {
                if !self.tabs[self.active].running() {
                    self.ask_code();
                }
            }
            Action::Palette => self.palette = Some(Palette::default()),
            Action::GoTo(seed) => {
                let ctx = self.ctx.clone();
                self.tabs[self.active].inspect(&ctx, seed, None);
            }
            Action::GoToBlock(x, z) => {
                if let Some(map) = &mut self.tabs[self.active].map {
                    map.fly_to(x as f32, z as f32);
                    self.tabs[self.active].map_open = true;
                    self.tabs[self.active].opened = true;
                }
            }
            Action::ShowStructure(kind, pos) => {
                if let Some(map) = &mut self.tabs[self.active].map {
                    map.show(kind, pos);
                    self.tabs[self.active].map_open = true;
                    self.tabs[self.active].opened = true;
                }
            }
            Action::OpenFilter(title) => {
                self.open_filter = Some(title);
                match self.size {
                    Size::Wide => self.filters_open = true,
                    Size::Medium => self.drawer_open = true,
                    Size::Narrow => self.screen = Screen::Filters,
                }
            }
            Action::CopyCode => match self.tabs[self.active].code() {
                Ok(code) => self.ctx.copy_text(code),
                Err(error) => self.notice = Some(error),
            },
            Action::CopySeeds => self.ctx.copy_text(self.tabs[self.active].seeds_text(false)),
            Action::ResetFilters => self.tabs[self.active].filter = default_filter(),
            Action::ToggleFilters => match self.size {
                Size::Wide => self.filters_open = !self.filters_open,
                Size::Medium => self.drawer_open = !self.drawer_open,
                Size::Narrow => self.screen = self.screen.toggled(Screen::Filters),
            },
            Action::ToggleSeeds if self.size == Size::Narrow => self.screen = self.screen.toggled(Screen::Seeds),
            Action::ToggleSeeds => self.seeds_open = !self.seeds_open,
            Action::Help(help) => self.help = Some(help),
            Action::ExportSeeds => {
                let (tab, name) = (self.tabs[self.active].id, self.tabs[self.active].title());
                self.ask(
                    Pending::ExportSeeds { tab },
                    true,
                    &format!("{name} seeds"),
                    Kind::SeedExport,
                );
            }
            Action::Collections => self.collections_open = !self.collections_open,
        }
    }

    /// Carries out what the file dialog was opened for, once a file is chosen.
    fn picked(&mut self, ctx: &egui::Context, pending: Pending, mut path: PathBuf) -> Result<(), String> {
        let csv = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        let write = |path: &Path, text: String| write_file(path, &text);
        match pending {
            Pending::Open => self.open(ctx, &path),
            Pending::Save { tab, then_close } => {
                let Some(index) = self.tab_index(tab) else {
                    return Ok(());
                };
                if path.extension().is_none() {
                    path.set_extension(EXTENSION);
                    // The dialog asked about replacing the name as typed, not this one.
                    if path.exists() && self.tabs[index].path.as_deref() != Some(path.as_path()) {
                        return Err(format!(
                            "{} already exists. Pick it in the list to replace it.",
                            path.display()
                        ));
                    }
                }
                self.write(index, &path)?;
                if then_close {
                    self.remove(index);
                }
                Ok(())
            }
            Pending::ExportSeeds { tab } => match self.tab_index(tab) {
                Some(index) => write(&path, self.tabs[index].seeds_text(csv)),
                None => Ok(()),
            },
            Pending::ExportCollection { collection } => match self.collections.get(collection) {
                Some(collection) if csv => write(&path, collection.to_csv()),
                Some(collection) => write(&path, collection.to_text()),
                None => Ok(()),
            },
            Pending::ImportSeeds { collection } => {
                let text =
                    std::fs::read_to_string(&path).map_err(|e| format!("Cannot read {}: {e}.", path.display()))?;
                let seeds = workspace::seeds_from_text(&text);
                if seeds.is_empty() {
                    return Err(format!(
                        "{} has no seeds: one number per line is expected.",
                        path.display()
                    ));
                }
                let version = self.tabs[self.active].version;
                if let Some(collection) = self.collections.get_mut(collection) {
                    for seed in seeds {
                        collection.add(Entry {
                            seed,
                            version,
                            note: String::new(),
                            details: String::new(),
                        });
                    }
                }
                Ok(())
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Option<Action> {
        let new_tab = (command(egui::Key::T), Action::New, "");
        ctx.input_mut(|input| {
            shell::shortcuts()
                .into_iter()
                .chain([new_tab])
                .find(|(keys, ..)| input.consume_shortcut(keys))
                .map(|(_, action, _)| action)
        })
    }

    /// Asks what to do with the unsaved changes of the tab being closed.
    fn closing_ui(&mut self, ctx: &egui::Context) {
        let Some(index) = self.closing.and_then(|id| self.tab_index(id)) else {
            self.closing = None;
            return;
        };
        let mut choice = None;
        modal(ctx, "closing").show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(format!("Save {}?", self.tabs[index].title()));
            ui.label("It has changes that are not in a file.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(0);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    choice = Some(2);
                }
            });
        });
        if let Some(choice) = choice {
            self.closing = None;
            match choice {
                0 => self.save(index, true),
                1 => self.remove(index),
                _ => {}
            }
        }
    }

    fn collections_ui(&mut self, ctx: &egui::Context) {
        let mut open = self.collections_open;
        let mut action = None;
        let narrow = self.size == Size::Narrow;
        let screen = ctx.screen_rect();
        let mut window = egui::Window::new("Collections")
            .title_bar(false)
            .frame(egui::Frame::window(&ctx.style()).inner_margin(12));
        window = if narrow {
            let room = screen.size() - egui::vec2(26.0, 26.0);
            window.fixed_pos(screen.min).fixed_size(room)
        } else {
            let size = egui::vec2(
                560.0_f32.min(screen.width() - 60.0),
                440.0_f32.min(screen.height() - 120.0),
            );
            window.default_size(size).default_pos(screen.center() - size / 2.0)
        };
        window.show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Collections").strong().color(theme().bright));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if shell::quiet_button(ui, true, "\u{00D7}")
                        .on_hover_text("Close")
                        .clicked()
                    {
                        open = false;
                    }
                });
            });
            if self.collections.is_empty() {
                let hint = "Keep seeds here from the menu of a found seed, or start an empty collection.";
                ui.label(egui::RichText::new(hint).color(theme().faint));
            }
            ui.horizontal_wrapped(|ui| {
                for (index, collection) in self.collections.iter().enumerate() {
                    let text = format!("{} ({})", collection.name, collection.seeds.len());
                    if ui.selectable_label(index == self.collection, text).clicked() {
                        self.collection = index;
                        self.confirm_delete = false;
                    }
                }
                if ui.button("+ New").clicked() {
                    self.collections.push(new_collection(&self.collections));
                    self.collection = self.collections.len() - 1;
                    self.confirm_delete = false;
                }
            });
            self.collection = self.collection.min(self.collections.len().saturating_sub(1));
            let Some(collection) = self.collections.get_mut(self.collection) else {
                return;
            };
            ui.separator();
            let mut delete = false;
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut collection.name)
                        .hint_text("Name")
                        .margin(egui::vec2(8.0, if is_touch(ui) { 12.0 } else { 4.0 }))
                        .desired_width(180.0),
                );
                if ui
                    .add_enabled(!collection.seeds.is_empty(), egui::Button::new("Copy all"))
                    .clicked()
                {
                    ctx.copy_text(collection.to_text());
                }
                if ui
                    .button("Import")
                    .on_hover_text("Add the seeds of a text or CSV file")
                    .clicked()
                {
                    action = Some(CollectionAction::Import);
                }
                if ui
                    .add_enabled(!collection.seeds.is_empty(), egui::Button::new("Export"))
                    .on_hover_text("Write the seeds to a text or CSV file")
                    .clicked()
                {
                    action = Some(CollectionAction::Export);
                }
                let text = if self.confirm_delete {
                    egui::RichText::new("Really delete?").color(theme().danger)
                } else {
                    egui::RichText::new("Delete")
                };
                if ui.button(text).clicked() {
                    // An empty collection goes at once; one with seeds asks first.
                    delete = self.confirm_delete || collection.seeds.is_empty();
                    self.confirm_delete = !delete;
                }
            });
            ui.separator();
            let mut remove = None;
            let rows = collection.seeds.len();
            // The window can be narrower than the program's, so its own width decides.
            let stacked = ui.available_width() < 420.0;
            let row_height = if stacked { 112.0 } else { 52.0 };
            ui.spacing_mut().item_spacing.y = 6.0;
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show_rows(ui, row_height, rows, |ui, rows| {
                    for index in rows {
                        let entry = &mut collection.seeds[index];
                        let then = shell::collection_card(ui, entry, row_height, stacked);
                        match then {
                            Some(shell::CardAction::Map) => {
                                action = Some(CollectionAction::Map(entry.seed, entry.version));
                                // The window would cover the map.
                                open = !narrow;
                            }
                            Some(shell::CardAction::Remove) => remove = Some(index),
                            None => {}
                        }
                    }
                });
            if let Some(index) = remove {
                collection.seeds.remove(index);
            }
            if delete {
                self.collections.remove(self.collection);
            }
        });
        self.collections_open = open;
        let collection = self.collection;
        match action {
            Some(CollectionAction::Import) => {
                self.ask(Pending::ImportSeeds { collection }, false, "", Kind::SeedList);
            }
            Some(CollectionAction::Export) => {
                let name = self.collections[collection].name.clone();
                self.ask(Pending::ExportCollection { collection }, true, &name, Kind::SeedExport);
            }
            Some(CollectionAction::Map(seed, version)) => {
                let mc_version = usize::try_from(version)
                    .ok()
                    .and_then(|v| goats::filter::SUPPORTED_VERSIONS.get(v).copied());
                if mc_version.is_some() {
                    self.tabs[self.active].inspect(ctx, seed, mc_version);
                }
            }
            None => {}
        }
    }

    fn finish_self_test(&mut self, ctx: &egui::Context, outcome: Result<(), String>) {
        // The test stays set, so that closing the window does not save its filter over the user's.
        if let Some(test) = &self.self_test {
            test.outcome.lock().unwrap().get_or_insert(outcome);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// One frame of the self test: start, search, map, each ending with a screenshot.
    fn self_test_step(&mut self, ctx: &egui::Context) -> Result<(), String> {
        const NAMES: [&str; 8] = [
            "1-start",
            "2-results",
            "3-map",
            "4-reopened",
            "5-phone-filters",
            "6-phone-map",
            "7-phone-seeds",
            "8-tablet",
        ];
        let size = |width, height| {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(width, height)));
        };
        ctx.request_repaint();
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let threads = self.threads;
        let tab = &self.tabs[self.active];
        let running = tab.running();
        let found = tab
            .run
            .as_ref()
            .map_or(0, |run| run.shared.results.lock().unwrap().len());
        let map_ready = tab.map.as_ref().is_some_and(MapView::ready);
        let Some(test) = &mut self.self_test else { return Ok(()) };
        if test.outcome.lock().unwrap().is_some() {
            return Ok(());
        }
        test.frames += 1;
        if test.since.elapsed() > Duration::from_secs(120) {
            return Err(format!("step {} did not finish in two minutes", test.step));
        }
        // Even steps wait for the window to settle and ask for a screenshot; odd steps save it and act.
        if test.step % 2 == 0 {
            let settled = match test.step {
                2 => !running && found > 0,
                4 | 6 => map_ready,
                _ => true,
            };
            if settled && test.frames > 40 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                test.step += 1;
            }
            return Ok(());
        }
        let Some(image) = shot else { return Ok(()) };
        let expected = match test.step / 2 {
            0..=3 => Size::Wide,
            4..=6 => Size::Narrow,
            _ => Size::Medium,
        };
        if self.size != expected {
            return Err(format!("the window is {:?} instead of {expected:?}", self.size));
        }
        save_png(&test.dir.join(format!("{}.png", NAMES[test.step / 2])), &image)?;
        // The title bar and the bottom of the filter panel must be dark on every system.
        for (x, y) in [(image.width() / 2, 4), (4, image.height() - 4)] {
            let pixel = image[(x, y)];
            if u32::from(pixel.r()) + u32::from(pixel.g()) + u32::from(pixel.b()) > 200 {
                return Err(format!("pixel ({x}, {y}) is {pixel:?}: the window is not dark"));
            }
        }
        test.step += 1;
        test.frames = 0;
        test.since = Instant::now();
        let (step, file) = (test.step, test.dir.join("self-test.goats"));
        let tab = &mut self.tabs[self.active];
        match step {
            2 => {
                tab.filter = default_filter();
                tab.filter.buried_treasure = true;
                tab.filter.bt_loot.iron = 25;
                tab.filter.seed_requirement = 5;
                tab.version = LAST_VERSION;
                tab.unlimited = false;
                tab.start(ctx, threads);
                if !tab.message.is_empty() {
                    return Err(tab.message.clone());
                }
            }
            4 => {
                if found != 5 {
                    return Err(format!("the search found {found} seeds instead of 5"));
                }
                let Some(run) = &tab.run else {
                    return Err("no search".into());
                };
                let results = run.shared.results.lock().unwrap();
                let map = MapView::new(ctx, results[0].seed, &results[0].info, &run.filter);
                drop(results);
                tab.map = Some(map);
                tab.map_open = true;
            }
            6 => {
                // Save the workspace, open the file in a second tab and compare.
                let before = tab.snapshot();
                // Written here, not by the tab: opening a tab's own file would only show that tab.
                std::fs::write(&file, before.to_json()).map_err(|e| e.to_string())?;
                self.open(ctx, &file)?;
                let after = self.tabs[self.active].snapshot();
                // The clock is written in whole nanoseconds, so it may differ in the last digit.
                let text = |mut saved: Saved| {
                    if let Some(run) = &mut saved.run {
                        run.seconds = 0.0;
                    }
                    saved.to_json()
                };
                if self.tabs.len() != 2 || text(after) != text(before) {
                    return Err("the reopened workspace differs from the saved one".into());
                }
            }
            8 => {
                size(390.0, 700.0);
                self.screen = Screen::Filters;
            }
            10 => self.screen = Screen::Map,
            12 => self.screen = Screen::Seeds,
            14 => {
                size(820.0, 700.0);
                self.drawer_open = true;
            }
            _ => self.finish_self_test(ctx, Ok(())),
        }
        Ok(())
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.self_test.is_some() {
            if let Err(error) = self.self_test_step(ctx) {
                self.finish_self_test(ctx, Err(error));
            }
        }
        // Also for tabs in the background, whose searches end unseen.
        for run in self.tabs.iter_mut().filter_map(|tab| tab.run.as_mut()) {
            if run.shared.finished.load(Ordering::Relaxed) && run.elapsed.is_none() {
                run.elapsed = Some(run.started.elapsed());
            }
        }
        // While a dialog asks something, the shortcuts must not change the tabs under it.
        let asking = self.dialog.is_some()
            || self.closing.is_some()
            || self.notice.is_some()
            || self.prompt.is_some()
            || self.palette.is_some()
            || self.help.is_some();
        let mut action = if asking { None } else { self.shortcuts(ctx) };
        self.fit(ctx);
        let tab = &mut self.tabs[self.active];
        if std::mem::take(&mut tab.opened) {
            self.screen = Screen::Map;
            tab.show_first = false;
        }
        if tab.show_first && tab.found() > 0 {
            tab.show_first = false;
            tab.open_first(ctx);
        }
        action = match self.size {
            Size::Narrow => self.narrow_ui(ctx),
            _ => self.panels_ui(ctx),
        }
        .or(action);
        action = self.palette_ui(ctx).or(action);
        if let Some(action) = action {
            self.act(action);
        }
        self.prompt_ui(ctx);
        self.help_ui(ctx);

        if self.collections_open {
            self.collections_ui(ctx);
        }
        self.closing_ui(ctx);
        let answer = self.dialog.as_ref().map(|dialog| dialog.try_recv());
        match answer {
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => {
                // The window waits behind the dialog.
                modal(ctx, "file_dialog").show(ctx, |ui| {
                    ui.label("Choose a file in the dialog that has opened.");
                });
            }
            Some(answer) => {
                self.dialog = None;
                let pending = self.pending.take();
                match (answer, pending) {
                    (Ok(Ok(Some(path))), Some(pending)) => {
                        if let Err(error) = self.picked(ctx, pending, path) {
                            self.notice = Some(error);
                        }
                    }
                    (Ok(Err(error)), _) => self.notice = Some(error),
                    _ => {}
                }
            }
            None => {}
        }
        if let Some(notice) = &self.notice {
            let mut close = false;
            modal(ctx, "notice").show(ctx, |ui| {
                ui.set_width(sizes::dialog_width(ctx, 380.0));
                ui.label(notice);
                ui.add_space(8.0);
                close = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
            if close {
                self.notice = None;
            }
        }
        if self.tabs.iter().any(Tab::running) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        pointer_cursor(ctx);
        title_bar::window_edges(ctx);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        title_bar::release_pointer(ctx, input);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.self_test.is_some() {
            return;
        }
        storage.set_string(SESSION_KEY, self.session());
        storage.set_string(COLLECTIONS_KEY, workspace::collections_to_json(&self.collections));
        storage.set_string(THEME_KEY, theme().name.to_string());
        storage.set_string(THREADS_KEY, self.threads.to_string());
        let recent: Vec<_> = self.recent.iter().map(|path| path.to_string_lossy()).collect();
        storage.set_string(RECENT_KEY, recent.join("\n"));
        let hidden = [(self.filters_open, "no filters"), (self.seeds_open, "no seeds")];
        let hidden: Vec<&str> = hidden.iter().filter(|(open, _)| !open).map(|(_, name)| *name).collect();
        storage.set_string(PANELS_KEY, hidden.join(","));
    }
}

/// Shows the hand cursor over anything that reacts to a click.
fn pointer_cursor(ctx: &egui::Context) {
    let hovered: Vec<egui::Id> = ctx.interaction_snapshot(|snapshot| snapshot.hovered.iter().copied().collect());
    let clickable = hovered
        .into_iter()
        .filter_map(|id| ctx.read_response(id))
        .any(|response| response.enabled() && response.sense.senses_click());
    if clickable {
        ctx.output_mut(|output| {
            if output.cursor_icon == egui::CursorIcon::Default {
                output.cursor_icon = egui::CursorIcon::PointingHand;
            }
        });
    }
}

fn options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: title_bar::without_system_bar(
            egui::ViewportBuilder::default()
                .with_icon(icons::window_icon())
                .with_inner_size([1280.0, 860.0])
                .with_min_inner_size([320.0, 320.0]),
        ),
        ..Default::default()
    }
}

pub fn run() -> Result<(), String> {
    eframe::run_native("GoATS", options(), Box::new(|cc| Ok(Box::new(App::new(cc))))).map_err(|e| e.to_string())
}

/// Opens the window, runs a small search, opens a map and saves a screenshot of each stage into the folder.
pub fn self_test(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let outcome = Arc::new(Mutex::new(None));
    let test = SelfTest {
        dir: dir.to_path_buf(),
        step: 0,
        frames: 0,
        since: Instant::now(),
        outcome: outcome.clone(),
    };
    let mut options = options();
    // The self test must not read or change the user's saved settings.
    options.persist_window = false;
    eframe::run_native(
        "GoATS",
        options,
        Box::new(|cc| {
            let mut app = App::new(cc);
            theme::choose(0);
            apply_theme(&cc.egui_ctx, false);
            app.tabs = vec![Tab::new(1)];
            app.active = 0;
            app.collections.clear();
            app.self_test = Some(test);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())?;
    let outcome = outcome.lock().unwrap().take();
    outcome.unwrap_or_else(|| Err("the window closed before the self test finished".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_seeds_follow_the_game() {
        assert_eq!(parse_seed(" -4270062248109054868 "), Some(-4270062248109054868));
        // Text is hashed as Java's String.hashCode does.
        assert_eq!(parse_seed("hello world"), Some(1794106052));
        assert_eq!(parse_seed("   "), None);
    }

    #[test]
    fn the_default_form_is_a_valid_filter() {
        let mut filter = default_filter();
        let code = filter.to_code(LAST_VERSION).unwrap();
        assert_eq!(Filter::parse(&code).unwrap().seed_requirement, 10);

        // Switching every filter on still gives a code the parser accepts in full.
        filter.bastion = true;
        filter.fortress = true;
        filter.stronghold = true;
        filter.village = true;
        filter.ruined_portal = true;
        filter.lava_pool = true;
        filter.buried_treasure = true;
        filter.spawn_point = true;
        filter.end_towers = true;
        filter.shipwreck = true;
        filter.magma_ravine = true;
        filter.jungle_temple = true;
        filter.desert_temple = true;
        filter.end_cage = true;
        let code = filter.to_code(LAST_VERSION).unwrap();
        let parsed = Filter::parse(&code).unwrap();
        filter.mc_version = parsed.mc_version;
        assert_eq!(parsed, filter);
    }

    #[test]
    fn a_growing_search_keeps_its_fingerprint_and_session_text_right() {
        let mut tab = Tab::new(1);
        let shared = Arc::new(Shared::default());
        tab.run = Some(Run {
            shared: shared.clone(),
            started: Instant::now(),
            elapsed: Some(Duration::from_secs(1)),
            filter: default_filter(),
            code: tab.saved_code(),
            hashed: Cell::default(),
            text: RefCell::default(),
            estimate: None,
        });
        let mut last = tab.fingerprint();
        for seed in 0..5 {
            shared.results.lock().unwrap().push(Found {
                seed,
                at: None,
                took: Some(0.5),
                details: String::new(),
                info: SeedInfo::default(),
            });
            shared.finished.store(seed == 4, Ordering::Relaxed);
            let saved = tab.snapshot();
            assert_ne!(tab.fingerprint(), last);
            last = tab.fingerprint();
            assert_eq!(last, saved_fingerprint(&saved));
            for _ in 0..2 {
                let text: serde_json::Value = serde_json::from_str(&tab.session_text()).unwrap();
                assert_eq!(text, saved.to_value());
            }
        }
    }

    #[test]
    fn counts_and_times_pick_their_unit() {
        let counts = [
            (0.0, "0"),
            (999.0, "999"),
            (1000.0, "1.0 K"),
            (999_949.0, "1000 K"),
            (999_950.0, "1.0 M"),
            (27_500_000.0, "27.5 M"),
            (150_000_000.0, "150 M"),
            (2_340_000_000.0, "2.3 B"),
            (5.6e12, "5.6 T"),
            (7.0e15, "7000 T"),
        ];
        for (count, text) in counts {
            assert_eq!(short_count(count), text);
        }
        assert_eq!(short_time(4.14), "4.1 s");
        assert_eq!(short_time(245.9), "4 m 05 s");
        assert_eq!(short_time(7390.0), "2 h 03 m");
    }

    #[test]
    fn loading_a_code_keeps_defaults_for_unused_filters() {
        let (filter, version) = form_from_code("20 10 1 0 0 0 0 0 0 1 1 1 1 1 25 0 0 0 6 6 15 0 0 0 0 0 0 0").unwrap();
        assert_eq!(version, 20);
        assert!(filter.buried_treasure && !filter.village);
        assert_eq!(filter.bt_loot.iron, 25);
        assert_eq!(filter.village_quadrants, 0b1111);
        assert!(form_from_code("5 1 0").is_err());
    }
}
