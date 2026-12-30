//! The map of a found seed: biomes drawn tile by tile around a movable view, with structure icons.

use super::theme::theme;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Instant;

use eframe::egui;
use goats::cubiomes::{self, mc, structure, Generator, Pos, Strongholds};
use goats::filter::{Filter, SeedInfo};
use goats::filters::buried_treasure::{bt_loot_table_seed, bt_roll_loot};
use goats::loot::{self, Chest};

use super::icons;
use super::workspace::SavedMap;

/// Cells along each side of a biome tile.
const TILE: i32 = 128;
/// Blocks along each side of an area whose structures are found in one go.
const AREA: i32 = 1024;
/// Blocks per biome cell that Cubiomes can generate, finest first.
const SCALES: [i32; 4] = [4, 16, 64, 256];
/// Blocks per screen point: fully zoomed in and fully zoomed out.
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=256.0;
/// Zoomed out further than this, structures are too many to find and to tell apart.
const STRUCTURES_UP_TO: f32 = 12.0;
const DENSE_UP_TO: f32 = 4.0;
const MAX_TILES: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Spawn,
    Stronghold,
    Village,
    DesertPyramid,
    JunglePyramid,
    SwampHut,
    Igloo,
    OceanRuin,
    Shipwreck,
    Monument,
    Mansion,
    Outpost,
    RuinedPortal,
    AncientCity,
    Treasure,
    TrailRuins,
    TrialChambers,
    Fortress,
    Bastion,
    LavaPool,
    MagmaRavine,
}

