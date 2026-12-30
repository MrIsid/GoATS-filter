//! The desktop window: a form for the filters, a start/stop button and the list of found seeds.

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod icons;
mod map;
mod workspace;

use eframe::egui;
use goats::cubiomes::Pos;
use goats::filter::{version_name, version_number, Filter, SeedInfo};
use goats::search::{self, Control};
use map::MapView;
use workspace::{Collection, Entry, Saved, SavedRun, SavedSeed};

const CODE_KEY: &str = "filter_code";
const THREADS_KEY: &str = "threads";
const SESSION_KEY: &str = "session";
const COLLECTIONS_KEY: &str = "collections";
/// The ending of workspace files.
const EXTENSION: &str = "goats";
const FIRST_VERSION: i64 = 7;
const LAST_VERSION: i64 = 22;
/// Results kept in the list; a search without a seed limit would otherwise grow without bound.
const MAX_RESULTS: usize = 10_000;

struct Found {
    seed: i64,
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
}

impl Run {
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
    code_input: String,
    /// The seed typed into the seed box, and the one typed over the map.
    seed_input: String,
    map_seed: String,
    message: String,
    run: Option<Run>,
    map: Option<MapView>,
    /// False while the map panel slides shut.
    map_open: bool,
    /// Set by the Export button of the seed list, until the window opens the dialog.
    export: bool,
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

const ACCENT: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
const DANGER: egui::Color32 = egui::Color32::from_rgb(244, 91, 105);
const BACKGROUND: egui::Color32 = egui::Color32::from_rgb(14, 16, 21);
const CARD: egui::Color32 = egui::Color32::from_rgb(25, 28, 36);
const CONTROL: egui::Color32 = egui::Color32::from_rgb(40, 45, 57);

/// The window's look: dark, rounded, one accent colour, short animations.
fn apply_theme(ctx: &egui::Context) {
    use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle};
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(21.0)),
        (TextStyle::Body, FontId::proportional(15.0)),
        (TextStyle::Button, FontId::proportional(15.0)),
        (TextStyle::Monospace, FontId::monospace(14.0)),
        (TextStyle::Small, FontId::proportional(12.0)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.animation_time = 0.2;

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = BACKGROUND;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(9, 10, 13);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.3);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    let text = Color32::from_rgb(214, 219, 230);
    for (widget, fill, outline) in [
        (&mut v.widgets.noninteractive, CARD, Color32::from_rgb(38, 42, 53)),
        (&mut v.widgets.inactive, CONTROL, Color32::from_rgb(64, 71, 88)),
        (
            &mut v.widgets.hovered,
            Color32::from_rgb(52, 59, 75),
            ACCENT.gamma_multiply(0.7),
        ),
        (&mut v.widgets.active, Color32::from_rgb(62, 70, 89), ACCENT),
        (&mut v.widgets.open, CONTROL, ACCENT.gamma_multiply(0.7)),
    ] {
        widget.corner_radius = CornerRadius::same(8);
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0_f32, outline);
        widget.fg_stroke = Stroke::new(1.0_f32, text);
        widget.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(170, 177, 192);
    // Text is read, not selected; seeds have Copy buttons.
    style.interaction.selectable_labels = false;
    // Always dark: without this the window follows the system and turns white on a light desktop.
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| *s = style.clone());
}

fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 8))
}

/// A sliding on/off switch.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let enabled = ui.is_enabled();
        let track = if enabled {
            CONTROL.lerp_to_gamma(ACCENT, how_on)
        } else {
            CONTROL.gamma_multiply(0.5)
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
            .circle_filled(egui::pos2(x, rect.center().y), radius - 3.0 + grow, knob);
    }
    response
}

/// A cell of a drop-down list: filled on hover, in the accent colour when chosen.
fn menu_item(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let height = ui.fonts(|fonts| fonts.row_height(&font)) + 10.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hover = ui.ctx().animate_bool_responsive(response.id, response.hovered());
        let fill = if selected {
            ACCENT.gamma_multiply(0.22)
        } else {
            CARD.lerp_to_gamma(CONTROL, hover)
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let color = if selected { ACCENT } else { ui.visuals().text_color() };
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

/// A large rounded button in a solid colour.
fn primary_button(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).strong().color(BACKGROUND))
            .fill(color)
            .corner_radius(18)
            .min_size(egui::vec2(150.0, 36.0)),
    )
}

