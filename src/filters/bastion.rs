use super::scan_quadrants;
use crate::cubiomes::{structure, Generator};
use crate::filter::SeedInfo;
use crate::rng::carver_rng;

/// Finds bastions within range of the origin.
pub fn bastion_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(structure::BASTION, mc_version, lower48, range, quadrants, |pos| {
        info.bastions.push(pos)
    });
    !info.bastions.is_empty()
}

/// Keeps the bastions whose type is allowed.
pub fn bastion_type(lower48: i64, info: &mut SeedInfo, allowed_types: i32) -> bool {
    info.bastions.retain(|pos| {
        let kind = carver_rng(lower48, pos.x >> 4, pos.z >> 4).next_int(4);
        allowed_types & (1 << kind) != 0
    })
}

/// Keeps the bastions whose biome lets them generate (no basalt deltas).
pub fn bastion_biome(seed: i64, info: &mut SeedInfo, nether: &mut Generator) -> bool {
    nether.apply_nether(seed);
    info.bastions
        .retain(|&pos| nether.viable_structure_pos(structure::BASTION, pos) != 0)
}