impl Kind {
    pub const ALL: &'static [Kind] = &[
        Kind::Spawn,
        Kind::Stronghold,
        Kind::Village,
        Kind::DesertPyramid,
        Kind::JunglePyramid,
        Kind::SwampHut,
        Kind::Igloo,
        Kind::OceanRuin,
        Kind::Shipwreck,
        Kind::Monument,
        Kind::Mansion,
        Kind::Outpost,
        Kind::RuinedPortal,
        Kind::AncientCity,
        Kind::Treasure,
        Kind::TrailRuins,
        Kind::TrialChambers,
        Kind::Fortress,
        Kind::Bastion,
        Kind::LavaPool,
        Kind::MagmaRavine,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Spawn => "Spawn",
            Kind::Stronghold => "Stronghold",
            Kind::Village => "Village",
            Kind::DesertPyramid => "Desert temple",
            Kind::JunglePyramid => "Jungle temple",
            Kind::SwampHut => "Swamp hut",
            Kind::Igloo => "Igloo",
            Kind::OceanRuin => "Ocean ruin",
            Kind::Shipwreck => "Shipwreck",
            Kind::Monument => "Ocean monument",
            Kind::Mansion => "Woodland mansion",
            Kind::Outpost => "Pillager outpost",
            Kind::RuinedPortal => "Ruined portal",
            Kind::AncientCity => "Ancient city",
            Kind::Treasure => "Buried treasure",
            Kind::TrailRuins => "Trail ruins",
            Kind::TrialChambers => "Trial chambers",
            Kind::Fortress => "Fortress",
            Kind::Bastion => "Bastion",
            Kind::LavaPool => "Lava pool",
            Kind::MagmaRavine => "Magma ravine",
        }
    }

    /// The Cubiomes structure types drawn as this kind.
    fn structures(self) -> &'static [i32] {
        match self {
            Kind::Village => &[structure::VILLAGE],
            Kind::DesertPyramid => &[structure::DESERT_PYRAMID],
            Kind::JunglePyramid => &[structure::JUNGLE_PYRAMID],
            Kind::SwampHut => &[structure::SWAMP_HUT],
            Kind::Igloo => &[structure::IGLOO],
            Kind::OceanRuin => &[structure::OCEAN_RUIN],
            Kind::Shipwreck => &[structure::SHIPWRECK],
            Kind::Monument => &[structure::MONUMENT],
            Kind::Mansion => &[structure::MANSION],
            Kind::Outpost => &[structure::OUTPOST],
            Kind::RuinedPortal => &[structure::RUINED_PORTAL, structure::RUINED_PORTAL_N],
            Kind::AncientCity => &[structure::ANCIENT_CITY],
            Kind::Treasure => &[structure::TREASURE],
            Kind::TrailRuins => &[structure::TRAIL_RUINS],
            Kind::TrialChambers => &[structure::TRIAL_CHAMBERS],
            Kind::Fortress => &[structure::FORTRESS],
            Kind::Bastion => &[structure::BASTION],
            Kind::Spawn | Kind::Stronghold | Kind::LavaPool | Kind::MagmaRavine => &[],
        }
    }

    fn of_structure(id: i32) -> Option<Kind> {
        Kind::ALL.iter().copied().find(|kind| kind.structures().contains(&id))
    }

    /// Kinds with so many structures that they are drawn only close up.
    fn dense(self) -> bool {
        matches!(
            self,
            Kind::Treasure | Kind::Shipwreck | Kind::OceanRuin | Kind::RuinedPortal
        )
    }

    /// Whether the map of this version and dimension can show the kind.
    fn exists(self, mc_version: i32, nether: bool) -> bool {
        let dim = if nether {
            cubiomes::DIM_NETHER
        } else {
            cubiomes::DIM_OVERWORLD
        };
        match self {
            Kind::Spawn | Kind::Stronghold => !nether,
            Kind::LavaPool | Kind::MagmaRavine => false,
            _ => self
                .structures()
                .iter()
                .any(|&id| cubiomes::structure_dim(id, mc_version) == Some(dim)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Marker {
    kind: Kind,
    pos: Pos,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Job {
    /// The biome tile whose north-west cell is (x, z) times TILE, with "scale" blocks per cell.
    Biomes { nether: bool, scale: i32, x: i32, z: i32 },
    /// The structures of the area whose north-west block is (x, z) times AREA.
    Structures { nether: bool, x: i32, z: i32 },
}

enum Done {
    Biomes(Job, Vec<i32>),
    Structures(Job, Vec<Marker>),
    Spawn(Pos),
    Stronghold(Pos),
}

#[derive(Default)]
struct Queue {
    /// The most wanted job is last.
    jobs: Mutex<Vec<Job>>,
    wake: Condvar,
    closed: AtomicBool,
}

struct Tile {
    arrived: Instant,
    biomes: Vec<i32>,
    texture: Option<egui::TextureHandle>,
}

pub struct MapView {
    pub seed: i64,
    mc_version: i32,
    /// Whether the map changes with the version of the form, rather than keep the one it was opened for.
    pub follows_version: bool,
    nether: bool,
    /// The block in the middle of the view.
    center: egui::Vec2,
    blocks_per_point: f32,
    /// The centre and zoom the view is moving to after a click on a button.
    flight: Option<(egui::Vec2, f32)>,
    /// Points per second the map still slides after a drag was let go.
    glide: egui::Vec2,
    /// What the filters recorded: overworld, then nether.
    found: [Vec<Marker>; 2],
    spawn: Option<Pos>,
    strongholds: Vec<Pos>,
    tiles: HashMap<Job, Tile>,
    areas: HashMap<Job, Vec<Marker>>,
    /// Jobs asked for and not answered yet.
    requested: HashSet<Job>,
    queue: Arc<Queue>,
    results: mpsc::Receiver<Done>,
    hidden: HashSet<Kind>,
    /// The marker clicked last, whose details are shown under the map.
    selected: Option<Marker>,
    selected_at: Instant,
    /// The chests of a marker of a dimension (nether or not), kept while it stays selected.
    chests: Option<(Marker, bool, Chests)>,
    /// Where the details were drawn in the last frame, over the map.
    details_rect: Option<egui::Rect>,
    /// The coordinates and biome under the pointer, for the status bar.
    pub under_pointer: String,
    icons: Vec<egui::TextureHandle>,
    colors: [[u8; 3]; 256],
}

fn worker(queue: &Queue, results: &mpsc::Sender<Done>, ctx: &egui::Context, mc_version: i32, seed: i64) {
    // One generator per dimension, made when first needed.
    let mut generators: [Option<Generator>; 2] = [None, None];
    loop {
        let job = {
            let mut jobs = queue.jobs.lock().unwrap();
            loop {
                if queue.closed.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(job) = jobs.pop() {
                    break job;
                }
                jobs = queue.wake.wait(jobs).unwrap();
            }
        };
        let nether = match job {
            Job::Biomes { nether, .. } | Job::Structures { nether, .. } => nether,
        };
        let generator = generators[usize::from(nether)].get_or_insert_with(|| {
            let mut generator = Generator::new(mc_version);
            if nether {
                generator.apply_nether(seed);
            } else {
                generator.apply_overworld(seed);
            }
            generator
        });
        let done = match job {
            Job::Biomes { scale, x, z, .. } => {
                let biomes = generator.biomes(scale, x * TILE, z * TILE, TILE as usize, TILE as usize);
                Done::Biomes(job, biomes.unwrap_or_default())
            }
            Job::Structures { x, z, .. } => {
                let types: Vec<i32> = Kind::ALL.iter().flat_map(|kind| kind.structures()).copied().collect();
                let list = generator.structures(x * AREA, z * AREA, (x + 1) * AREA, (z + 1) * AREA, &types);
                let markers = list
                    .iter()
                    .filter_map(|s| {
                        let kind = Kind::of_structure(s.kind)?;
                        Some(Marker {
                            kind,
                            pos: Pos { x: s.x, z: s.z },
                        })
                    })
                    .collect();
                Done::Structures(job, markers)
            }
        };
        if results.send(done).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

impl MapView {
    pub fn new(ctx: &egui::Context, seed: i64, info: &SeedInfo, filter: &Filter) -> Self {
        let mc_version = filter.mc_version;
        let mut found = [Vec::new(), Vec::new()];
        for (dimension, kind, positions) in [
            (0, Kind::Treasure, info.buried_treasures.as_slice()),
            (0, Kind::Shipwreck, info.shipwrecks.as_slice()),
            (0, Kind::RuinedPortal, info.ruined_portal.as_slice()),
            (0, Kind::Village, info.villages.as_slice()),
            (0, Kind::JunglePyramid, info.jungle_temples.as_slice()),
            (0, Kind::DesertPyramid, info.desert_temples.as_slice()),
            (0, Kind::MagmaRavine, info.magma_ravines.as_slice()),
            (0, Kind::LavaPool, info.lava_pools.as_slice()),
            (1, Kind::Bastion, info.bastions.as_slice()),
            (1, Kind::Fortress, info.fortresses.as_slice()),
        ] {
            found[dimension].extend(positions.iter().map(|&pos| Marker { kind, pos }));
        }

        let queue = Arc::new(Queue::default());
        let (sender, results) = mpsc::channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).clamp(1, 4));
        for _ in 0..threads {
            let (queue, sender, ctx) = (queue.clone(), sender.clone(), ctx.clone());
            std::thread::spawn(move || worker(&queue, &sender, &ctx, mc_version, seed));
        }
        // Spawn and strongholds take the longest, so they arrive one by one from their own thread.
        let known_spawn = filter.spawn_point.then_some(info.spawn_point);
        {
            let (queue, ctx) = (queue.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut generator = Generator::new(mc_version);
                generator.apply_overworld(seed);
                let spawn = known_spawn.unwrap_or_else(|| generator.spawn());
                let _ = sender.send(Done::Spawn(spawn));
                ctx.request_repaint();
                let count = if mc_version >= mc::MC_1_9 { 128 } else { 3 };
                let mut strongholds = Strongholds::new(mc_version, seed);
                for _ in 0..count {
                    if queue.closed.load(Ordering::Relaxed) {
                        return;
                    }
                    let Some(pos) = strongholds.next(&generator) else {
                        return;
                    };
                    if sender.send(Done::Stronghold(pos)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }

        let icons = Kind::ALL
            .iter()
            .map(|&kind| ctx.load_texture(kind.name(), icons::image(kind), egui::TextureOptions::NEAREST))
            .collect();
        MapView {
            seed,
            mc_version,
            follows_version: false,
            nether: false,
            center: egui::Vec2::ZERO,
            blocks_per_point: 2.0,
            flight: None,
            glide: egui::Vec2::ZERO,
            found,
            spawn: None,
            strongholds: Vec::new(),
            tiles: HashMap::new(),
            areas: HashMap::new(),
            requested: HashSet::new(),
            queue,
            results,
            hidden: HashSet::new(),
            selected: None,
            selected_at: Instant::now(),
            chests: None,
            details_rect: None,
            under_pointer: String::new(),
            icons,
            colors: cubiomes::biome_colors(),
        }
    }

    /// Where the map looks, for a workspace file.
    pub fn state(&self) -> SavedMap {
        let mut hidden: Vec<String> = self.hidden.iter().map(|kind| kind.name().to_owned()).collect();
        hidden.sort();
        SavedMap {
            seed: self.seed,
            nether: self.nether,
            center: [self.center.x, self.center.y],
            blocks_per_point: self.blocks_per_point,
            hidden,
        }
    }

    pub fn restore(&mut self, saved: &SavedMap) {
        self.nether = saved.nether;
        self.center = egui::vec2(saved.center[0], saved.center[1]);
        if saved.blocks_per_point.is_finite() {
            self.blocks_per_point = saved.blocks_per_point.clamp(*ZOOM.start(), *ZOOM.end());
        }
        self.hidden = Kind::ALL
            .iter()
            .copied()
            .filter(|kind| saved.hidden.iter().any(|name| name == kind.name()))
            .collect();
    }

    /// Whether everything in view has been drawn.
    pub fn ready(&self) -> bool {
        self.requested.is_empty() && !self.tiles.is_empty() && self.spawn.is_some()
    }

    fn icon(&self, kind: Kind) -> &egui::TextureHandle {
        &self.icons[Kind::ALL.iter().position(|&k| k == kind).unwrap_or(0)]
    }

    fn scale(&self) -> i32 {
        SCALES
            .into_iter()
            .find(|&scale| scale as f32 * 2.0 >= self.blocks_per_point)
            .unwrap_or(256)
    }

    /// Takes in what the threads have worked out since the last call.
    pub fn receive(&mut self) {
        while let Ok(done) = self.results.try_recv() {
            match done {
                Done::Biomes(job, biomes) => {
                    self.requested.remove(&job);
                    self.tiles.insert(
                        job,
                        Tile {
                            arrived: Instant::now(),
                            biomes,
                            texture: None,
                        },
                    );
                }
                Done::Structures(job, markers) => {
                    self.requested.remove(&job);
                    self.areas.insert(job, markers);
                }
                Done::Spawn(pos) => {
                    self.spawn = Some(pos);
                    // Start at spawn unless the user has already moved the map.
                    if self.center == egui::Vec2::ZERO {
                        self.center = egui::vec2(pos.x as f32, pos.z as f32);
                    }
                }
                Done::Stronghold(pos) => self.strongholds.push(pos),
            }
        }
    }

    /// Asks the workers for what is in view and missing, the middle of the view first.
    fn request(&mut self, view: egui::Rect) {
        let nether = self.nether;
        let scale = self.scale();
        let mut wanted = Vec::new();
        let range =
            |from: f32, to: f32, size: i32| (from / size as f32).floor() as i32..=(to / size as f32).floor() as i32;
        let tile = scale * TILE;
        for z in range(view.min.y, view.max.y, tile) {
            for x in range(view.min.x, view.max.x, tile) {
                wanted.push(Job::Biomes { nether, scale, x, z });
            }
        }
        if self.blocks_per_point <= STRUCTURES_UP_TO {
            for z in range(view.min.y, view.max.y, AREA) {
                for x in range(view.min.x, view.max.x, AREA) {
                    wanted.push(Job::Structures { nether, x, z });
                }
            }
        }
        wanted.retain(|job| !self.tiles.contains_key(job) && !self.areas.contains_key(job));
        let middle = view.center();
        let distance = |job: &Job| {
            let (x, z, size) = match *job {
                Job::Biomes { scale, x, z, .. } => (x, z, scale * TILE),
                Job::Structures { x, z, .. } => (x, z, AREA),
            };
            let at = egui::pos2((x as f32 + 0.5) * size as f32, (z as f32 + 0.5) * size as f32);
            at.distance_sq(middle)
        };
        wanted.sort_by(|a, b| distance(b).total_cmp(&distance(a)));

        let mut jobs = self.queue.jobs.lock().unwrap();
        // Jobs that scrolled out of view before a worker took them are dropped.
        for job in jobs.drain(..) {
            self.requested.remove(&job);
        }
        for job in wanted {
            if self.requested.insert(job) {
                jobs.push(job);
            }
        }
        drop(jobs);
        self.queue.wake.notify_all();

        if self.tiles.len() > MAX_TILES {
            let keep = view.expand(view.width());
            self.tiles.retain(|job, _| match *job {
                Job::Biomes {
                    nether: n,
                    scale: s,
                    x,
                    z,
                } => {
                    let size = (s * TILE) as f32;
                    let rect =
                        egui::Rect::from_min_size(egui::pos2(x as f32 * size, z as f32 * size), egui::vec2(size, size));
                    n == nether && s == scale && rect.intersects(keep)
                }
                Job::Structures { .. } => false,
            });
        }
    }

    fn biome_at(&self, block: egui::Pos2) -> Option<i32> {
        let scale = self.scale();
        let cell = |v: f32| (v / scale as f32).floor() as i32;
        let (x, z) = (cell(block.x), cell(block.y));
        let job = Job::Biomes {
            nether: self.nether,
            scale,
            x: x.div_euclid(TILE),
            z: z.div_euclid(TILE),
        };
        let index = z.rem_euclid(TILE) * TILE + x.rem_euclid(TILE);
        self.tiles.get(&job)?.biomes.get(index as usize).copied()
    }

    /// The markers to draw: found by the filters (true) first, then everything else in view.
    fn markers(&self, view: egui::Rect) -> Vec<(Marker, bool)> {
        let inside = |pos: Pos| view.contains(egui::pos2(pos.x as f32, pos.z as f32));
        let found = &self.found[usize::from(self.nether)];
        let mut list: Vec<(Marker, bool)> = Vec::new();
        if self.blocks_per_point <= STRUCTURES_UP_TO {
            for (job, markers) in &self.areas {
                if !matches!(job, Job::Structures { nether, .. } if *nether == self.nether) {
                    continue;
                }
                for marker in markers {
                    if marker.kind.dense() && self.blocks_per_point > DENSE_UP_TO {
                        continue;
                    }
                    // The filters' own marker is drawn instead.
                    let near = |a: Pos, b: Pos| (a.x - b.x).abs() < 16 && (a.z - b.z).abs() < 16;
                    if found.iter().any(|f| f.kind == marker.kind && near(f.pos, marker.pos)) {
                        continue;
                    }
                    list.push((*marker, false));
                }
            }
        }
        if !self.nether {
            list.extend(self.strongholds.iter().map(|&pos| {
                (
                    Marker {
                        kind: Kind::Stronghold,
                        pos,
                    },
                    false,
                )
            }));
            list.extend(self.spawn.map(|pos| (Marker { kind: Kind::Spawn, pos }, false)));
        }
        list.extend(found.iter().map(|&marker| (marker, true)));
        list.retain(|(marker, _)| inside(marker.pos) && !self.hidden.contains(&marker.kind));
        list
    }

    /// "narrow" leaves out what then lies over the map.
    fn controls(&mut self, ui: &mut egui::Ui, narrow: bool, lead: impl FnOnce(&mut egui::Ui)) {
        ui.horizontal_wrapped(|ui| {
            lead(ui);
            {
                let before = self.nether;
                let mut choices = |ui: &mut egui::Ui| {
                    ui.selectable_value(&mut self.nether, false, "Overworld").clicked()
                        | ui.selectable_value(&mut self.nether, true, "Nether").clicked()
                };
                if narrow {
                    let name = if before { "Nether" } else { "Overworld" };
                    ui.menu_button(format!("{name} \u{23F7}"), |ui| {
                        if choices(ui) {
                            ui.close_menu();
                        }
                    });
                } else {
                    choices(ui);
                }
                if self.nether != before {
                    // The marker belongs to the map that was left.
                    self.selected = None;
                    (self.flight, self.glide) = (None, egui::Vec2::ZERO);
                    // The same place in the other dimension.
                    self.center = if self.nether {
                        self.center / 8.0
                    } else {
                        self.center * 8.0
                    };
                }
            }
            if narrow {
                return;
            }
            ui.separator();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                self.zoom_by(2.0);
            }
            if ui.button("+").on_hover_text("Zoom in").clicked() {
                self.zoom_by(0.5);
            }
            if ui.button("Spawn").on_hover_text("Go back to the world spawn").clicked() {
                self.fly_to_spawn();
            }
            ui.menu_button("Structures", |ui| self.kinds_ui(ui));
        });
    }

    /// Moves the view to a block of the dimension that is shown.
    pub fn fly_to(&mut self, x: f32, z: f32) {
        self.glide = egui::Vec2::ZERO;
        self.flight = Some((egui::vec2(x, z), self.blocks_per_point.min(2.0)));
    }

    /// For each kind on the part of the map drawn so far, the one closest to spawn and its distance.
    pub fn nearest(&self) -> Vec<(Kind, Pos, f32)> {
        let Some(spawn) = self.spawn else { return Vec::new() };
        let scale = if self.nether { 8.0 } else { 1.0 };
        let mut best: HashMap<Kind, (Pos, f32)> = HashMap::new();
        let areas = self
            .areas
            .iter()
            .filter(|(job, _)| matches!(job, Job::Structures { nether, .. } if *nether == self.nether));
        let strongholds = self.strongholds.iter().filter(|_| !self.nether);
        // Lava pools and ravines are only known from the filters.
        let found = self.found[usize::from(self.nether)].iter().copied();
        let markers = found
            .chain(areas.flat_map(|(_, markers)| markers.iter().copied()))
            .chain(strongholds.map(|&pos| Marker {
                kind: Kind::Stronghold,
                pos,
            }));
        for Marker { kind, pos } in markers {
            let away = (pos.x as f32 - spawn.x as f32 / scale).hypot(pos.z as f32 - spawn.z as f32 / scale);
            if best.get(&kind).is_none_or(|(_, nearest)| away < *nearest) {
                best.insert(kind, (pos, away));
            }
        }
        let order = Kind::ALL.iter();
        order
            .filter_map(|kind| best.get(kind).map(|(pos, away)| (*kind, *pos, *away)))
            .collect()
    }

    /// Shows a structure: moves there and opens its details.
    pub fn show(&mut self, kind: Kind, pos: Pos) {
        self.hidden.remove(&kind);
        self.fly_to(pos.x as f32, pos.z as f32);
        (self.selected, self.selected_at) = (Some(Marker { kind, pos }), Instant::now());
    }

    fn fly_to_spawn(&mut self) {
        let spawn = self.spawn.unwrap_or_default();
        let spawn = egui::vec2(spawn.x as f32, spawn.z as f32);
        self.glide = egui::Vec2::ZERO;
        self.flight = Some((if self.nether { spawn / 8.0 } else { spawn }, 2.0));
    }

    /// The kinds of structures, to show or hide.
    fn kinds_ui(&mut self, ui: &mut egui::Ui) {
        let kinds: Vec<Kind> = Kind::ALL
            .iter()
            .copied()
            .filter(|kind| {
                kind.exists(self.mc_version, self.nether)
                    || self.found[usize::from(self.nether)].iter().any(|f| f.kind == *kind)
            })
            .collect();
        ui.set_width(200.0);
        ui.horizontal(|ui| {
            if ui.button("Show all").clicked() {
                self.hidden.clear();
            }
            if ui.button("Hide all").clicked() {
                self.hidden.extend(Kind::ALL);
            }
        });
        ui.separator();
        for kind in kinds {
            let shown = !self.hidden.contains(&kind);
            if super::shell::check_row(ui, shown, self.icon(kind), kind.name()).clicked() {
                if shown {
                    self.hidden.insert(kind);
                } else {
                    self.hidden.remove(&kind);
                }
            }
        }
    }

    /// The buttons over the right edge of a narrow map.
    fn floating_ui(&mut self, ui: &mut egui::Ui, map: egui::Rect) {
        let place = egui::Rect::from_min_max(egui::pos2(map.right() - 54.0, map.top() + 10.0), map.max);
        // A column, or a row on a map too low for one.
        let (place, layout) = if map.height() < 230.0 {
            let row = egui::Rect::from_min_size(map.min + egui::vec2(0.0, 10.0), egui::vec2(map.width() - 10.0, 44.0));
            (row, egui::Layout::right_to_left(egui::Align::Center))
        } else {
            (place, egui::Layout::top_down(egui::Align::Center))
        };
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(place).layout(layout));
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        ui.spacing_mut().button_padding = egui::Vec2::splat(10.0);
        let framed = |button: egui::Button<'static>| {
            button
                .fill(theme().card)
                .stroke(egui::Stroke::new(1.0_f32, theme().line))
                .min_size(egui::vec2(44.0, 44.0))
        };
        let sign = |text: &str| framed(egui::Button::new(egui::RichText::new(text).size(20.0)));
        let picture = |kind: Kind| {
            let size = egui::vec2(24.0, 24.0);
            let image = egui::Image::from_texture(egui::load::SizedTexture::new(self.icon(kind).id(), size));
            framed(egui::Button::image(image.fit_to_exact_size(size)))
        };
        let (spawn, kinds) = (picture(Kind::Spawn), picture(Kind::Village));
        if ui.add(sign("+")).clicked() {
            self.zoom_by(0.5);
        }
        if ui.add(sign("−")).clicked() {
            self.zoom_by(2.0);
        }
        if ui.add(spawn).on_hover_text("World spawn").clicked() {
            self.fly_to_spawn();
        }
        egui::menu::menu_custom_button(ui, kinds, |ui| {
            let height = ui.ctx().screen_rect().height() * 0.6;
            egui::ScrollArea::vertical()
                .max_height(height)
                .show(ui, |ui| self.kinds_ui(ui));
        });
    }

    fn zoom_by(&mut self, factor: f32) {
        self.glide = egui::Vec2::ZERO;
        let (center, zoom) = self.flight.unwrap_or((self.center, self.blocks_per_point));
        self.flight = Some((center, (zoom * factor).clamp(*ZOOM.start(), *ZOOM.end())));
    }

    /// Moves the view one frame further along its flight or glide.
    fn advance(&mut self, ctx: &egui::Context) {
        let dt = ctx.input(|input| input.stable_dt).min(0.05);
        if let Some((center, zoom)) = self.flight {
            let step = 1.0 - (-14.0 * dt).exp();
            let before = self.center;
            self.center += (center - self.center) * step;
            self.blocks_per_point *= (zoom / self.blocks_per_point).powf(step);
            let near = (center - self.center).length() < 0.5 * zoom && (zoom / self.blocks_per_point).ln().abs() < 0.01;
            // Far from the origin the last steps are too small to change the position.
            let stuck = self.center == before && (zoom / self.blocks_per_point).ln().abs() < 0.01;
            if near || stuck {
                (self.center, self.blocks_per_point) = (center, zoom);
                self.flight = None;
            }
            ctx.request_repaint();
        } else if self.glide != egui::Vec2::ZERO {
            self.center -= self.glide * dt * self.blocks_per_point;
            self.glide *= (-7.0 * dt).exp();
            if self.glide.length() < 15.0 {
                self.glide = egui::Vec2::ZERO;
            }
            ctx.request_repaint();
        }
    }

    pub fn mc_version(&self) -> i32 {
        self.mc_version
    }

    /// The toolbar, which begins with "lead", and the map in the rest of the space.
    pub fn ui(&mut self, ui: &mut egui::Ui, narrow: bool, lead: impl FnOnce(&mut egui::Ui)) {
        self.receive();
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(12, 5))
            .show(ui, |ui| self.controls(ui, narrow, lead));
        ui.spacing_mut().item_spacing.y = 0.0;

        if self.selected.is_some_and(|marker| self.hidden.contains(&marker.kind)) {
            self.selected = None;
        }
        let size = ui.available_size().max(egui::vec2(120.0, 80.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let cursor = if response.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        };
        let response = response.on_hover_cursor(cursor);

        if response.is_pointer_button_down_on() {
            (self.flight, self.glide) = (None, egui::Vec2::ZERO);
        }
        if response.drag_stopped() {
            self.glide = ui.input(|input| input.pointer.velocity());
        }
        self.advance(ui.ctx());
        if response.dragged() {
            self.center -= response.drag_delta() * self.blocks_per_point;
        }
        // A touch has no hover; its tap still has a position.
        let pointer = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .filter(|at| self.details_rect.is_none_or(|details| !details.contains(*at)));
        if let Some(pointer) = pointer {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll * 0.006).exp();
            if factor != 1.0 {
                (self.flight, self.glide) = (None, egui::Vec2::ZERO);
                let before = self.blocks_per_point;
                self.blocks_per_point = (before / factor).clamp(*ZOOM.start(), *ZOOM.end());
                // The block under the pointer stays under it.
                self.center += (pointer - rect.center()) * (before - self.blocks_per_point);
            }
        }
        let bpp = self.blocks_per_point;
        let center = self.center;
        let to_screen = |x: f32, z: f32| rect.center() + (egui::vec2(x, z) - center) / bpp;
        let to_block = |p: egui::Pos2| (center + (p - rect.center()) * bpp).to_pos2();
        let view = egui::Rect::from_min_max(to_block(rect.min), to_block(rect.max));
        self.request(view);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme().background);
        // Coarser tiles first, as a stand-in until the right ones arrive.
        let current = self.scale();
        let nether = self.nether;
        let mut visible: Vec<Job> = self
            .tiles
            .keys()
            .copied()
            .filter(|job| match *job {
                Job::Biomes { nether: n, scale, x, z } => {
                    let size = (scale * TILE) as f32;
                    let area =
                        egui::Rect::from_min_size(egui::pos2(x as f32 * size, z as f32 * size), egui::vec2(size, size));
                    n == nether && area.intersects(view)
                }
                Job::Structures { .. } => false,
            })
            .collect();
        let order = |job: &Job| match *job {
            Job::Biomes { scale, .. } => (scale == current, -scale),
            Job::Structures { .. } => (false, 0),
        };
        visible.sort_by_key(order);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        for job in visible {
            let Job::Biomes { scale, x, z, .. } = job else { continue };
            let colors = &self.colors;
            let Some(tile) = self.tiles.get_mut(&job) else { continue };
            if tile.biomes.is_empty() {
                continue;
            }
            // New tiles fade in over what was there.
            let shown = (tile.arrived.elapsed().as_secs_f32() / 0.18).min(1.0);
            if shown < 1.0 {
                ui.ctx().request_repaint();
            }
            let texture = tile.texture.get_or_insert_with(|| {
                let mut rgb = vec![0u8; tile.biomes.len() * 3];
                for (pixel, &id) in rgb.chunks_exact_mut(3).zip(&tile.biomes) {
                    if let Some(color) = usize::try_from(id).ok().and_then(|id| colors.get(id)) {
                        pixel.copy_from_slice(color);
                    }
                }
                let image = egui::ColorImage::from_rgb([TILE as usize, TILE as usize], &rgb);
                ui.ctx().load_texture("tile", image, egui::TextureOptions::NEAREST)
            });
            let size = (scale * TILE) as f32;
            let min = to_screen(x as f32 * size, z as f32 * size);
            let max = to_screen((x + 1) as f32 * size, (z + 1) as f32 * size);
            painter.image(
                texture.id(),
                egui::Rect::from_min_max(min, max),
                uv,
                egui::Color32::WHITE.gamma_multiply(shown),
            );
        }

        // Icons, larger when zoomed in; the one under the pointer is named.
        let icon_size = if bpp <= DENSE_UP_TO { 32.0 } else { 16.0 };
        let markers = self.markers(view.expand(icon_size * bpp));
        let mut hovered: Option<(f32, Marker)> = None;
        for (marker, found) in &markers {
            let at = to_screen(marker.pos.x as f32, marker.pos.z as f32);
            if *found {
                painter.circle(
                    at,
                    icon_size * 0.72,
                    egui::Color32::from_black_alpha(150),
                    egui::Stroke::new(2.0_f32, theme().accent),
                );
            }
            if self.selected == Some(*marker) {
                let stroke = egui::Stroke::new(2.0_f32, egui::Color32::WHITE);
                painter.circle_stroke(at, icon_size * 0.72 + 3.0, stroke);
            }
            let icon = egui::Rect::from_center_size(at, egui::vec2(icon_size, icon_size));
            painter.image(self.icon(marker.kind).id(), icon, uv, egui::Color32::WHITE);
            if let Some(pointer) = pointer {
                let distance = at.distance(pointer);
                if distance <= icon_size * 0.6 && hovered.is_none_or(|(best, _)| distance <= best) {
                    hovered = Some((distance, *marker));
                }
            }
        }
        if response.clicked() {
            let clicked = hovered.map(|(_, marker)| marker);
            if clicked != self.selected {
                (self.selected, self.selected_at) = (clicked, Instant::now());
            }
        }
        if let Some((_, marker)) = hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let at = to_screen(marker.pos.x as f32, marker.pos.z as f32) + egui::vec2(0.0, -icon_size * 0.5 - 6.0);
            let text = format!("{} ({}, {})", marker.kind.name(), marker.pos.x, marker.pos.z);
            let font = egui::TextStyle::Small.resolve(ui.style());
            let galley = painter.layout_no_wrap(text, font, egui::Color32::WHITE);
            let label = egui::Rect::from_center_size(at - egui::vec2(0.0, galley.size().y * 0.5), galley.size())
                .expand2(egui::vec2(6.0, 3.0));
            let shift = (rect.left() + 4.0 - label.left()).max(0.0) - (label.right() - rect.right() + 4.0).max(0.0);
            let label = label.translate(egui::vec2(shift, (rect.top() + 4.0 - label.top()).max(0.0)));
            painter.rect_filled(label, 6.0, egui::Color32::from_black_alpha(220));
            painter.galley(label.min + egui::vec2(6.0, 3.0), galley, egui::Color32::WHITE);
        }

        // A ruler in the corner.
        let length = [1, 2, 5]
            .iter()
            .flat_map(|step| [10, 100, 1000, 10000].map(|unit| step * unit))
            .filter(|&blocks| blocks as f32 / bpp <= 140.0)
            .max()
            .unwrap_or(10);
        let from = rect.left_bottom() + egui::vec2(12.0, -12.0);
        let to = from + egui::vec2(length as f32 / bpp, 0.0);
        let shadow = egui::Stroke::new(4.0_f32, egui::Color32::from_black_alpha(160));
        painter.line_segment([from, to], shadow);
        painter.line_segment([from, to], egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
        let font = egui::TextStyle::Small.resolve(ui.style());
        let at = from + egui::vec2(0.0, -4.0);
        painter.text(
            at + egui::vec2(1.0, 1.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{length} blocks"),
            font.clone(),
            egui::Color32::BLACK,
        );
        painter.text(
            at,
            egui::Align2::LEFT_BOTTOM,
            format!("{length} blocks"),
            font,
            egui::Color32::WHITE,
        );
        if !self.requested.is_empty() {
            egui::Spinner::new().paint_at(
                ui,
                egui::Rect::from_center_size(rect.right_top() + egui::vec2(-18.0, 18.0), egui::vec2(16.0, 16.0)),
            );
        }

        let mut under = match pointer {
            Some(pointer) => {
                let block = to_block(pointer);
                let name = self
                    .biome_at(block)
                    .and_then(|id| cubiomes::biome_name(self.mc_version, id))
                    .unwrap_or("");
                format!("{}   {}, {}", name.replace('_', " "), block.x.floor(), block.y.floor())
            }
            None => String::new(),
        };
        if bpp > STRUCTURES_UP_TO {
            under += "   Zoom in to see structures";
        }
        if under != self.under_pointer {
            // The status bar was drawn before the map.
            self.under_pointer = under;
            ui.ctx().request_repaint();
        }
        if narrow {
            self.floating_ui(ui, rect);
        }
        self.details(ui, rect, narrow);
    }

    /// What is known about the clicked marker.
    /// Rolls the chests of a structure in the overworld.
    fn chests_of(&self, marker: Marker) -> Chests {
        let calculated = matches!(marker.kind, Kind::Shipwreck | Kind::RuinedPortal | Kind::DesertPyramid);
        if !calculated || self.nether {
            return Chests::None;
        }
        if !loot::supported(self.mc_version) {
            return Chests::OtherVersion;
        }
        let mut overworld = Generator::new(self.mc_version);
        overworld.apply_overworld(self.seed);
        let chests = match marker.kind {
            Kind::Shipwreck => loot::shipwreck_chests(self.seed, marker.pos, self.mc_version, &overworld),
            Kind::DesertPyramid => loot::desert_pyramid_chests(self.seed, marker.pos, self.mc_version),
            _ => loot::ruined_portal_chest(self.seed, marker.pos, self.mc_version, &overworld)
                .into_iter()
                .collect(),
        };
        if chests.is_empty() {
            Chests::Beached
        } else {
            Chests::Found(chests)
        }
    }

    /// A card over the top right corner of the map, or a sheet along the bottom of a narrow one.
    fn details(&mut self, ui: &mut egui::Ui, map: egui::Rect, narrow: bool) {
        let Some(marker) = self.selected else {
            self.details_rect = None;
            return;
        };
        if self
            .chests
            .as_ref()
            .is_none_or(|&(of, nether, _)| (of, nether) != (marker, self.nether))
        {
            self.chests = Some((marker, self.nether, self.chests_of(marker)));
        }
        let (x, z) = (marker.pos.x, marker.pos.z);
        let mut close = false;
        if let Some(rect) = self.details_rect {
            // Clicks beside the buttons of the card must not reach the map.
            ui.interact(rect, ui.id().with("details"), egui::Sense::click_and_drag());
        }
        let shown = (self.selected_at.elapsed().as_secs_f32() / 0.14).min(1.0);
        let width = if narrow {
            map.width()
        } else {
            340.0_f32.min(map.width() - 20.0)
        };
        let space = if narrow {
            // Its height is known from the last frame; before that it waits below the edge.
            let height = self.details_rect.map_or(0.0, |rect| rect.height());
            let top = (map.bottom() - height * egui::emath::easing::cubic_out(shown)).max(map.top());
            egui::Rect::from_min_size(egui::pos2(map.left(), top), egui::vec2(width, map.height()))
        } else {
            egui::Rect::from_min_max(
                egui::pos2(map.right() - 10.0 - width, map.top() + 10.0),
                map.right_bottom() - egui::vec2(10.0, 10.0),
            )
        };
        let ui = &mut ui.new_child(
            egui::UiBuilder::new()
                .max_rect(space)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.set_clip_rect(map);
        if shown < 1.0 {
            if !narrow {
                ui.set_opacity(shown);
            }
            ui.ctx().request_repaint();
        }
        let card = super::shell::floating().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(self.icon(marker.kind)).fit_to_exact_size(egui::vec2(24.0, 24.0)));
                ui.strong(marker.kind.name());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("\u{00D7}").on_hover_text("Close details").clicked();
                    let command = tp_command(self.mc_version, self.nether, x, z);
                    if ui.button("Copy /tp").on_hover_text(&command).clicked() {
                        ui.ctx().copy_text(command);
                    }
                });
            });
            // The rest is text: lines need no room for a finger.
            ui.spacing_mut().interact_size.y = 18.0;
            ui.horizontal_wrapped(|ui| {
                ui.monospace(format!("{x}, {z}"));
                faint(ui, "\u{00B7}");
                faint(ui, format!("Chunk {}, {}", x >> 4, z >> 4));
                faint(ui, "\u{00B7}");
                if self.nether {
                    faint(ui, format!("Overworld {}, {}", x * 8, z * 8));
                } else {
                    faint(ui, format!("Nether {}, {}", x >> 3, z >> 3));
                }
                if let (Some(spawn), false) = (self.spawn, self.nether) {
                    if marker.kind != Kind::Spawn {
                        let distance = ((x - spawn.x) as f64).hypot((z - spawn.z) as f64);
                        faint(ui, "\u{00B7}");
                        faint(ui, format!("{distance:.0} blocks from spawn"));
                    }
                }
            });
            if marker.kind == Kind::Treasure {
                let loot = bt_roll_loot(bt_loot_table_seed(self.seed, marker.pos, self.mc_version));
                ui.horizontal_wrapped(|ui| {
                    ui.label("Chest:");
                    let items = [
                        ("iron", loot.iron),
                        ("gold", loot.gold),
                        ("TNT", loot.tnt),
                        ("emerald", loot.emerald),
                        ("diamond", loot.diamond),
                        ("cooked fish", loot.food),
                    ];
                    for (name, count) in items {
                        if count > 0 {
                            ui.label(egui::RichText::new(format!("{count} {name}")).color(theme().accent));
                        }
                    }
                    faint(ui, "+ heart of the sea")
                        .on_hover_text("Only these items are calculated; the chest also holds other loot.");
                });
            }
            match self.chests.as_ref().map(|(_, _, chests)| chests) {
                Some(Chests::OtherVersion) => {
                    faint(ui, "Chest contents are calculated for Minecraft 1.21 only.");
                }
                Some(Chests::Beached) => {
                    faint(ui, "A ship on a beach: its chests are not calculated.");
                }
                Some(Chests::Found(chests)) => {
                    // A full chest is long: it scrolls rather than push the map out of a small window.
                    let room = (ui.ctx().screen_rect().height() * 0.3)
                        .min(map.height() - 170.0)
                        .max(44.0);
                    egui::ScrollArea::vertical()
                        .id_salt("chests")
                        .max_height(room)
                        .show(ui, |ui| {
                            for chest in chests {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(format!("{}:", chest.name))
                                        .on_hover_text(format!("At {}, {}", chest.pos.x, chest.pos.z));
                                    for stack in &chest.items {
                                        let text = format!("{} {}", stack.count, item_name(stack));
                                        ui.label(egui::RichText::new(text).color(theme().accent));
                                    }
                                });
                            }
                        });
                    ui.horizontal_wrapped(|ui| {
                        if self.mc_version >= mc::MC_1_21_11 {
                            faint(ui, "As in Minecraft 1.21.11.");
                        } else {
                            faint(ui, "As in Minecraft 1.21 to 1.21.4.")
                                .on_hover_text("Later releases changed these loot tables: pick 1.21.11 for them.");
                        }
                        if marker.kind == Kind::RuinedPortal {
                            faint(ui, "Likely contents: a portal buried in a cave can hold others.");
                        }
                    });
                }
                _ => {}
            }
        });
        if self.details_rect.is_none_or(|rect| rect != card.response.rect) {
            self.details_rect = Some(card.response.rect);
            ui.ctx().request_repaint();
        }
        if close {
            self.selected = None;
        }
    }
}

