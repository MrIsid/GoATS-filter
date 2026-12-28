use super::scan_quadrants;
use crate::cubiomes::{is_oceanic, mc, structure, Generator, Pos};
use crate::filter::{Filter, SeedInfo, ShipLootRequirements};
use crate::loot;
use crate::rng::{carver_rng, legacy_feature_rng, pick_weighted, xoroshiro_feature_rng, JavaRng};

/// Piece layout of each ship type: 0 = full, 1 = back half only, 2 = front half only.
/// The ten degraded variants behave like their intact counterparts.
pub(crate) const TYPE_PIECES: [i32; 10] = [0, 0, 2, 1, 0, 2, 1, 0, 2, 1];

/// Rotation (0-3) and type (0-9) of the shipwreck starting at this position.
pub fn ship_layout(seed: i64, pos: Pos) -> (usize, usize) {
    let mut rng = carver_rng(seed, pos.x >> 4, pos.z >> 4);
    let rotation = rng.next_int(4);
    let kind = rng.next_int(10);
    (rotation as usize, kind as usize)
}

/// Keeps the shipwrecks whose piece layout is allowed.
pub fn shipwreck_type(seed: i64, info: &mut SeedInfo, allowed_types: i32) -> bool {
    info.shipwrecks.retain(|&pos| {
        let (_, kind) = ship_layout(seed, pos);
        allowed_types & (1 << TYPE_PIECES[kind]) != 0
    })
}

/// Finds shipwrecks within range of the origin.
pub fn shipwreck_pos(lower48: i64, info: &mut SeedInfo, range: i32, quadrants: i32, mc_version: i32) -> bool {
    scan_quadrants(structure::SHIPWRECK, mc_version, lower48, range, quadrants, |pos| {
        info.shipwrecks.push(pos)
    });
    !info.shipwrecks.is_empty()
}

/// Keeps the shipwrecks that generate in an ocean. Beached ships are dropped: the game
/// builds them from a different template list, which the type and loot checks do not model.
pub fn shipwreck_biome(info: &mut SeedInfo, mc_version: i32, overworld: &mut Generator) -> bool {
    info.shipwrecks.retain(|&pos| {
        // Sampled where the game (and Cubiomes) checks the structure's biome.
        let (chunk_x, chunk_z) = (pos.x >> 4, pos.z >> 4);
        let biome = if mc_version <= mc::MC_1_15 {
            overworld.biome_at(1, chunk_x * 16 + 9, 0, chunk_z * 16 + 9)
        } else {
            overworld.biome_at(4, chunk_x * 4 + 2, 319 >> 2, chunk_z * 4 + 2)
        };
        overworld.viable_structure_pos(structure::SHIPWRECK, pos) != 0 && is_oceanic(biome)
    })
}

/// Loot table seed of a shipwreck chest. chunk_x/chunk_z are the block coordinates of the
/// chunk holding the chest; skip is the number of random calls made before the chest.
pub fn ship_loot_table_seed(seed: i64, chunk_x: i32, chunk_z: i32, skip: i32, mc_version: i32) -> i64 {
    let salt = if mc_version >= mc::MC_1_16 { 40006 } else { 30007 };

    if mc_version >= mc::MC_1_18 {
        let mut rng = xoroshiro_feature_rng(seed, chunk_x, chunk_z, salt);
        rng.skip(skip);
        rng.next_long()
    } else {
        let mut rng = legacy_feature_rng(seed, chunk_x, chunk_z, salt);
        rng.skip(skip);
        rng.next_long()
    }
}

