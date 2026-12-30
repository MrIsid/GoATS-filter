//! Safe wrappers around the Cubiomes C library. Constants are pinned by static asserts in native/shim.c.

use std::os::raw::c_int;
use std::ptr::NonNull;

pub mod mc {
    pub const MC_1_0: i32 = 3;
    pub const MC_1_3: i32 = 6;
    pub const MC_1_9: i32 = 12;
    pub const MC_1_13: i32 = 16;
    pub const MC_1_15: i32 = 18;
    pub const MC_1_16_1: i32 = 19;
    pub const MC_1_16: i32 = 20;
    pub const MC_1_17: i32 = 21;
    pub const MC_1_18: i32 = 22;
    /// 1.19 - 1.19.2
    pub const MC_1_19_2: i32 = 23;
    /// 1.19.3 - 1.19.4
    pub const MC_1_19: i32 = 24;
    pub const MC_1_20: i32 = 25;
    /// 1.21 - 1.21.1
    pub const MC_1_21_1: i32 = 26;
    /// 1.21.2 - 1.21.3
    pub const MC_1_21_3: i32 = 27;
    /// 1.21.4 and later: the newest version Cubiomes knows.
    pub const MC_1_21: i32 = 28;
    /// 1.21.11: the world of 1.21.4 with newer chest loot. Not a Cubiomes version.
    pub const MC_1_21_11: i32 = 29;
}

pub mod structure {
    pub const DESERT_PYRAMID: i32 = 1;
    pub const JUNGLE_PYRAMID: i32 = 2;
    pub const SWAMP_HUT: i32 = 3;
    pub const IGLOO: i32 = 4;
    pub const VILLAGE: i32 = 5;
    pub const OCEAN_RUIN: i32 = 6;
    pub const SHIPWRECK: i32 = 7;
    pub const MONUMENT: i32 = 8;
    pub const MANSION: i32 = 9;
    pub const OUTPOST: i32 = 10;
    pub const RUINED_PORTAL: i32 = 11;
    pub const RUINED_PORTAL_N: i32 = 12;
    pub const ANCIENT_CITY: i32 = 13;
    pub const TREASURE: i32 = 14;
    pub const FORTRESS: i32 = 18;
    pub const BASTION: i32 = 19;
    pub const TRAIL_RUINS: i32 = 23;
    pub const TRIAL_CHAMBERS: i32 = 24;
}

pub mod biome {
    pub const OCEAN: i32 = 0;
    pub const PLAINS: i32 = 1;
    pub const MOUNTAINS: i32 = 3;
    pub const DESERT: i32 = 2;
    pub const TAIGA: i32 = 5;
    pub const SWAMP: i32 = 6;
    pub const SNOWY_TUNDRA: i32 = 12;
    pub const JUNGLE: i32 = 21;
    pub const SAVANNA: i32 = 35;
    pub const MEADOW: i32 = 177;
    pub const CHERRY_GROVE: i32 = 185;
    pub const DEEP_WARM_OCEAN: i32 = 47;
    pub const DEEP_LUKEWARM_OCEAN: i32 = 48;
}

