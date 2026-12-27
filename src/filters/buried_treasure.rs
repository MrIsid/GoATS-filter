use super::scan_chunks;
use crate::cubiomes::{mc, structure, Generator, Pos};
use crate::filter::{BtLoot, SeedInfo};
use crate::rng::{legacy_feature_rng, pick_weighted, xoroshiro_feature_rng, JavaRng};

/// Whether a chunk attempts to generate a buried treasure (1 in 100).
pub fn bt_at_chunk(lower48: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let seed = lower48
        .wrapping_add(10387320)
        .wrapping_add((chunk_x as i64).wrapping_mul(341873128712))
        .wrapping_add((chunk_z as i64).wrapping_mul(132897987541));
    (JavaRng::new(seed).next_float() as f64) < 0.01
}

/// Sweeps the allowed quadrants chunk by chunk for buried treasure attempts.
pub fn buried_treasure(lower48: i64, info: &mut SeedInfo, bt_min: i32, exc_range: i32, quadrants: i32) -> bool {
    scan_chunks(exc_range, quadrants, |chunk_x, chunk_z| {
        if bt_at_chunk(lower48, chunk_x, chunk_z) {
            info.buried_treasures.push(Pos {
                x: chunk_x * 16 + 9,
                z: chunk_z * 16 + 9,
            });
        }
    });
    info.buried_treasures.len() as i32 >= bt_min
}

/// Keeps the treasures that generate inside the inclusion range, and limits how many
/// generate in the whole swept area.
pub fn bt_biome(info: &mut SeedInfo, inc_range: i32, bt_min: i32, bt_max: i32, overworld: &mut Generator) -> bool {
    let mut viable = info.buried_treasures;
    let mut generated = 0;

    viable.retain(|&pos| {
        if overworld.viable_structure_pos(structure::TREASURE, pos) == 0 {
            return false;
        }
        generated += 1;
        crate::filter::within_chunks(pos, inc_range)
    });

    if viable.len() as i32 >= bt_min && generated <= bt_max {
        info.buried_treasures = viable;
        return true;
    }
    false
}

/// The feature seed offset (10000 * step + index) of buried treasure in 1.18+.
/// Checked against the official game: 30002 in 1.18.2 and 1.19.2, 30000 from 1.19.3 on.
fn decoration_salt(mc_version: i32) -> i64 {
    if mc_version >= mc::MC_1_19 {
        30000
    } else {
        30002
    }
}

/// The chest's LootTableSeed, as stored in the chunk by the game.
/// From 1.18 on it depends on all 64 bits of the world seed; before, on the lower 48.
pub fn bt_loot_table_seed(seed: i64, bt_pos: Pos, mc_version: i32) -> i64 {
    let block_x = bt_pos.x - 9;
    let block_z = bt_pos.z - 9;

    if mc_version >= mc::MC_1_18 {
        xoroshiro_feature_rng(seed, block_x, block_z, decoration_salt(mc_version)).next_long()
    } else {
        legacy_feature_rng(seed, block_x, block_z, 30001).next_long()
    }
}

// Rows are [weight, min, max].
pub(crate) const INGOT_POOL: [[i32; 3]; 3] = [[20, 1, 4], [10, 1, 4], [5, 1, 2]]; // iron, gold, TNT
pub(crate) const GEM_POOL: [[i32; 3]; 3] = [[5, 4, 8], [5, 1, 2], [5, 1, 5]]; // emerald, diamond, prismarine

/// Rolls the chest contents. Loot rolling uses java.util.Random in every version.
pub fn bt_roll_loot(loot_table_seed: i64) -> BtLoot {
    let mut rng = JavaRng::new(loot_table_seed);
    let mut loot = BtLoot::default();

    // Pool 1: heart of the sea, no random calls.

    // Pool 2: ingots and TNT.
    for _ in 0..5 + rng.next_int(4) {
        let item = pick_weighted(rng.next_int(35), &INGOT_POOL);
        let [_, min, max] = INGOT_POOL[item];
        let count = min + rng.next_int(max - min + 1);
        match item {
            0 => loot.iron += count,
            1 => loot.gold += count,
            _ => loot.tnt += count,
        }
    }

    // Pool 3: emeralds, diamonds and prismarine.
    for _ in 0..1 + rng.next_int(3) {
        let item = pick_weighted(rng.next_int(15), &GEM_POOL);
        let [_, min, max] = GEM_POOL[item];
        let count = min + rng.next_int(max - min + 1);
        match item {
            0 => loot.emerald += count,
            1 => loot.diamond += count,
            _ => {}
        }
    }

    // Pool 4: leather chestplate or iron sword, 0-1 rolls.
    for _ in 0..rng.next_int(2) {
        rng.next_int(2);
    }

    // Pool 5: cooked cod or salmon, 2 rolls of 2-4.
    for _ in 0..2 {
        rng.next_int(2);
        loot.food += 2 + rng.next_int(3);
    }

    // Pool 6: potion of water breathing, no random calls.
    loot
}

/// Keeps the treasures whose chest meets the loot requirements.
pub fn buried_treasure_loot(
    seed: i64,
    info: &mut SeedInfo,
    bt_minimum: i32,
    required: &BtLoot,
    mc_version: i32,
) -> bool {
    let mut first = None;

    info.buried_treasures.retain(|&pos| {
        let loot = bt_roll_loot(bt_loot_table_seed(seed, pos, mc_version));
        let enough = loot.iron >= required.iron
            && loot.gold >= required.gold
            && loot.tnt >= required.tnt
            && loot.emerald >= required.emerald
            && loot.diamond >= required.diamond
            && loot.food >= required.food;
        if enough && first.is_none() {
            first = Some(loot);
        }
        enough
    });

    if let Some(loot) = first {
        info.bt_loot = loot;
    }
    info.buried_treasures.len() as i32 >= bt_minimum
}
