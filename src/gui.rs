//! The desktop window: a form for the filters, a start/stop button and the list of found seeds.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use goats::cubiomes::{self, mc, Generator, Pos};
use goats::filter::{version_number, Filter, SeedInfo};
use goats::search::{self, Control};

const CODE_KEY: &str = "filter_code";
const THREADS_KEY: &str = "threads";
const FIRST_VERSION: i64 = 7;
const LAST_VERSION: i64 = 21;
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
}

pub struct App {
    filter: Filter,
    version: i64,
    unlimited: bool,
    threads: usize,
    code_input: String,
    message: String,
    run: Option<Run>,
    map: Option<MapView>,
    /// False while the map panel slides shut.
    map_open: bool,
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

/// Cells along each side of the map.
const MAP_CELLS: usize = 256;

struct Marker {
    name: &'static str,
    color: egui::Color32,
    pos: Pos,
}

/// The biome map of one found seed, with the structures the filters recorded.
struct MapView {
    seed: i64,
    mc_version: i32,
    nether: bool,
    /// Blocks per map cell: 4 or 16.
    scale: i32,
    overworld: Vec<Marker>,
    netherworld: Vec<Marker>,
    biomes: Vec<i32>,
    /// The biomes being generated on another thread, so the window keeps animating meanwhile.
    pending: Option<mpsc::Receiver<Vec<i32>>>,
    texture: Option<egui::TextureHandle>,
}

impl MapView {
    fn new(ctx: &egui::Context, seed: i64, info: &SeedInfo, filter: &Filter) -> Self {
        use egui::Color32 as C;
        let mut overworld = Vec::new();
        let mut netherworld = Vec::new();
        let add = |list: &mut Vec<Marker>, name: &'static str, color: C, positions: &[Pos]| {
            list.extend(positions.iter().map(|&pos| Marker { name, color, pos }));
        };
        let spawn = if filter.spawn_point {
            info.spawn_point
        } else {
            let mut generator = Generator::new(filter.mc_version);
            generator.apply_overworld(seed);
            generator.spawn()
        };
        add(&mut overworld, "Spawn", C::WHITE, &[spawn]);
        add(
            &mut overworld,
            "Treasure",
            C::from_rgb(255, 215, 0),
            info.buried_treasures.as_slice(),
        );
        add(
            &mut overworld,
            "Shipwreck",
            C::from_rgb(160, 100, 50),
            info.shipwrecks.as_slice(),
        );
        add(
            &mut overworld,
            "Portal",
            C::from_rgb(190, 70, 255),
            info.ruined_portal.as_slice(),
        );
        add(
            &mut overworld,
            "Village",
            C::from_rgb(255, 140, 0),
            info.villages.as_slice(),
        );
        add(
            &mut overworld,
            "Jungle temple",
            C::from_rgb(0, 230, 120),
            info.jungle_temples.as_slice(),
        );
        add(
            &mut overworld,
            "Desert temple",
            C::from_rgb(255, 240, 150),
            info.desert_temples.as_slice(),
        );
        add(
            &mut overworld,
            "Magma ravine",
            C::from_rgb(255, 80, 0),
            info.magma_ravines.as_slice(),
        );
        add(
            &mut overworld,
            "Lava pool",
            C::from_rgb(255, 0, 0),
            info.lava_pools.as_slice(),
        );
        add(
            &mut netherworld,
            "Bastion",
            C::from_rgb(40, 40, 40),
            info.bastions.as_slice(),
        );
        add(
            &mut netherworld,
            "Fortress",
            C::from_rgb(200, 0, 60),
            info.fortresses.as_slice(),
        );

        let mut map = MapView {
            seed,
            mc_version: filter.mc_version,
            nether: false,
            scale: 4,
            overworld,
            netherworld,
            biomes: Vec::new(),
            pending: None,
            texture: None,
        };
        map.generate(ctx);
        map
    }

    /// Block coordinate of the map's west and north edges.
    fn origin(&self) -> i32 {
        -(MAP_CELLS as i32 / 2) * self.scale
    }

