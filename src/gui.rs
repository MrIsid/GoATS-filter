//! The desktop window: a form for the filters, a start/stop button and the list of found seeds.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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
    texture: Option<egui::TextureHandle>,
}

impl MapView {
    fn new(seed: i64, info: &SeedInfo, filter: &Filter) -> Self {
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
            texture: None,
        };
        map.generate();
        map
    }

    /// Block coordinate of the map's west and north edges.
    fn origin(&self) -> i32 {
        -(MAP_CELLS as i32 / 2) * self.scale
    }

    fn generate(&mut self) {
        let mut generator = Generator::new(self.mc_version);
        if self.nether {
            generator.apply_nether(self.seed);
        } else {
            generator.apply_overworld(self.seed);
        }
        let corner = -(MAP_CELLS as i32 / 2);
        self.biomes = generator
            .biomes(self.scale, corner, corner, MAP_CELLS, MAP_CELLS)
            .unwrap_or_default();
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
                self.generate();
            }
        });

        if self.biomes.is_empty() {
            ui.weak("Cubiomes cannot draw this map.");
            return;
        }
        let image = self.image();
        let texture = self
            .texture
            .get_or_insert_with(|| ui.ctx().load_texture("map", image, egui::TextureOptions::NEAREST))
            .clone();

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
    ui.horizontal_wrapped(|ui| {
        for (label, value, max) in items.iter_mut() {
            ui.add(egui::DragValue::new(*value).range(0..=*max));
            ui.label(*label);
            ui.add_space(6.0);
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
        ui.add_enabled(false, egui::Checkbox::new(enabled, title))
            .on_disabled_hover_text(format!("Needs Minecraft 1.{first} or later."));
        return;
    }
    ui.checkbox(enabled, egui::RichText::new(title).strong())
        .on_hover_text(hint);
    if *enabled {
        ui.indent(title, body);
        ui.add_space(4.0);
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut app = App {
            filter: default_filter(),
            version: LAST_VERSION,
            unlimited: false,
            threads: cores,
            code_input: String::new(),
            message: String::new(),
            run: None,
            map: None,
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
            ui.checkbox(&mut self.unlimited, "until stopped");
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

        ui.horizontal(|ui| {
            if running {
                if ui.button("Stop").clicked() {
                    if let Some(run) = &self.run {
                        run.shared.control.stop.store(true, Ordering::Relaxed);
                    }
                }
                ui.spinner();
            } else if ui.button(egui::RichText::new("Start search").strong()).clicked() {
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
                ui.label(format!(
                    "{found} found   {:.1} million checked   {:.1} million per second   {elapsed:.1} s",
                    checked as f64 / 1e6,
                    checked as f64 / 1e6 / elapsed.max(0.001),
                ));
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
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show_rows(ui, row_height, results.len(), |ui, rows| {
                for found in &results[rows] {
                    ui.horizontal(|ui| {
                        if ui.small_button("Copy").clicked() {
                            ctx.copy_text(found.seed.to_string());
                        }
                        if ui.small_button("Map").clicked() {
                            open_map = Some(MapView::new(found.seed, &found.info, &run.filter));
                        }
                        ui.monospace(format!("{:>20}", found.seed));
                        ui.label(&found.details);
                    });
                }
            });
        drop(results);
        if open_map.is_some() {
            self.map = open_map;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let running = self.running();
        egui::SidePanel::left("filters")
            .resizable(true)
            .default_width(430.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| self.filters_ui(ui));
                    ui.separator();
                    ui.weak(
                        "GoATS by AeroAstroid. Biomes, structures and map colours: Cubiomes by Cubitect \
                         (MIT licence). FSG filter logic after AndyNovo. Window: egui by Emil Ernerfeldt.",
                    );
                });
            });
        if let Some(map) = &mut self.map {
            let mut open = true;
            egui::SidePanel::right("map")
                .resizable(true)
                .default_width(420.0)
                // Leave room for the search controls and the seed list.
                .max_width((ctx.available_rect().width() - 260.0).max(160.0))
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.heading("Map");
                        ui.monospace(map.seed.to_string());
                        if ui.button("Close").clicked() {
                            open = false;
                        }
                    });
                    map.ui(ui);
                });
            if !open {
                self.map = None;
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| self.results_ui(ui));
        if running {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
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

pub fn run() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([700.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native("GoATS", options, Box::new(|cc| Ok(Box::new(App::new(cc))))).map_err(|e| e.to_string())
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