pub const DIM_NETHER: c_int = -1;
pub const DIM_OVERWORLD: c_int = 0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos {
    pub x: i32,
    pub z: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pos3 {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[repr(C)]
struct StrongholdIter {
    pos: Pos,
    nextapprox: Pos,
    index: c_int,
    ringnum: c_int,
    ringmax: c_int,
    ringidx: c_int,
    angle: f64,
    dist: f64,
    rnds: u64,
    mc: c_int,
}

#[repr(C)]
struct RawGenerator {
    _private: [u8; 0],
}

/// The Cubiomes version that generates the world of a version.
fn native(mc_version: i32) -> c_int {
    mc_version.min(mc::MC_1_21)
}

extern "C" {
    fn goats_gen_new(mc: c_int) -> *mut RawGenerator;
    fn goats_gen_free(g: *mut RawGenerator);
    fn goats_fortress_spawners(mc: c_int, seed: u64, chunk_x: c_int, chunk_z: c_int, out: *mut Pos3) -> c_int;
    fn applySeed(g: *mut RawGenerator, dim: c_int, seed: u64);
    fn getBiomeAt(g: *const RawGenerator, scale: c_int, x: c_int, y: c_int, z: c_int) -> c_int;
    fn getStructurePos(structure: c_int, mc: c_int, seed: u64, reg_x: c_int, reg_z: c_int, pos: *mut Pos) -> c_int;
    fn isViableStructurePos(structure: c_int, g: *mut RawGenerator, x: c_int, z: c_int, flags: u32) -> c_int;
    fn initFirstStronghold(sh: *mut StrongholdIter, mc: c_int, s48: u64) -> Pos;
    fn nextStronghold(sh: *mut StrongholdIter, g: *const RawGenerator) -> c_int;
    fn estimateSpawn(g: *const RawGenerator, rng: *mut u64) -> Pos;
    fn getSpawn(g: *const RawGenerator) -> Pos;
    fn getEndSurfaceHeight(mc: c_int, seed: u64, x: c_int, z: c_int) -> c_int;
    fn areSimilar(mc: c_int, id1: c_int, id2: c_int) -> c_int;
    fn isDeepOcean(id: c_int) -> c_int;
    fn isOceanic(id: c_int) -> c_int;
    fn goats_gen_biomes(
        g: *const RawGenerator,
        out: *mut c_int,
        scale: c_int,
        x: c_int,
        z: c_int,
        sx: c_int,
        sz: c_int,
        y: c_int,
    ) -> c_int;
    fn goats_structure_dim(structure: c_int, mc: c_int) -> c_int;
    fn goats_structures(
        g: *mut RawGenerator,
        x0: c_int,
        z0: c_int,
        x1: c_int,
        z1: c_int,
        types: *const c_int,
        ntypes: c_int,
        out: *mut Structure,
        max: c_int,
    ) -> c_int;
    fn goats_portal_variant(mc: c_int, seed: u64, x: c_int, z: c_int, biome: c_int, out: *mut c_int) -> c_int;
    fn initBiomeColors(colors: *mut [u8; 3]);
    fn biome2str(mc: c_int, id: c_int) -> *const std::ffi::c_char;
}

/// A Cubiomes biome generator for one dimension of one Minecraft version.
pub struct Generator {
    raw: NonNull<RawGenerator>,
}

// The generator owns its allocation and has no thread affinity.
unsafe impl Send for Generator {}

impl Generator {
    pub fn new(mc_version: i32) -> Self {
        let raw = unsafe { goats_gen_new(native(mc_version)) };
        Generator {
            raw: NonNull::new(raw).expect("out of memory"),
        }
    }

    pub fn apply_overworld(&mut self, seed: i64) {
        unsafe { applySeed(self.raw.as_ptr(), DIM_OVERWORLD, seed as u64) }
    }

    pub fn apply_nether(&mut self, seed: i64) {
        unsafe { applySeed(self.raw.as_ptr(), DIM_NETHER, seed as u64) }
    }

    pub fn biome_at(&self, scale: i32, x: i32, y: i32, z: i32) -> i32 {
        unsafe { getBiomeAt(self.raw.as_ptr(), scale, x, y, z) }
    }

    /// Returns 0 when the structure cannot generate, otherwise a non-zero value
    /// (the biome id for villages).
    /// Biome ids of a "width" by "height" area at sea level, row by row from the north-west corner
    /// (x, z). Coordinates and sizes are in units of "scale" blocks (4 or 16).
    pub fn biomes(&self, scale: i32, x: i32, z: i32, width: usize, height: usize) -> Option<Vec<i32>> {
        let mut out = vec![0; width * height];
        let failed = unsafe {
            goats_gen_biomes(
                self.raw.as_ptr(),
                out.as_mut_ptr(),
                scale,
                x,
                z,
                width as c_int,
                height as c_int,
                15,
            )
        };
        (failed == 0).then_some(out)
    }

    /// The structures of the given types that generate in the block rectangle from (x0, z0) up to,
    /// not including, (x1, z1), in the dimension the generator was seeded for.
    pub fn structures(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, types: &[i32]) -> Vec<Structure> {
        let mut out = vec![Structure::default(); 4096];
        let count = unsafe {
            goats_structures(
                self.raw.as_ptr(),
                x0,
                z0,
                x1,
                z1,
                types.as_ptr(),
                types.len() as c_int,
                out.as_mut_ptr(),
                out.len() as c_int,
            )
        };
        out.truncate(count as usize);
        out
    }

    pub fn viable_structure_pos(&mut self, structure: i32, pos: Pos) -> i32 {
        unsafe { isViableStructurePos(structure, self.raw.as_ptr(), pos.x, pos.z, 0) }
    }

    pub fn spawn(&self) -> Pos {
        unsafe { getSpawn(self.raw.as_ptr()) }
    }

    pub fn estimate_spawn(&self) -> Pos {
        unsafe { estimateSpawn(self.raw.as_ptr(), std::ptr::null_mut()) }
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        unsafe { goats_gen_free(self.raw.as_ptr()) }
    }
}

/// A structure's type and block position.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Structure {
    pub kind: i32,
    pub x: i32,
    pub z: i32,
}

/// The dimension a structure type generates in, or None when the version does not have it.
pub fn structure_dim(structure: i32, mc_version: i32) -> Option<i32> {
    let dim = unsafe { goats_structure_dim(structure, native(mc_version)) };
    (dim != 99).then_some(dim)
}

pub fn structure_pos(structure: i32, mc_version: i32, seed: i64, reg_x: i32, reg_z: i32) -> Option<Pos> {
    let mut pos = Pos::default();
    let found = unsafe { getStructurePos(structure, native(mc_version), seed as u64, reg_x, reg_z, &mut pos) };
    (found != 0).then_some(pos)
}

/// Iterates stronghold positions in generation order.
pub struct Strongholds {
    iter: StrongholdIter,
    /// Approximate position of the first stronghold; needs only the lower 48 bits.
    pub first_approx: Pos,
}

impl Strongholds {
    pub fn new(mc_version: i32, seed: i64) -> Self {
        let mut iter = std::mem::MaybeUninit::<StrongholdIter>::zeroed();
        let first_approx = unsafe { initFirstStronghold(iter.as_mut_ptr(), native(mc_version), seed as u64) };
        Strongholds {
            iter: unsafe { iter.assume_init() },
            first_approx,
        }
    }

    /// Accurate position of the next stronghold, or None when Cubiomes reports none left.
    pub fn next(&mut self, generator: &Generator) -> Option<Pos> {
        let left = unsafe { nextStronghold(&mut self.iter, generator.raw.as_ptr()) };
        (left > 0).then_some(self.iter.pos)
    }
}

/// Number of blaze spawners in the fortress and the positions of the first two.
pub fn fortress_spawners(mc_version: i32, seed: i64, chunk_x: i32, chunk_z: i32) -> (i32, [Pos3; 2]) {
    let mut out = [Pos3::default(); 2];
    let count = unsafe { goats_fortress_spawners(native(mc_version), seed as u64, chunk_x, chunk_z, out.as_mut_ptr()) };
    (count, out)
}

pub fn surface_height_end(mc_version: i32, seed: i64, x: i32, z: i32) -> i32 {
    unsafe { getEndSurfaceHeight(native(mc_version), seed as u64, x, z) }
}

pub fn are_similar(mc_version: i32, id1: i32, id2: i32) -> bool {
    unsafe { areSimilar(native(mc_version), id1, id2) != 0 }
}

pub fn is_deep_ocean(id: i32) -> bool {
    unsafe { isDeepOcean(id) != 0 }
}

pub fn is_oceanic(id: i32) -> bool {
    unsafe { isOceanic(id) != 0 }
}

/// The colour Cubiomes draws each biome id in.
pub fn biome_colors() -> [[u8; 3]; 256] {
    let mut colors = [[0u8; 3]; 256];
    unsafe { initBiomeColors(colors.as_mut_ptr()) };
    colors
}

/// The game's name for a biome id, such as "deep_ocean".
pub fn biome_name(mc_version: i32, id: i32) -> Option<&'static str> {
    let name = unsafe { biome2str(native(mc_version), id) };
    if name.is_null() {
        return None;
    }
    unsafe { std::ffi::CStr::from_ptr(name) }.to_str().ok()
}

/// The template of a ruined portal in the overworld.
#[derive(Clone, Copy, Debug)]
pub struct PortalVariant {
    /// Biome category of the portal type: plains (standard), desert, jungle, swamp, mountains or ocean.
    pub category: i32,
    pub giant: bool,
    /// Template number, from 1.
    pub template: usize,
    pub rotation: usize,
    /// Cubiomes' mirror flag: set when the game leaves the template unmirrored.
    pub mirror: bool,
}

/// The template of the ruined portal starting at a block position, standing in the given biome.
pub fn portal_variant(mc_version: i32, seed: i64, pos: Pos, biome: i32) -> Option<PortalVariant> {
    let mut out = [0; 5];
    let found = unsafe { goats_portal_variant(native(mc_version), seed as u64, pos.x, pos.z, biome, out.as_mut_ptr()) };
    (found != 0).then(|| PortalVariant {
        category: out[0],
        giant: out[1] != 0,
        template: out[2] as usize,
        rotation: out[3] as usize,
        mirror: out[4] != 0,
    })
}
