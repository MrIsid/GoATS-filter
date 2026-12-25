use super::scan_chunks;
use crate::cubiomes::{biome, is_deep_ocean, Generator, Pos};
use crate::filter::SeedInfo;
use crate::rng::carver_rng;

/// Returns the start of a wide, deep ravine if the chunk carves one.
pub fn ravine_at_chunk(lower48: i64, chunk_x: i32, chunk_z: i32) -> Option<Pos> {
    let mut rng = carver_rng(lower48, chunk_x, chunk_z);

    if rng.next_float() as f64 >= 0.02 {
        return None;
    }

    let x = chunk_x * 16 + rng.next_int(16);
    let y_bound = rng.next_int(40) + 8;
    let y = 20 + rng.next_int(y_bound);
    let z = chunk_z * 16 + rng.next_int(16);

    rng.next_float(); // yaw
    rng.next_float(); // pitch

    let first = rng.next_float();
    let width = 2.0 * (2.0 * first + rng.next_float());

    // These thresholds are empirical: low and wide ravines expose magma on the ocean floor.
    (y < 25 && width > 5.0).then_some(Pos { x, z })
}

/// Sweeps the allowed quadrants chunk by chunk for candidate ravines.
pub fn magma_ravine(lower48: i64, range: i32, quadrants: i32, info: &mut SeedInfo) -> bool {
    scan_chunks(range, quadrants, |chunk_x, chunk_z| {
        if let Some(pos) = ravine_at_chunk(lower48, chunk_x, chunk_z) {
            info.magma_ravines.push(pos);
        }
    });
    !info.magma_ravines.is_empty()
}

/// Keeps the ravines under cold or temperate deep ocean, where magma is exposed.
pub fn ravine_biome(info: &mut SeedInfo, overworld: &Generator) -> bool {
    info.magma_ravines.retain(|pos| {
        let found = overworld.biome_at(1, pos.x, 63, pos.z);
        is_deep_ocean(found) && found != biome::DEEP_LUKEWARM_OCEAN && found != biome::DEEP_WARM_OCEAN
    })
}
