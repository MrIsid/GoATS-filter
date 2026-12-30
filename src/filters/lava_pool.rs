use crate::cubiomes::{biome, Generator, Pos};
use crate::filter::{List, SeedInfo};
use crate::rng::{legacy_feature_rng, JavaRng};

/// Rolls a lava lake attempt and returns its position if it is near the surface.
fn surface_lava(mut rng: JavaRng, x: i32, z: i32) -> Option<Pos> {
    if rng.next_int(8) != 0 {
        return None;
    }

    let x = x + rng.next_int(16);
    let z = z + rng.next_int(16);
    let bound = rng.next_int(256 - 8) + 8;
    let y = rng.next_int(bound);

    (y >= 64 && rng.next_int(10) == 0).then_some(Pos { x: x + 8, z: z + 8 })
}

/// Potential lava pool in a desert chunk. Deserts have no water lakes, so lava is feature 0.
pub fn potential_desert_lava(lower48: i64, x: i32, z: i32) -> Option<Pos> {
    surface_lava(legacy_feature_rng(lower48, x, z, 10000), x, z)
}

/// Potential lava pool in a non-desert chunk, where a water lake is rolled first.
pub fn default_lava(lower48: i64, x: i32, z: i32) -> Option<Pos> {
    let mut lake = legacy_feature_rng(lower48, x, z, 10000);
    lake.next_int(4); // chance
    lake.next_int(16); // x offset
    lake.next_int(16); // z offset
    let water_y = lake.next_int(256);

    // A water lake this high could overwrite the lava.
    surface_lava(legacy_feature_rng(lower48, x, z, 10001), x, z).filter(|_| water_y < 61)
}

/// Sweeps the range chunk by chunk for surface lava pools in suitable biomes.
pub fn lava_pool(seed: i64, info: &mut SeedInfo, range: i32, pool_minimum: i32, overworld: &Generator) -> bool {
    let lower48 = seed & crate::rng::MASK48 as i64;

    let mut default_pools: List<Pos, 5> = List::default();
    let mut desert_pools: List<Pos, 5> = List::default();

    for chunk_x in -range..range {
        for chunk_z in -range..range {
            if let Some(pos) = default_lava(lower48, chunk_x << 4, chunk_z << 4) {
                default_pools.push(pos);
            }
            if let Some(pos) = potential_desert_lava(lower48, chunk_x << 4, chunk_z << 4) {
                desert_pools.push(pos);
            }
        }
    }

    info.lava_pools.clear();

    for &pos in default_pools.as_slice() {
        let found = overworld.biome_at(1, pos.x, 63, pos.z);
        if matches!(
            found,
            biome::PLAINS | biome::SAVANNA | biome::SNOWY_TUNDRA | biome::JUNGLE
        ) {
            info.lava_pools.push(pos);
        }
    }

    for &pos in desert_pools.as_slice() {
        if overworld.biome_at(1, pos.x, 63, pos.z) == biome::DESERT {
            info.lava_pools.push(pos);
        }
    }

    info.lava_pools.len() as i32 >= pool_minimum
}
