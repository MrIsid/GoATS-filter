use super::scan_quadrants;
use crate::cubiomes::{structure, Generator};
use crate::filter::SeedInfo;

/// Finds jungle temples within range of the origin.
pub fn jungle_temple_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(
        structure::JUNGLE_PYRAMID,
        mc_version,
        lower48,
        range,
        quadrants,
        |pos| info.jungle_temples.push(pos),
    );
    !info.jungle_temples.is_empty()
}

/// Keeps the jungle temples whose biome lets them generate.
pub fn jungle_temple_biome(info: &mut SeedInfo, overworld: &mut Generator) -> bool {
    info.jungle_temples
        .retain(|&pos| overworld.viable_structure_pos(structure::JUNGLE_PYRAMID, pos) != 0)
}