/// One figure of the running search, with its caption.
fn stat(ui: &mut egui::Ui, caption: &str, value: String) {
    card().show(ui, |ui| {
        ui.vertical(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(egui::RichText::new(caption).small().weak());
            ui.label(egui::RichText::new(value).strong().size(17.0));
        });
    });
}

fn number(ui: &mut egui::Ui, label: &str, value: &mut i32, range: std::ops::RangeInclusive<i32>) {
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(value).range(range).clamp_existing_to_range(false));
        ui.label(label);
    });
}

fn bit(ui: &mut egui::Ui, mask: &mut i32, bit: i32, label: &str) {
    let mut on = (*mask >> bit) & 1 != 0;
    if ui.checkbox(&mut on, label).changed() {
        *mask = (*mask & !(1 << bit)) | ((on as i32) << bit);
    }
}

fn flags(ui: &mut egui::Ui, title: &str, mask: &mut i32, items: &[(i32, &str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(title);
        for &(b, label) in items {
            bit(ui, mask, b, label);
        }
    });
}

fn quadrants(ui: &mut egui::Ui, mask: &mut i32) {
    flags(
        ui,
        "Quadrants:",
        mask,
        &[(0, "-X -Z"), (2, "+X -Z"), (1, "-X +Z"), (3, "+X +Z")],
    );
}

fn loot(ui: &mut egui::Ui, items: &mut [(&str, &mut i32, i32)]) {
    ui.label("Minimum loot:");
    // Each filter's grid needs its own id, or they overwrite each other's column widths.
    let id = ui.id().with(("loot", items.first().map(|item| &*item.1 as *const i32)));
    egui::Grid::new(id).num_columns(3).show(ui, |ui| {
        for (i, (label, value, max)) in items.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(*value).range(0..=*max));
                ui.label(*label);
            });
            if i % 3 == 2 {
                ui.end_row();
            }
        }
    });
}

/// A filter's checkbox; its settings are shown below it while it is switched on.
/// The first minor version that has the structure a filter looks for.
fn first_version(title: &str) -> i64 {
    match title {
        "Bastion" | "Ruined portal" => 16,
        "Buried treasure" | "Shipwreck" | "Magma ravine" => 13,
        "Zero cycle tower" => 9,
        _ => FIRST_VERSION,
    }
}

