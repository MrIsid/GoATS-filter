//! The order in which filters run: cheap structure-seed checks first, biome checks last.

use crate::cubiomes::{mc, Generator};
use crate::filter::{Filter, SeedInfo};
use crate::filters::*;
use crate::loot;

/// Biome generators for one worker thread.
pub struct Generators {
    pub overworld: Generator,
    pub nether: Generator,
}

impl Generators {
    pub fn new(mc_version: i32) -> Self {
        Generators {
            overworld: Generator::new(mc_version),
            nether: Generator::new(mc_version),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeResult {
    Pass,
    /// This world seed fails; another one with the same lower 48 bits may pass.
    Fail,
    /// No world seed with these lower 48 bits can pass.
    FailStructureSeed,
}

/// Checks that depend only on the lower 48 bits of the seed.
pub fn structure_filter(lower48: i64, info: &mut SeedInfo, f: &Filter) -> bool {
    let v = f.mc_version;

    if f.bastion {
        if !bastion::bastion_pos(lower48, info, f.bast_range, f.bast_quadrants, v) {
            return false;
        }
        if f.bast_types != 0b1111 && !bastion::bastion_type(lower48, info, f.bast_types) {
            return false;
        }
    }

    if f.fortress {
        if !fortress::fortress_pos(lower48, info, f.fort_range, f.fort_quadrants, v) {
            return false;
        }
        if f.double_spawner && !fortress::double_spawner(lower48, info, v) {
            return false;
        }
    }

    if f.stronghold && f.fsg_stronghold && !stronghold::fsg_stronghold_angle(lower48, info, f.sh_range_from_ref, v) {
        return false;
    }

    if f.village && !village::village_pos(lower48, info, f.village_range, f.village_quadrants, v) {
        return false;
    }

    if f.ruined_portal {
        if !ruined_portal::ruined_portal_pos(lower48, info, f.rp_range, v) {
            return false;
        }
        if f.lava_portal && !ruined_portal::lava_portal(lower48, info) {
            return false;
        }
        if f.check_rp_loot && v < mc::MC_1_18 && !ruined_portal::portal_loot(lower48, info, &f.rp_loot, v) {
            return false;
        }
    }

    if f.buried_treasure {
        if !buried_treasure::buried_treasure(lower48, info, f.bt_minimum, f.bt_exclude_range, f.bt_quadrants) {
            return false;
        }
        // Before 1.18 the loot depends only on the lower 48 bits, so it is checked here for speed.
        if f.check_bt_loot
            && v < mc::MC_1_18
            && !buried_treasure::buried_treasure_loot(lower48, info, f.bt_minimum, &f.bt_loot, v)
        {
            return false;
        }
    }

    if f.shipwreck && !shipwreck::shipwreck_pos(lower48, info, f.ship_range, f.ship_quadrants, v) {
        return false;
    }

    if f.jungle_temple && !jungle_temple::jungle_temple_pos(lower48, info, f.jt_range, f.jt_quadrants, v) {
        return false;
    }

    if f.desert_temple {
        if !desert_temple::desert_temple_pos(lower48, info, f.dt_range, f.dt_quadrants, v) {
            return false;
        }
        if f.check_dt_loot && v < mc::MC_1_18 && !desert_temple::desert_temple_loot(lower48, info, &f.dt_loot, v) {
            return false;
        }
    }

    if f.magma_ravine && !magma_ravine::magma_ravine(lower48, f.ravine_range, f.ravine_quadrants, info) {
        return false;
    }

    if f.end_cage && !end_island::end_cage(lower48, v, f.cage_limit) {
        return false;
    }

    true
}

/// Checks that need the full 64-bit world seed.
pub fn biome_filter(seed: i64, info: &mut SeedInfo, f: &Filter, gens: &mut Generators) -> BiomeResult {
    if !end_tower_filter(seed, f) || !loot_filter(seed, info, f) {
        return BiomeResult::Fail;
    }
    if !nether_filter(seed, info, f, gens) {
        return BiomeResult::FailStructureSeed;
    }
    if !overworld_filter(seed, info, f, gens) {
        return BiomeResult::Fail;
    }
    BiomeResult::Pass
}

/// Checks that depend only on the lower 48 bits but are too slow for `structure_filter`.
/// `biome_filter` covers them too; a search runs them once per structure seed.
pub fn structure_seed_filter(lower48: i64, info: &mut SeedInfo, f: &Filter, gens: &mut Generators) -> bool {
    if !end_tower_filter(lower48, f) {
        return false;
    }
    if f.shipwreck {
        let types = shipwreck::useful_types(f);
        if types != 0b111 && !shipwreck::shipwreck_type(lower48, info, types) {
            return false;
        }
    }
    nether_filter(lower48, info, f, gens)
}

fn nether_filter(seed: i64, info: &mut SeedInfo, f: &Filter, gens: &mut Generators) -> bool {
    if f.bastion && !bastion::bastion_biome(seed, info, &mut gens.nether) {
        return false;
    }
    !f.fortress || f.mc_version < mc::MC_1_18 || fortress::fortress_biome(seed, info, &mut gens.nether)
}

fn end_tower_filter(seed: i64, f: &Filter) -> bool {
    !f.end_towers || zero_cycle_tower::zero_cycle_towers(seed, f.zero_direction, f.zero_towers)
}

/// Whether `loot_filter` has something to check.
pub fn loot_before_biomes(f: &Filter) -> bool {
    f.mc_version >= mc::MC_1_18
        && (f.buried_treasure && f.check_bt_loot
            || f.ruined_portal && f.check_rp_loot && !loot::supported(f.mc_version)
            || f.desert_temple && f.check_dt_loot
            || f.shipwreck && f.check_ship_loot)
}

/// Loot that depends on the full seed but not on biomes (from 1.18 on),
/// so it is checked before the expensive biome generator setup.
pub fn loot_filter(seed: i64, info: &mut SeedInfo, f: &Filter) -> bool {
    let v = f.mc_version;
    if v >= mc::MC_1_18 {
        if f.buried_treasure
            && f.check_bt_loot
            && !buried_treasure::buried_treasure_loot(seed, info, f.bt_minimum, &f.bt_loot, v)
        {
            return false;
        }
        // The 1.21 portal chests depend on the biome and are checked further down.
        let before_1_21 = !loot::supported(v);
        if f.ruined_portal && f.check_rp_loot && before_1_21 && !ruined_portal::portal_loot(seed, info, &f.rp_loot, v) {
            return false;
        }
        if f.desert_temple && f.check_dt_loot && !desert_temple::desert_temple_loot(seed, info, &f.dt_loot, v) {
            return false;
        }
        if f.shipwreck && f.check_ship_loot {
            let found = if before_1_21 {
                shipwreck::shipwreck_loot(seed, info, &f.ship_loot, v)
            } else {
                shipwreck::shipwreck_loot_1_21(seed, info, &f.ship_loot, v)
            };
            if !found {
                return false;
            }
        }
    }
    true
}

/// The checks that need the biomes of the overworld.
pub fn overworld_filter(seed: i64, info: &mut SeedInfo, f: &Filter, gens: &mut Generators) -> bool {
    let v = f.mc_version;
    gens.overworld.apply_overworld(seed);
    let overworld = &mut gens.overworld;

    if f.stronghold {
        let found = if f.fsg_stronghold {
            stronghold::fsg_stronghold_pos(seed, info, f.sh_range_from_ref, f.check_sh_ocean, v, overworld)
        } else {
            stronghold::close_stronghold_pos(seed, f.sh_range_from_ref, f.check_sh_ocean, v, overworld)
        };
        if !found {
            return false;
        }
    }

    if f.village && !village::village_biome(info, f.village_biome_code, overworld) {
        return false;
    }

    if f.ruined_portal {
        if !ruined_portal::portal_biome(info, v, overworld) {
            return false;
        }
        if f.check_rp_loot && v < mc::MC_1_18 && !ruined_portal::portal_loot(seed, info, &f.rp_loot, v) {
            return false;
        }
        if f.check_rp_loot
            && loot::supported(v)
            && !ruined_portal::portal_loot_1_21(seed, info, &f.rp_loot, v, overworld)
        {
            return false;
        }
    }

    if f.buried_treasure {
        if !buried_treasure::bt_biome(info, f.bt_range, f.bt_minimum, f.bt_maximum, overworld) {
            return false;
        }
        if f.check_bt_loot
            && v < mc::MC_1_18
            && !buried_treasure::buried_treasure_loot(seed, info, f.bt_minimum, &f.bt_loot, v)
        {
            return false;
        }
    }

    if f.shipwreck {
        if f.ship_types != 0b111 && !shipwreck::shipwreck_type(seed, info, f.ship_types) {
            return false;
        }
        if f.check_ship_loot && v < mc::MC_1_18 && !shipwreck::shipwreck_loot(seed, info, &f.ship_loot, v) {
            return false;
        }
        if !shipwreck::shipwreck_biome(info, v, overworld) {
            return false;
        }
    }

    if f.jungle_temple && !jungle_temple::jungle_temple_biome(info, overworld) {
        return false;
    }

    if f.desert_temple {
        if !desert_temple::desert_temple_biome(info, overworld) {
            return false;
        }
        if f.check_dt_loot && v < mc::MC_1_18 && !desert_temple::desert_temple_loot(seed, info, &f.dt_loot, v) {
            return false;
        }
    }

    if f.magma_ravine && !magma_ravine::ravine_biome(info, overworld) {
        return false;
    }

    if f.lava_pool && !lava_pool::lava_pool(seed, info, f.lava_range, f.pool_minimum, overworld) {
        return false;
    }

    if f.spawn_point && !spawn::spawn_pos(info, f.sp_range, f.sp_accuracy, overworld) {
        return false;
    }

    true
}
