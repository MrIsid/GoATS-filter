use super::scan_quadrants;
use crate::cubiomes::{mc, structure, Generator};
use crate::filter::{DtLootRequirements, SeedInfo};
use crate::loot;
use crate::rng::{legacy_feature_rng, pick_weighted, xoroshiro_feature_rng, JavaRng};

/// Finds desert temples within range of the origin.
pub fn desert_temple_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(
        structure::DESERT_PYRAMID,
        mc_version,
        lower48,
        range,
        quadrants,
        |pos| info.desert_temples.push(pos),
    );
    !info.desert_temples.is_empty()
}

/// Keeps the desert temples whose biome lets them generate.
pub fn desert_temple_biome(info: &mut SeedInfo, overworld: &mut Generator) -> bool {
    info.desert_temples
        .retain(|&pos| overworld.viable_structure_pos(structure::DESERT_PYRAMID, pos) != 0)
}

// Rows are [weight, min, max]. Items 0-6 roll a stack size, the rest do not.
const MAIN_POOL: [[i32; 3]; 15] = [
    [5, 1, 3],  // diamond
    [15, 1, 5], // iron
    [15, 2, 7], // gold
    [15, 1, 3], // emerald
    [25, 4, 6], // bone
    [25, 1, 3], // spider eye
    [25, 3, 7], // rotten flesh
    [20, 0, 0], // saddle
    [15, 0, 0], // iron horse armor
    [10, 0, 0], // golden horse armor
    [5, 0, 0],  // diamond horse armor
    [20, 0, 0], // enchanted book
    [20, 0, 0], // golden apple
    [2, 0, 0],  // enchanted golden apple
    [15, 0, 0], // nothing
];
const ENCHANTED_BOOK: usize = 11;
const GOD_APPLE: usize = 13;

const JUNK_POOL: [[i32; 3]; 5] = [
    [10, 1, 8], // bone
    [10, 1, 8], // gunpowder
    [10, 1, 8], // rotten flesh
    [10, 1, 8], // string
    [10, 1, 8], // sand
];

/// The loot table seeds of the temple's four chests.
fn chest_seeds(seed: i64, x: i32, z: i32, mc_version: i32) -> [i64; 4] {
    let salt = if mc_version >= mc::MC_1_16 { 40003 } else { 30002 };
    let mut seeds = [0; 4];

    if mc_version >= mc::MC_1_18 {
        let mut rng = xoroshiro_feature_rng(seed, x, z, salt);
        seeds.iter_mut().for_each(|s| *s = rng.next_long());
    } else {
        let mut rng = legacy_feature_rng(seed, x, z, salt);
        seeds.iter_mut().for_each(|s| *s = rng.next_long());
    }
    seeds
}

/// Keeps the desert temples whose four chests together meet the loot requirements.
pub fn desert_temple_loot(seed: i64, info: &mut SeedInfo, required: &DtLootRequirements, mc_version: i32) -> bool {
    if loot::supported(mc_version) {
        return info.desert_temples.retain(|&pos| {
            let chests = loot::desert_pyramid_chests(seed, pos, mc_version);
            let has = |item| loot::count(&chests, item);
            has("iron_ingot") >= required.iron
                && has("gold_ingot") >= required.gold
                && has("diamond") >= required.diamond
                && has("emerald") >= required.emerald
                && has("gunpowder") >= required.gunpowder
                && has("enchanted_golden_apple") >= required.god_apple
        });
    }

    info.desert_temples.retain(|pos| {
        let (mut iron, mut gold, mut diamond, mut emerald, mut gunpowder, mut god_apples) = (0, 0, 0, 0, 0, 0);

        'chests: for chest_seed in chest_seeds(seed, pos.x, pos.z, mc_version) {
            let mut rng = JavaRng::new(chest_seed);

            for _ in 0..2 + rng.next_int(3) {
                let item = pick_weighted(rng.next_int(232), &MAIN_POOL);
                let count = if item < 7 {
                    let [_, min, max] = MAIN_POOL[item];
                    min + rng.next_int(max - min + 1)
                } else {
                    1
                };

                // Book enchanting is not simulated. The filter only asks for "at least" amounts,
                // so dropping the rest of this chest can undercount but never overcount.
                if item == ENCHANTED_BOOK {
                    continue 'chests;
                }

                match item {
                    GOD_APPLE => god_apples += 1,
                    0 => diamond += count,
                    1 => iron += count,
                    2 => gold += count,
                    3 => emerald += count,
                    _ => {}
                }
            }

            for _ in 0..4 {
                let item = pick_weighted(rng.next_int(50), &JUNK_POOL);
                let [_, min, max] = JUNK_POOL[item];
                let count = min + rng.next_int(max - min + 1);
                if item == 1 {
                    gunpowder += count;
                }
            }
        }

        iron >= required.iron
            && gold >= required.gold
            && diamond >= required.diamond
            && emerald >= required.emerald
            && gunpowder >= required.gunpowder
            && god_apples >= required.god_apple
    })
}