    fn generate(&mut self, ctx: &egui::Context) {
        let (mc_version, nether, seed, scale) = (self.mc_version, self.nether, self.seed, self.scale);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut generator = Generator::new(mc_version);
            if nether {
                generator.apply_nether(seed);
            } else {
                generator.apply_overworld(seed);
            }
            let corner = -(MAP_CELLS as i32 / 2);
            let biomes = generator.biomes(scale, corner, corner, MAP_CELLS, MAP_CELLS);
            let _ = sender.send(biomes.unwrap_or_default());
            ctx.request_repaint();
        });
        self.biomes.clear();
        self.pending = Some(receiver);
        self.texture = None;
    }

    fn image(&self) -> egui::ColorImage {
        let colors = cubiomes::biome_colors();
        let mut rgb = vec![0u8; MAP_CELLS * MAP_CELLS * 3];
        for (pixel, &id) in rgb.chunks_exact_mut(3).zip(&self.biomes) {
            if let Some(color) = usize::try_from(id).ok().and_then(|id| colors.get(id)) {
                pixel.copy_from_slice(color);
            }
        }
        egui::ColorImage::from_rgb([MAP_CELLS, MAP_CELLS], &rgb)
    }

    fn markers(&self) -> &[Marker] {
        if self.nether {
            &self.netherworld
        } else {
            &self.overworld
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut changed = false;
            if self.mc_version >= mc::MC_1_16_1 {
                changed |= ui.selectable_value(&mut self.nether, false, "Overworld").changed();
                changed |= ui.selectable_value(&mut self.nether, true, "Nether").changed();
                ui.separator();
            }
            for (scale, label) in [(4, "1024 blocks"), (16, "4096 blocks")] {
                changed |= ui.selectable_value(&mut self.scale, scale, label).changed();
            }
            if changed {
                self.generate(ui.ctx());
            }
        });

        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(biomes) => {
                    self.biomes = biomes;
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        }
        if self.biomes.is_empty() {
            ui.weak("Cubiomes cannot draw this map.");
            return;
        }
        let texture = match &self.texture {
            Some(texture) => texture.clone(),
            None => {
                let texture = ui
                    .ctx()
                    .load_texture("map", self.image(), egui::TextureOptions::NEAREST);
                self.texture.insert(texture).clone()
            }
        };

        let side = ui.available_width().min(ui.available_height() - 90.0).max(128.0);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(texture.id(), rect, uv, egui::Color32::WHITE);

        let blocks = (MAP_CELLS as i32 * self.scale) as f32;
        let origin = self.origin() as f32;
        let to_screen =
            |pos: Pos| rect.min + egui::vec2(pos.x as f32 - origin, pos.z as f32 - origin) * (side / blocks);
        // The world origin, as a reference point.
        let center = to_screen(Pos { x: 0, z: 0 });
        let cross = egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(160));
        painter.line_segment([center - egui::vec2(6.0, 0.0), center + egui::vec2(6.0, 0.0)], cross);
        painter.line_segment([center - egui::vec2(0.0, 6.0), center + egui::vec2(0.0, 6.0)], cross);
        for marker in self.markers() {
            let at = to_screen(marker.pos);
            painter.circle(at, 5.0, marker.color, egui::Stroke::new(1.5_f32, egui::Color32::BLACK));
        }

        let mut status = String::new();
        if let Some(pointer) = response.hover_pos() {
            let offset = (pointer - rect.min) * (blocks / side);
            let nearest = self
                .markers()
                .iter()
                .map(|m| (to_screen(m.pos).distance(pointer), m))
                .filter(|(distance, m)| *distance < 8.0 && rect.contains(to_screen(m.pos)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            // Over a marker, describe the structure's own position rather than the pointer's.
            let (x, z) = match nearest {
                Some((_, marker)) => (marker.pos.x, marker.pos.z),
                None => ((origin + offset.x).floor() as i32, (origin + offset.y).floor() as i32),
            };
            let cell = |v: i32| ((v - self.origin()).div_euclid(self.scale)).clamp(0, MAP_CELLS as i32 - 1) as usize;
            let id = self.biomes[cell(z) * MAP_CELLS + cell(x)];
            let biome = cubiomes::biome_name(self.mc_version, id).unwrap_or("unknown");
            status = match nearest {
                Some((_, marker)) => format!("{} at ({x}, {z})   {biome}", marker.name),
                None => format!("x {x}, z {z}   {biome}"),
            };
        }
        ui.monospace(status);

        ui.horizontal_wrapped(|ui| {
            let mut seen: Vec<&str> = Vec::new();
            for marker in self.markers() {
                if seen.contains(&marker.name) {
                    continue;
                }
                seen.push(marker.name);
                let (dot, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                ui.painter().circle(
                    dot.center(),
                    5.0,
                    marker.color,
                    egui::Stroke::new(1.5_f32, egui::Color32::BLACK),
                );
                ui.label(marker.name);
            }
            if self.markers().is_empty() {
                ui.weak("The filters recorded no structures in this dimension.");
            }
        });
    }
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

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        apply_theme(&cc.egui_ctx);
        let mut app = App {
            filter: default_filter(),
            version: LAST_VERSION,
            unlimited: false,
            threads: cores,
            code_input: String::new(),
            message: String::new(),
            run: None,
            map: None,
            map_open: false,
            self_test: None,
        };
        if let Some(storage) = cc.storage {
            if let Some(code) = storage.get_string(CODE_KEY) {
                let _ = app.load_code(&code);
            }
            if let Some(threads) = storage.get_string(THREADS_KEY).and_then(|t| t.parse().ok()) {
                app.threads = usize::clamp(threads, 1, cores.max(1));
            }
        }
        app
    }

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

    fn start(&mut self, ctx: &egui::Context) {
        let filter = match self.code().and_then(|code| Filter::parse(&code)) {
            Ok(filter) => filter,
            Err(error) => {
                self.message = error;
                return;
            }
        };
        self.message.clear();
        let shared = Arc::new(Shared::default());
        self.run = Some(Run {
            shared: shared.clone(),
            started: Instant::now(),
            elapsed: None,
            filter: filter.clone(),
        });

        let (threads, ctx) = (self.threads, ctx.clone());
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
                ctx.request_repaint();
                Ok(())
            });
            shared.finished.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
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
        const NAMES: [&str; 3] = ["1-start", "2-results", "3-map"];
        ctx.request_repaint();
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let running = self.running();
        let found = self
            .run
            .as_ref()
            .map_or(0, |run| run.shared.results.lock().unwrap().len());
        let map_ready = self
            .map
            .as_ref()
            .is_some_and(|map| map.pending.is_none() && !map.biomes.is_empty());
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
                4 => map_ready,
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
        match test.step {
            2 => {
                self.filter = default_filter();
                self.filter.buried_treasure = true;
                self.filter.bt_loot.iron = 25;
                self.filter.seed_requirement = 5;
                self.version = LAST_VERSION;
                self.unlimited = false;
                self.start(ctx);
                if !self.message.is_empty() {
                    return Err(self.message.clone());
                }
            }
            4 => {
                if found != 5 {
                    return Err(format!("the search found {found} seeds instead of 5"));
                }
                let Some(run) = &self.run else {
                    return Err("no search".into());
                };
                let results = run.shared.results.lock().unwrap();
                self.map = Some(MapView::new(ctx, results[0].seed, &results[0].info, &run.filter));
                self.map_open = true;
            }
            _ => self.finish_self_test(ctx, Ok(())),
        }
        Ok(())
    }

    fn filters_ui(&mut self, ui: &mut egui::Ui) {
        let v = self.version;
        let f = &mut self.filter;

        ui.horizontal(|ui| {
            ui.label("Minecraft version");
            egui::ComboBox::from_id_salt("version")
                .selected_text(format!("1.{v}"))
                .show_ui(ui, |ui| {
                    for version in (FIRST_VERSION..=LAST_VERSION).rev() {
                        ui.selectable_value(&mut self.version, version, format!("1.{version}"));
                    }
                });
        });
        if v == 21 {
            ui.small("1.21 uses the rules of 1.21.2 and later. 26.x mostly follows them but is not fully verified.");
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
            ui.add(egui::Slider::new(&mut self.threads, 1..=cores));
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

    fn results_ui(&mut self, ui: &mut egui::Ui) {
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
                self.start(&ctx);
            }
            if let Some(run) = &mut self.run {
                // Read the flag again: a search started by the button above is not finished.
                if run.shared.finished.load(Ordering::Relaxed) && run.elapsed.is_none() {
                    run.elapsed = Some(run.started.elapsed());
                }
                let elapsed = run.elapsed.unwrap_or_else(|| run.started.elapsed()).as_secs_f64();
                let checked = run.shared.control.checked.load(Ordering::Relaxed);
                let found = run.shared.results.lock().unwrap().len();
                stat(ui, "Found", found.to_string());
                stat(ui, "Checked", format!("{:.1} M", checked as f64 / 1e6));
                stat(
                    ui,
                    "Speed",
                    format!("{:.1} M/s", checked as f64 / 1e6 / elapsed.max(0.001)),
                );
                stat(ui, "Time", format!("{elapsed:.1} s"));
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
        ui.separator();

        let Some(run) = &self.run else {
            ui.weak("Choose filters on the left, then start the search. Found seeds appear here.");
            return;
        };
        let mut open_map = None;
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

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.self_test.is_some() {
            if let Err(error) = self.self_test_step(ctx) {
                self.finish_self_test(ctx, Err(error));
            }
        }
        let running = self.running();
        egui::TopBottomPanel::top("title")
            .frame(
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("GoATS").size(24.0).strong().color(ACCENT));
                    ui.label(egui::RichText::new("Minecraft seed finder").weak());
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
            });
        let map_room = if self.map_open { 200.0 } else { 0.0 };
        egui::SidePanel::left("filters")
            .resizable(true)
            .default_width(430.0)
            // Leave room for the search controls and the seed list, and for the map when it is open.
            .max_width((ctx.available_rect().width() - 260.0 - map_room).max(160.0))
            .show(ctx, |ui| {
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| self.filters_ui(ui));
                    ui.separator();
                    ui.weak(
                        "GoATS by AeroAstroid. Biomes, structures and map colours: Cubiomes by Cubitect \
                         (MIT licence). FSG filter logic after AndyNovo. Window: egui by Emil Ernerfeldt.",
                    );
                });
            });
        // Shown every frame, also before the first map, so that the first opening slides in too.
        let mut open = self.map_open;
        // Leave room for the search controls and the seed list.
        let max_width = (ctx.available_rect().width() - 260.0).max(160.0);
        egui::SidePanel::right("map")
            .resizable(true)
            .default_width(460.0)
            .max_width(max_width)
            .show_animated(ctx, self.map_open, |ui| {
                let Some(map) = &mut self.map else { return };
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Map");
                    ui.monospace(map.seed.to_string());
                    if ui.button("Close").clicked() {
                        open = false;
                    }
                });
                map.ui(ui);
            });
        self.map_open = open;
        egui::CentralPanel::default().show(ctx, |ui| self.results_ui(ui));
        if running {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        pointer_cursor(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.self_test.is_some() {
            return;
        }
        if let Ok(code) = self.code() {
            storage.set_string(CODE_KEY, code);
        }
        storage.set_string(THREADS_KEY, self.threads.to_string());
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.shared.control.stop.store(true, Ordering::Relaxed);
        }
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

/// Started by a double click, Windows opens a console window just for this program; close it.
#[cfg(windows)]
fn hide_own_console() {
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut list = [0u32; 2];
    // One process on the console means nobody else, such as a terminal, is using it.
    if unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) } == 1 {
        unsafe { FreeConsole() };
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
    #[cfg(windows)]
    hide_own_console();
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
            app.filter = default_filter();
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
    fn loading_a_code_keeps_defaults_for_unused_filters() {
        let (filter, version) = form_from_code("20 10 1 0 0 0 0 0 0 1 1 1 1 1 25 0 0 0 6 6 15 0 0 0 0 0 0 0").unwrap();
        assert_eq!(version, 20);
        assert!(filter.buried_treasure && !filter.village);
        assert_eq!(filter.bt_loot.iron, 25);
        assert_eq!(filter.village_quadrants, 0b1111);
        assert!(form_from_code("5 1 0").is_err());
    }
}
