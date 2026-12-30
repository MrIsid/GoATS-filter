use super::scan_quadrants;
use crate::cubiomes::{fortress_spawners, structure, Generator};
use crate::filter::SeedInfo;

/// Finds fortresses within range of the origin.
pub fn fortress_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(structure::FORTRESS, mc_version, lower48, range, quadrants, |pos| {
        info.fortresses.push(pos)
    });
    !info.fortresses.is_empty()
}

/// Keeps the fortresses that have exactly two blaze spawners within 12 blocks of each other.
pub fn double_spawner(lower48: i64, info: &mut SeedInfo, mc_version: i32) -> bool {
    info.fortresses.retain(|pos| {
        let (count, spawners) = fortress_spawners(mc_version, lower48, pos.x >> 4, pos.z >> 4);
        if count != 2 {
            return false;
        }
        let dist_x = spawners[0].x - spawners[1].x;
        let dist_z = spawners[0].z - spawners[1].z;
        (-12..=12).contains(&dist_x) && (-12..=12).contains(&dist_z)
    })
}

/// Keeps the fortresses the game builds: since 1.18 a fortress only generates where its region has no bastion.
pub fn fortress_biome(seed: i64, info: &mut SeedInfo, nether: &mut Generator) -> bool {
    nether.apply_nether(seed);
    info.fortresses
        .retain(|&pos| nether.viable_structure_pos(structure::FORTRESS, pos) != 0)
}