/// A filter's checkbox and, when it is on, its settings. Filters the version cannot have are switched off.
fn section(
    ui: &mut egui::Ui,
    version: i64,
    title: &str,
    hint: &str,
    enabled: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let first = first_version(title);
    if version < first {
        *enabled = false;
        card()
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(false, |ui| {
                    ui.horizontal(|ui| {
                        toggle(ui, &mut false);
                        ui.label(title);
                    });
                });
            })
            .response
            .on_hover_text(format!("Needs Minecraft 1.{first} or later."));
        return;
    }
    let how_open = ui.ctx().animate_bool(ui.id().with(title), *enabled);
    let outline = egui::Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.6 * how_open));
    card().stroke(outline).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            toggle(ui, enabled).on_hover_text(hint);
            let name = ui.add(egui::Label::new(egui::RichText::new(title).strong()).sense(egui::Sense::click()));
            if name.on_hover_text(hint).clicked() {
                *enabled = !*enabled;
            }
        });
        // The settings fade in and out with the switch.
        if how_open > 0.0 {
            ui.scope(|ui| {
                ui.set_opacity(how_open);
                ui.add_enabled_ui(*enabled, body);
            });
        }
    });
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
        self.run = Some(Run {
            shared: shared.clone(),
            started: Instant::now(),
            elapsed: None,
            filter: filter.clone(),
            code,
            hashed: Cell::default(),
            text: RefCell::default(),
        });

        let ctx = ctx.clone();
        let rng_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        std::thread::spawn(move || {
            search::run_with(&filter, threads, rng_seed, &shared.control, |seed, info| {
                let mut results = shared.results.lock().unwrap();
                if results.len() < MAX_RESULTS {
                    results.push(Found {
                        seed,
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
            seeds: run
                .shared
                .results
                .lock()
                .unwrap()
                .iter()
                .map(|found| SavedSeed {
                    seed: found.seed,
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
            let mut text = String::from("seed,details\n");
            for found in results.iter() {
                text += &format!("{},\"{}\"\n", found.seed, found.details.replace('"', "\"\""));
            }
            text
        } else {
            results.iter().map(|found| format!("{}\n", found.seed)).collect()
        }
    }

    fn filters_ui(&mut self, ui: &mut egui::Ui, threads: &mut usize) {
        let v = self.version;
        let f = &mut self.filter;

        ui.horizontal(|ui| {
            ui.label("Minecraft version");
            // Not a ComboBox: the bar of its list lies over the entries.
            let button =
                ui.add(egui::Button::new(format!("{}   \u{23F7}", version_name(v))).min_size(egui::vec2(96.0, 0.0)));
            let popup = ui.make_persistent_id("minecraft_version");
            if button.clicked() {
                ui.memory_mut(|memory| memory.toggle_popup(popup));
            }
            let close = egui::PopupCloseBehavior::CloseOnClickOutside;
            egui::popup_below_widget(ui, popup, &button, close, |ui| {
                ui.set_min_width(150.0);
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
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
                            ui.memory_mut(|memory| memory.close_popup());
                        }
                    }
                });
            });
        });
        if v == 21 {
            ui.small(
                "1.21 uses the rules of 1.21.2 to 1.21.4. Later releases changed chest loot: pick 1.21.11 for them.",
            );
        }
        if v == 22 {
            ui.small("The world of 1.21.4 with the chest loot of 1.21.11. 26.x is not modelled yet.");
        }
        ui.horizontal(|ui| {
            ui.label("Seeds to find");
            let mut seeds = f.seed_requirement.min(1_000_000) as u32;
            ui.add_enabled(!self.unlimited, egui::DragValue::new(&mut seeds).range(1..=1_000_000));
            f.seed_requirement = seeds as u64;
            toggle(ui, &mut self.unlimited);
            let label = egui::Label::new("until stopped").sense(egui::Sense::click());
            if ui.add(label).clicked() {
                self.unlimited = !self.unlimited;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Threads");
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            ui.add(egui::Slider::new(threads, 1..=cores));
        });
        ui.separator();

        let dist = 0..=64;
        ui.heading("Overworld");
        section(
            ui,
            v,
            "Buried treasure",
            "One or more buried treasures near the origin. 1.13+",
            &mut f.buried_treasure,
            |ui| {
                number(ui, "chunks: treasures must be within", &mut f.bt_range, 0..=16);
                number(ui, "chunks: no extra treasures within", &mut f.bt_exclude_range, 0..=16);
                ui.horizontal(|ui| {
                    ui.label("Count from");
                    ui.add(egui::DragValue::new(&mut f.bt_minimum).range(1..=8));
                    ui.label("to");
                    ui.add(egui::DragValue::new(&mut f.bt_maximum).range(1..=8));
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
                number(ui, "chunks from the origin at most", &mut f.ship_range, dist.clone());
                flags(
                    ui,
                    "Types:",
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
                number(ui, "chunks from the origin at most", &mut f.rp_range, dist.clone());
                ui.checkbox(&mut f.lava_portal, "Portal with lava");
                let l = &mut f.rp_loot;
                loot(
                    ui,
                    &mut [
                        ("iron", &mut l.iron, 16),
                        ("gold", &mut l.gold, 64),
                        ("obsidian", &mut l.obby, 16),
                        ("looting level", &mut l.looting, 3),
                    ],
                );
                let mut light = l.light != 0;
                ui.checkbox(&mut light, "Fire source (fire charge, flint and steel, or flint)");
                l.light = light as i32;
            },
        );
        section(ui, v, "Village", "A village near the origin.", &mut f.village, |ui| {
            number(ui, "chunks from the origin at most", &mut f.village_range, dist.clone());
            flags(
                ui,
                "Biomes:",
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
                number(ui, "chunks from the origin at most", &mut f.dt_range, dist.clone());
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
                number(ui, "chunks from the origin at most", &mut f.jt_range, dist.clone());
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
                number(ui, "chunks from the origin at most", &mut f.lava_range, dist.clone());
                number(ui, "pools at least", &mut f.pool_minimum, 1..=10);
            },
        );
        section(
            ui,
            v,
            "Magma ravine",
            "A wide ocean ravine with magma near the origin. 1.13+, about 95% accurate.",
            &mut f.magma_ravine,
            |ui| {
                number(ui, "chunks from the origin at most", &mut f.ravine_range, dist.clone());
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
                number(ui, "blocks from the origin at most", &mut f.sp_range, 0..=2000);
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
                number(ui, "blocks away at most", &mut f.sh_range_from_ref, 0..=30000);
                ui.checkbox(&mut f.check_sh_ocean, "In a deep ocean");
            },
        );

        ui.separator();
        ui.heading("Nether");
        section(
            ui,
            v,
            "Bastion",
            "A bastion near the origin. 1.16+",
            &mut f.bastion,
            |ui| {
                number(ui, "chunks from the origin at most", &mut f.bast_range, dist.clone());
                flags(
                    ui,
                    "Types:",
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
                number(ui, "chunks from the origin at most", &mut f.fort_range, dist.clone());
                ui.checkbox(&mut f.double_spawner, "Two blaze spawners next to each other");
                quadrants(ui, &mut f.fort_quadrants);
            },
        );

        ui.separator();
        ui.heading("End");
        section(
            ui,
            v,
            "End cage",
            "Limits the height of the obsidian cage at the End spawn.",
            &mut f.end_cage,
            |ui| {
                number(ui, "blocks high at most (0 = no cage)", &mut f.cage_limit, 0..=64);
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
                    "Dragon direction:",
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
                flags(ui, "Towers:", &mut f.zero_towers, &items);
            },
        );
    }

    fn results_ui(&mut self, ui: &mut egui::Ui, threads: usize, collections: &mut Vec<Collection>) {
        let running = self.running();
        let ctx = ui.ctx().clone();

        ui.horizontal_wrapped(|ui| {
            if running {
                if primary_button(ui, "\u{23F9}  Stop", DANGER).clicked() {
                    if let Some(run) = &self.run {
                        run.shared.control.stop.store(true, Ordering::Relaxed);
                    }
                }
                ui.spinner();
            } else if primary_button(ui, "\u{25B6}  Start search", ACCENT).clicked() {
                self.start(&ctx, threads);
            }
            if let Some(run) = &self.run {
                let elapsed = run.elapsed.unwrap_or_else(|| run.started.elapsed()).as_secs_f64();
                let checked = run.shared.control.checked.load(Ordering::Relaxed);
                let found = run.shared.results.lock().unwrap().len();
                stat(ui, "Found", found.to_string());
                stat(ui, "Checked", short_count(checked as f64));
                stat(
                    ui,
                    "Speed",
                    format!("{}/s", short_count(checked as f64 / elapsed.max(0.001))),
                );
                stat(ui, "Time", short_time(elapsed));
            }
        });
        if !self.message.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Filter code");
            if ui.button("Copy").clicked() {
                match self.code() {
                    Ok(code) => {
                        ctx.copy_text(code);
                        self.message.clear();
                    }
                    Err(error) => self.message = error,
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.code_input)
                    .hint_text("paste a code here")
                    .desired_width(220.0),
            );
            if ui
                .add_enabled(
                    !running && !self.code_input.trim().is_empty(),
                    egui::Button::new("Load"),
                )
                .clicked()
            {
                let code = std::mem::take(&mut self.code_input);
                self.message = match self.load_code(&code) {
                    Ok(()) => String::new(),
                    Err(error) => format!("Cannot load this code: {error}."),
                };
            }
        });
        ui.horizontal(|ui| {
            ui.label("Seed");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.seed_input)
                    .hint_text("type or paste your own seed")
                    .desired_width(220.0),
            );
            let entered = edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let seed = parse_seed(&self.seed_input);
            let map = ui
                .add_enabled(seed.is_some(), egui::Button::new("Map"))
                .on_hover_text("Show the biome map of this seed for the chosen Minecraft version")
                .clicked();
            if let (Some(seed), true) = (seed, map || entered) {
                self.inspect(&ctx, seed, None);
            }
            if let Some(seed) = seed.filter(|_| self.seed_input.trim().parse::<i64>().is_err()) {
                ui.weak(format!("= {seed}"));
            }
        });
        ui.separator();

        let Some(run) = &self.run else {
            ui.weak("Choose filters on the left, then start the search. Found seeds appear here.");
            return;
        };
        let mut open_map = None;
        let version = version_number(run.filter.mc_version).unwrap_or(LAST_VERSION);
        let results = run.shared.results.lock().unwrap();
        ui.horizontal(|ui| {
            ui.heading("Seeds");
            if ui
                .add_enabled(!results.is_empty(), egui::Button::new("Copy all"))
                .clicked()
            {
                let all: Vec<String> = results.iter().map(|r| r.seed.to_string()).collect();
                ctx.copy_text(all.join("\n"));
            }
            if ui
                .add_enabled(!results.is_empty(), egui::Button::new("Export"))
                .on_hover_text("Write the seeds to a text or CSV file")
                .clicked()
            {
                self.export = true;
            }
            ui.add_enabled_ui(!results.is_empty(), |ui| {
                ui.menu_button("\u{2605} Keep all", |ui| {
                    if let Some(picked) = pick_collection(ui, collections) {
                        for found in results.iter() {
                            collections[picked].add(Entry {
                                seed: found.seed,
                                version,
                                note: String::new(),
                                details: found.details.clone(),
                            });
                        }
                    }
                })
                .response
                .on_hover_text("Add every seed to a collection");
            });
        });
        let row_height = ui.spacing().interact_size.y + 8.0;
        let shown_seed = self.map.as_ref().filter(|_| self.map_open).map(|m| m.seed);
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show_rows(ui, row_height, results.len(), |ui, rows| {
                for found in &results[rows] {
                    let outline = if shown_seed == Some(found.seed) {
                        ACCENT
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    card()
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .stroke(egui::Stroke::new(1.0_f32, outline))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.button("Copy").on_hover_text("Copy this seed").clicked() {
                                    ctx.copy_text(found.seed.to_string());
                                }
                                if ui.button("Map").on_hover_text("Show the biome map").clicked() {
                                    open_map = Some(MapView::new(&ctx, found.seed, &found.info, &run.filter));
                                }
                                let kept = collections.iter().any(|c| c.seeds.iter().any(|e| e.seed == found.seed));
                                let star = if kept {
                                    egui::RichText::new("\u{2605}").color(ACCENT)
                                } else {
                                    egui::RichText::new("\u{2606}")
                                };
                                ui.menu_button(star, |ui| {
                                    if let Some(picked) = pick_collection(ui, collections) {
                                        collections[picked].add(Entry {
                                            seed: found.seed,
                                            version,
                                            note: String::new(),
                                            details: found.details.clone(),
                                        });
                                    }
                                })
                                .response
                                .on_hover_text("Keep this seed in a collection");
                                ui.label(egui::RichText::new(format!("{:>20}", found.seed)).monospace().strong());
                                ui.label(&found.details);
                            });
                        });
                }
            });
        drop(results);
        if open_map.is_some() {
            self.map = open_map;
            self.map_open = true;
        }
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
            code_input: String::new(),
            seed_input: String::new(),
            map_seed: String::new(),
            message: String::new(),
            run: None,
            map: None,
            map_open: false,
            export: false,
        };
        // A fresh workspace has nothing worth saving.
        tab.saved = Some(tab.fingerprint());
        tab
    }

    /// Shows the map of any seed. A seed of the search keeps the marks of what was found in it;
    /// another one is drawn for the given version, or the version of the form.
    fn inspect(&mut self, ctx: &egui::Context, seed: i64, mc_version: Option<i32>) {
        let version = usize::try_from(self.version).ok();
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
        if let Some(map) = map {
            self.map = Some(map);
            self.map_open = true;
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
            results.first().map(|found| found.seed)
        });
        if let Some(seed) = first.or_else(|| parse_seed(&self.seed_input)) {
            self.inspect(ctx, seed, None);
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
    Select(usize),
    ExportSeeds,
    Collections,
    ToggleMap,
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
        apply_theme(&cc.egui_ctx);
        let mut app = App {
            tabs: Vec::new(),
            active: 0,
            threads: cores,
            collections: Vec::new(),
            collections_open: false,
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
            if let Some(threads) = storage.get_string(THREADS_KEY).and_then(|t| t.parse().ok()) {
                app.threads = usize::clamp(threads, 1, cores.max(1));
            }
            if let Some(collections) = storage.get_string(COLLECTIONS_KEY) {
                app.collections = workspace::collections_from_json(&collections);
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
            Action::ToggleMap => {
                let ctx = self.ctx.clone();
                self.tabs[self.active].toggle_map(&ctx);
            }
            Action::Open => self.ask(Pending::Open, false, "", Kind::Workspace),
            Action::Save => self.save(self.active, false),
            Action::SaveAs => self.save_as(self.active, false),
            Action::Close(index) => self.close(index),
            Action::Select(index) => self.active = index,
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
        use egui::Key;
        let tabs = self.tabs.len();
        ctx.input_mut(|input| {
            // The longer shortcuts first: Ctrl+S would also match Ctrl+Shift+S.
            if input.consume_shortcut(&command_shift(Key::S)) {
                Some(Action::SaveAs)
            } else if input.consume_shortcut(&command(Key::S)) {
                Some(Action::Save)
            } else if input.consume_shortcut(&command(Key::N)) || input.consume_shortcut(&command(Key::T)) {
                Some(Action::New)
            } else if input.consume_shortcut(&command(Key::O)) {
                Some(Action::Open)
            } else if input.consume_shortcut(&command(Key::M)) {
                Some(Action::ToggleMap)
            } else if input.consume_shortcut(&command(Key::W)) {
                Some(Action::Close(self.active))
            } else if input.consume_shortcut(&command_shift(Key::Tab)) {
                Some(Action::Select((self.active + tabs - 1) % tabs))
            } else if input.consume_shortcut(&command(Key::Tab)) {
                Some(Action::Select((self.active + 1) % tabs))
            } else {
                None
            }
        })
    }

    fn title_ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("GoATS").size(24.0).strong().color(ACCENT));
            ui.add_space(8.0);
            ui.menu_button("File", |ui| {
                ui.set_min_width(230.0);
                let has_seeds = self.tabs[self.active]
                    .run
                    .as_ref()
                    .is_some_and(|run| !run.shared.results.lock().unwrap().is_empty());
                let item = |ui: &mut egui::Ui, text: &str, shortcut: Option<egui::KeyboardShortcut>, on: bool| {
                    let mut button = egui::Button::new(text);
                    if let Some(shortcut) = shortcut {
                        button = button.shortcut_text(ctx.format_shortcut(&shortcut));
                    }
                    let clicked = ui.add_enabled(on, button).clicked();
                    if clicked {
                        ui.close_menu();
                    }
                    clicked
                };
                use egui::Key;
                for (text, shortcut, on, then) in [
                    ("New workspace", Some(command(Key::N)), true, Action::New),
                    ("Open workspace\u{2026}", Some(command(Key::O)), true, Action::Open),
                    ("Save", Some(command(Key::S)), true, Action::Save),
                    ("Save as\u{2026}", Some(command_shift(Key::S)), true, Action::SaveAs),
                    ("Export seeds\u{2026}", None, has_seeds, Action::ExportSeeds),
                    ("Show or hide the map", Some(command(Key::M)), true, Action::ToggleMap),
                    (
                        "Close workspace",
                        Some(command(Key::W)),
                        true,
                        Action::Close(self.active),
                    ),
                ] {
                    if then == Action::ExportSeeds || then == Action::Close(self.active) {
                        ui.separator();
                    }
                    if item(ui, text, shortcut, on) {
                        action = Some(then);
                    }
                }
            });
            let kept: usize = self.collections.iter().map(|c| c.seeds.len()).sum();
            let text = if kept == 0 {
                "\u{2605} Collections".to_owned()
            } else {
                format!("\u{2605} Collections ({kept})")
            };
            if ui.selectable_label(self.collections_open, text).clicked() {
                action = Some(Action::Collections);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Fixed sizes, one click each: the buttons move when the text size changes.
                let zoom = ctx.zoom_factor();
                for (name, size) in [("XL", 1.5), ("L", 1.25), ("M", 1.0), ("S", 0.85)] {
                    if ui.selectable_label((zoom - size).abs() < 0.01, name).clicked() {
                        ctx.set_zoom_factor(size);
                    }
                }
                ui.label(egui::RichText::new("Text size").weak());
            });
        });
        action
    }

    /// The workspaces as tabs, like files in an editor.
    fn tabs_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (index, tab) in self.tabs.iter().enumerate() {
                    let active = index == self.active;
                    let fill = if active { BACKGROUND } else { egui::Color32::TRANSPARENT };
                    let stroke = if active { ACCENT } else { egui::Color32::TRANSPARENT };
                    egui::Frame::new()
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0_f32, stroke))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            let mut title = egui::RichText::new(tab.title());
                            if active {
                                title = title.strong();
                            }
                            let label = ui.add(egui::Label::new(title).sense(egui::Sense::click()));
                            let label = match &tab.path {
                                Some(path) => label.on_hover_text(path.display().to_string()),
                                None => label.on_hover_text("Not saved to a file yet"),
                            };
                            if label.clicked() {
                                action = Some(Action::Select(index));
                            }
                            if label.middle_clicked() {
                                action = Some(Action::Close(index));
                            }
                            if tab.running() {
                                ui.add(egui::Spinner::new().size(12.0));
                            }
                            if tab.dirty() {
                                let (dot, response) =
                                    ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot.center(), 3.5, ACCENT);
                                response.on_hover_text("Unsaved changes");
                            }
                            let close = egui::Button::new(egui::RichText::new("\u{00D7}").weak()).frame(false);
                            if ui.add(close).on_hover_text("Close").clicked() {
                                action = Some(Action::Close(index));
                            }
                        });
                }
                if ui.button("+").on_hover_text("New workspace").clicked() {
                    action = Some(Action::New);
                }
            });
        });
        action
    }

    /// Asks what to do with the unsaved changes of the tab being closed.
    fn closing_ui(&mut self, ctx: &egui::Context) {
        let Some(index) = self.closing.and_then(|id| self.tab_index(id)) else {
            self.closing = None;
            return;
        };
        let mut choice = None;
        egui::Modal::new(egui::Id::new("closing")).show(ctx, |ui| {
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
        egui::Window::new("\u{2605} Collections")
            .open(&mut open)
            .default_size([640.0, 420.0])
            .show(ctx, |ui| {
                if self.collections.is_empty() {
                    ui.weak("Keep seeds here with the star next to a found seed, or start an empty collection.");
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
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut collection.name).desired_width(180.0));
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
                        egui::RichText::new("Really delete?").color(DANGER)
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
                let row_height = ui.spacing().interact_size.y + 8.0;
                let rows = collection.seeds.len();
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    .show_rows(ui, row_height, rows, |ui, rows| {
                        for index in rows {
                            let entry = &mut collection.seeds[index];
                            card().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.button("Copy").on_hover_text("Copy this seed").clicked() {
                                        ctx.copy_text(entry.seed.to_string());
                                    }
                                    if ui.button("Map").on_hover_text("Show the biome map").clicked() {
                                        action = Some(CollectionAction::Map(entry.seed, entry.version));
                                    }
                                    if ui
                                        .button("\u{00D7}")
                                        .on_hover_text("Remove from the collection")
                                        .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                    ui.label(egui::RichText::new(format!("{:>20}", entry.seed)).monospace().strong());
                                    ui.weak(version_name(entry.version));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut entry.note)
                                            .hint_text("note")
                                            .desired_width(160.0),
                                    );
                                    ui.label(&entry.details);
                                });
                            });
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
        const NAMES: [&str; 4] = ["1-start", "2-results", "3-map", "4-reopened"];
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
        let asking = self.dialog.is_some() || self.closing.is_some() || self.notice.is_some();
        let mut action = if asking { None } else { self.shortcuts(ctx) };
        let bar = |fill, y| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(16, y))
        };
        egui::TopBottomPanel::top("title")
            .frame(bar(CARD, 10))
            .show(ctx, |ui| action = self.title_ui(ctx, ui).or(action));
        egui::TopBottomPanel::top("tabs")
            .frame(bar(CARD, 4))
            .show(ctx, |ui| action = self.tabs_ui(ui).or(action));
        if std::mem::take(&mut self.tabs[self.active].export) {
            action = Some(Action::ExportSeeds);
        }
        if let Some(action) = action {
            self.act(action);
        }

        let (threads, collections) = (&mut self.threads, &mut self.collections);
        let tab = &mut self.tabs[self.active];
        let running = tab.running();
        let map_room = if tab.map_open { 200.0 } else { 0.0 };
        egui::SidePanel::left("filters")
            .resizable(true)
            .default_width(430.0)
            // Leave room for the search controls and the seed list, and for the map when it is open.
            .max_width((ctx.available_rect().width() - 260.0 - map_room).max(160.0))
            .show(ctx, |ui| {
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| tab.filters_ui(ui, threads));
                    ui.separator();
                    ui.weak(
                        "GoATS by AeroAstroid. Biomes, structures and map colours: Cubiomes by Cubitect \
                         (MIT licence). FSG filter logic after AndyNovo. Window: egui by Emil Ernerfeldt.",
                    );
                });
            });
        // Shown every frame, also before the first map, so that the first opening slides in too.
        let mut open = tab.map_open;
        let mut inspect = None;
        // Leave room for the search controls and the seed list.
        let max_width = (ctx.available_rect().width() - 260.0).max(160.0);
        egui::SidePanel::right("map")
            .resizable(true)
            .default_width(600.0)
            .max_width(max_width)
            .show_animated(ctx, tab.map_open, |ui| {
                let Some(map) = &mut tab.map else { return };
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Map");
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut tab.map_seed)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(190.0),
                        )
                        .on_hover_text("Type another seed and press Enter to see its map");
                    if edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        inspect = parse_seed(&tab.map_seed).map(|seed| (seed, map.mc_version()));
                    } else if !edit.has_focus() {
                        tab.map_seed = map.seed.to_string();
                    }
                    if ui.button("Close").on_hover_text("Hide the map").clicked() {
                        open = false;
                    }
                });
                map.ui(ui);
            });
        tab.map_open = open;
        if let Some((seed, mc_version)) =
            inspect.filter(|(seed, _)| tab.map.as_ref().is_some_and(|map| map.seed != *seed))
        {
            tab.inspect(ctx, seed, Some(mc_version));
        }
        egui::CentralPanel::default().show(ctx, |ui| tab.results_ui(ui, *threads, collections));

        if self.collections_open {
            self.collections_ui(ctx);
        }
        self.closing_ui(ctx);
        let answer = self.dialog.as_ref().map(|dialog| dialog.try_recv());
        match answer {
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => {
                // The window waits behind the dialog.
                egui::Modal::new(egui::Id::new("file_dialog")).show(ctx, |ui| {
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
            egui::Modal::new(egui::Id::new("notice")).show(ctx, |ui| {
                ui.set_width(380.0);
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
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.self_test.is_some() {
            return;
        }
        storage.set_string(SESSION_KEY, self.session());
        storage.set_string(COLLECTIONS_KEY, workspace::collections_to_json(&self.collections));
        storage.set_string(THREADS_KEY, self.threads.to_string());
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
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([700.0, 400.0]),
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
        });
        let mut last = tab.fingerprint();
        for seed in 0..5 {
            shared.results.lock().unwrap().push(Found {
                seed,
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