// Chunk offset (x, z) of the treasure chest from the ship's start chunk, per type and rotation.
#[rustfmt::skip]
const TREASURE_OFFSET: [[(i32, i32); 4]; 10] = [
    [(0, 1), (-1, 1), (0, 0), (0, 0)],
    [(0, 1), (-1, 0), (0, 0), (0, 1)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no treasure chest
    [(0, 0), (0, 0), (0, 1), (0, 1)],
    [(0, 1), (-1, 0), (0, 0), (0, 1)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no treasure chest
    [(0, 0), (0, 0), (0, 1), (0, 1)],
    [(0, 1), (-1, 1), (0, 0), (0, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no treasure chest
    [(0, 0), (0, 1), (0, 1), (0, 0)],
];

// Same for the food chest.
#[rustfmt::skip]
const FOOD_OFFSET: [[(i32, i32); 4]; 10] = [
    [(0, 0), (0, 0), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no food chest
    [(0, 0), (0, 1), (0, 1), (-1, 0)],
    [(0, 0), (0, 1), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no food chest
    [(0, 0), (0, 0), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 1), (-1, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0)], // no food chest
];

// Random calls to skip before the treasure chest, per type and rotation. The food chest always skips 2.
#[rustfmt::skip]
const TREASURE_SKIP: [[i32; 4]; 10] = [
    [6, 2, 6, 6],
    [4, 2, 4, 4],
    [0, 0, 0, 0],
    [4, 4, 4, 2],
    [4, 2, 4, 2],
    [0, 0, 0, 0],
    [4, 2, 4, 2],
    [6, 2, 6, 6],
    [0, 0, 0, 0],
    [6, 6, 6, 2],
];

// Rows are [weight, min, max]; min 0 means a single item with no count roll.
const FOOD_POOL: [[i32; 3]; 16] = [
    [8, 1, 12], // 0 paper
    [7, 2, 6],  // 1 potato
    [7, 2, 6],  // 2 poisonous potato
    [7, 4, 8],  // 3 carrot
    [7, 8, 21], // 4 wheat
    [10, 0, 0], // 5 suspicious stew
    [6, 2, 8],  // 6 coal
    [5, 5, 24], // 7 rotten flesh
    [2, 1, 3],  // 8 pumpkin
    [2, 1, 3],  // 9 bamboo
    [3, 1, 5],  // 10 gunpowder
    [1, 1, 2],  // 11 TNT
    [3, 0, 0],  // 12 leather helmet
    [3, 0, 0],  // 13 leather chestplate
    [3, 0, 0],  // 14 leather leggings
    [3, 0, 0],  // 15 leather boots
];

// Rows are [number of possible enchants, then the single-level enchant ids, which skip the level roll].
const ARMOR_ENCHANTS: [[i32; 5]; 4] = [
    [11, 5, 7, 9, 10],   // helmet
    [9, 5, 7, 8, -1],    // chestplate
    [9, 5, 7, 8, -1],    // leggings
    [13, 8, 11, 12, -1], // boots
];

const TREASURE_POOL: [[i32; 3]; 5] = [
    [90, 1, 5], // iron ingot
    [10, 1, 5], // gold ingot
    [40, 1, 5], // emerald
    [5, 0, 0],  // diamond
    [5, 0, 0],  // bottle o' enchanting
];

const NUGGET_POOL: [[i32; 3]; 3] = [
    [50, 1, 10], // iron nugget
    [10, 1, 10], // gold nugget
    [20, 1, 10], // lapis
];

/// The allowed ship types that have the chests the required loot comes from.
pub fn useful_types(f: &Filter) -> i32 {
    let (mut types, required) = (f.ship_types, &f.ship_loot);
    if !f.check_ship_loot {
        return types;
    }
    if required
        .iron
        .max(required.gold)
        .max(required.emerald)
        .max(required.diamond)
        > 0
    {
        types &= !(1 << 2); // no treasure chest in a front half
    }
    if required.carrot.max(required.wheat).max(required.tnt) > 0 {
        types &= !(1 << 1); // no supply chest in a back half
    }
    types
}

/// 1.21: keeps the shipwrecks whose chests meet the loot requirements if they stand in an ocean.
/// The biome is not looked at: `shipwreck_biome` drops the beached ones.
pub fn shipwreck_loot_1_21(seed: i64, info: &mut SeedInfo, required: &ShipLootRequirements, mc_version: i32) -> bool {
    let supplies = required.carrot.max(required.wheat).max(required.tnt) > 0;
    let treasure = required
        .iron
        .max(required.gold)
        .max(required.emerald)
        .max(required.diamond)
        > 0;
    let wanted = |table: &str| match table {
        "shipwreck_supply" => supplies,
        "shipwreck_treasure" => treasure,
        _ => false,
    };
    info.shipwrecks.retain(|&pos| {
        let chests = loot::ocean_shipwreck_chests(seed, pos, mc_version, wanted);
        let has = |item| loot::count(&chests, item);
        has("iron_ingot") + has("iron_nugget") / 9 >= required.iron
            && has("gold_ingot") + has("gold_nugget") / 9 >= required.gold
            && has("emerald") >= required.emerald
            && has("diamond") >= required.diamond
            && has("carrot") >= required.carrot
            && has("wheat") >= required.wheat
            && has("tnt") >= required.tnt
    })
}

/// Before 1.21: keeps the shipwrecks whose chests meet the loot requirements.
pub fn shipwreck_loot(seed: i64, info: &mut SeedInfo, required: &ShipLootRequirements, mc_version: i32) -> bool {
    info.shipwrecks.retain(|&pos| {
        let (rotation, kind) = ship_layout(seed, pos);

        let (mut carrot, mut wheat, mut tnt) = (0, 0, 0);
        let (mut iron, mut gold, mut emerald, mut diamond) = (0, 0, 0, 0);

        // Front half: food chest.
        if TYPE_PIECES[kind] != 1 {
            let (x_off, z_off) = FOOD_OFFSET[kind][rotation];
            let lts = ship_loot_table_seed(seed, pos.x + x_off * 16, pos.z + z_off * 16, 2, mc_version);
            let mut rng = JavaRng::new(lts);

            for _ in 0..3 + rng.next_int(8) {
                let item = pick_weighted(rng.next_int(77), &FOOD_POOL);
                let [_, min, max] = FOOD_POOL[item];
                let count = if min != 0 { min + rng.next_int(max - min + 1) } else { 1 };

                if item == 5 {
                    rng.skip(2); // stew effect
                }

                if item >= 12 {
                    let [enchants, single_level @ ..] = ARMOR_ENCHANTS[item - 12];
                    let enchant = rng.next_int(enchants);
                    if !single_level.contains(&enchant) {
                        rng.skip(1); // enchant level
                    }
                }

                match item {
                    3 => carrot += count,
                    4 => wheat += count,
                    11 => tnt += count,
                    _ => {}
                }
            }
        }

        // Back half: treasure chest.
        if TYPE_PIECES[kind] != 2 {
            let (x_off, z_off) = TREASURE_OFFSET[kind][rotation];
            let skip = TREASURE_SKIP[kind][rotation];
            let lts = ship_loot_table_seed(seed, pos.x + x_off * 16, pos.z + z_off * 16, skip, mc_version);
            let mut rng = JavaRng::new(lts);

            for _ in 0..3 + rng.next_int(4) {
                let item = pick_weighted(rng.next_int(150), &TREASURE_POOL);
                let count = if item < 3 {
                    let [_, min, max] = TREASURE_POOL[item];
                    min + rng.next_int(max - min + 1)
                } else {
                    1
                };
                match item {
                    0 => iron += count,
                    1 => gold += count,
                    2 => emerald += count,
                    3 => diamond += count,
                    _ => {}
                }
            }

            let (mut iron_nuggets, mut gold_nuggets) = (0, 0);
            for _ in 0..2 + rng.next_int(4) {
                let item = pick_weighted(rng.next_int(80), &NUGGET_POOL);
                let [_, min, max] = NUGGET_POOL[item];
                let count = min + rng.next_int(max - min + 1);
                match item {
                    0 => iron_nuggets += count,
                    1 => gold_nuggets += count,
                    _ => {}
                }
            }

            iron += iron_nuggets / 9;
            gold += gold_nuggets / 9;
        }

        iron >= required.iron
            && gold >= required.gold
            && emerald >= required.emerald
            && diamond >= required.diamond
            && carrot >= required.carrot
            && wheat >= required.wheat
            && tnt >= required.tnt
    })
}