impl Drop for MapView {
    fn drop(&mut self) {
        // Under the lock, so that no worker misses it between its check and its wait.
        let jobs = self.queue.jobs.lock().unwrap();
        self.queue.closed.store(true, Ordering::Relaxed);
        drop(jobs);
        self.queue.wake.notify_all();
    }
}

/// What is known about the chests of a structure.
enum Chests {
    /// A structure without calculated chests.
    None,
    /// The version has other loot tables.
    OtherVersion,
    /// A ship on a beach.
    Beached,
    Found(Vec<Chest>),
}

/// "golden_axe" with ("fortune", 3) as "golden axe (fortune 3)".
fn item_name(stack: &loot::Stack) -> String {
    let name = stack.item.replace('_', " ");
    match stack.enchant {
        Some((enchant, level)) => {
            let enchant = match enchant {
                "vanishing_curse" => "curse of vanishing".to_owned(),
                "binding_curse" => "curse of binding".to_owned(),
                other => other.replace('_', " "),
            };
            // These have one level, which the game does not show.
            let single = [
                "curse",
                "mending",
                "silk touch",
                "aqua affinity",
                "infinity",
                "channeling",
                "multishot",
            ];
            if single.iter().any(|name| enchant.starts_with(name)) {
                format!("{name} ({enchant})")
            } else {
                format!("{name} ({enchant} {level})")
            }
        }
        None => name,
    }
}

/// The command that takes the player to a place on the map.
fn tp_command(mc_version: i32, nether: bool, x: i32, z: i32) -> String {
    // "execute in" came with 1.13; before it a command cannot change dimension.
    if mc_version < cubiomes::mc::MC_1_13 {
        format!("/tp @p {x} ~ {z}")
    } else if nether {
        format!("/execute in minecraft:the_nether run tp @s {x} ~ {z}")
    } else {
        format!("/execute in minecraft:overworld run tp @s {x} ~ {z}")
    }
}

/// Less important text, in a colour that stays readable in every theme.
fn faint(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(egui::RichText::new(text).color(theme().faint))
}
