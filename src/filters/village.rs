use super::scan_quadrants;
use crate::cubiomes::{biome, structure, Generator};
use crate::filter::SeedInfo;

/// Finds villages within range of the origin.
pub fn village_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(structure::VILLAGE, mc_version, lower48, range, quadrants, |pos| {
        info.villages.push(pos)
    });
    !info.villages.is_empty()
}

/// Keeps the villages that can generate in one of the allowed biomes.
pub fn village_biome(info: &mut SeedInfo, village_biomes: i32, overworld: &mut Generator) -> bool {
    info.villages.retain(|&pos| {
        let found = overworld.viable_structure_pos(structure::VILLAGE, pos);
        (found == biome::PLAINS && village_biomes & 0b10000 != 0)
            || (found == biome::DESERT && village_biomes & 0b01000 != 0)
            || (found == biome::SAVANNA && village_biomes & 0b00100 != 0)
            || (found == biome::TAIGA && village_biomes & 0b00010 != 0)
            || (found == biome::SNOWY_TUNDRA && village_biomes & 0b00001 != 0)
    })
}
