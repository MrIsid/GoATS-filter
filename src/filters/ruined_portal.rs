use crate::cubiomes::{are_similar, biome, is_oceanic, mc, structure, structure_pos, Generator};
use crate::filter::{RpLootRequirements, SeedInfo};
use crate::loot;
use crate::rng::{carver_rng, legacy_feature_rng, pick_weighted, xoroshiro_feature_rng, JavaRng};

/// Finds an above-ground ruined portal within max_dist chunks in the positive quadrant.
pub fn ruined_portal_pos(lower48: i64, info: &mut SeedInfo, max_dist: i32, mc_version: i32) -> bool {
    let Some(pos) = structure_pos(structure::RUINED_PORTAL, mc_version, lower48, 0, 0) else {
        return false;
    };

    if pos.x > max_dist * 16 || pos.x < 0 || pos.z > max_dist * 16 || pos.z < 0 {
        return false;
    }

    // Roll for whether the portal is buried (50/50).
    if carver_rng(lower48, pos.x >> 4, pos.z >> 4).next_float() < 0.5 {
        return false;
    }

    info.ruined_portal = Some(pos);
    true
}

/// Accepts only portal variants that come with a useful amount of lava.
pub fn lava_portal(lower48: i64, info: &SeedInfo) -> bool {
    let Some(pos) = info.ruined_portal else { return false };
    let mut rng = carver_rng(lower48, pos.x >> 4, pos.z >> 4);

    rng.next_float(); // underground roll, checked by ruined_portal_pos
    rng.next_float(); // air pocket roll

    // All three giant portals have lava.
    if (rng.next_float() as f64) < 0.05 {
        return true;
    }

    !matches!(rng.next_int(10), 0 | 2 | 3 | 4 | 5 | 8)
}

/// Rejects biomes that change how the portal generates.
pub fn portal_biome(info: &SeedInfo, mc_version: i32, overworld: &Generator) -> bool {
    let Some(pos) = info.ruined_portal else { return false };
    let found = overworld.biome_at(1, pos.x, 63, pos.z);

    !(is_oceanic(found)
        || are_similar(mc_version, found, biome::DESERT)
        || are_similar(mc_version, found, biome::SNOWY_TUNDRA)
        || are_similar(mc_version, found, biome::JUNGLE)
        || found == biome::SWAMP)
}

// Rows are [weight, class, a, b]:
// class 0 = single item; class 1 = stack of a..=b; class 2 = enchanted gold item, a = row in ENCHANTS.
const LOOT: [[i32; 4]; 25] = [
    [40, 1, 1, 2],  // 0 obsidian
    [40, 1, 1, 4],  // 1 flint
    [40, 1, 9, 18], // 2 iron nugget
    [40, 0, 0, 0],  // 3 flint and steel
    [40, 0, 0, 0],  // 4 fire charge
    [15, 0, 0, 0],  // 5 golden apple
    [15, 1, 4, 24], // 6 gold nugget
    [15, 2, 0, 0],  // 7 golden sword
    [15, 2, 1, 0],  // 8 golden axe
    [15, 2, 2, 0],  // 9 golden hoe
    [15, 2, 3, 0],  // 10 golden shovel
    [15, 2, 4, 0],  // 11 golden pickaxe
    [15, 2, 5, 0],  // 12 golden boots
    [15, 2, 6, 0],  // 13 golden chestplate
    [15, 2, 7, 0],  // 14 golden helmet
    [15, 2, 8, 0],  // 15 golden leggings
    [5, 1, 4, 12],  // 16 glistering melon slice
    [5, 0, 0, 0],   // 17 golden horse armor
    [5, 0, 0, 0],   // 18 light weighted pressure plate
    [5, 1, 4, 12],  // 19 golden carrot
    [5, 0, 0, 0],   // 20 clock
    [5, 1, 2, 8],   // 21 gold ingot
    [1, 0, 0, 0],   // 22 bell
    [1, 0, 0, 0],   // 23 enchanted golden apple
    [1, 1, 1, 2],   // 24 gold block
];

// Rows are [number of possible enchants, then the single-level enchant ids, which skip the level roll].
const ENCHANTS: [[i32; 5]; 9] = [
    [10, 8, 9, -1, -1],  // sword
    [9, 4, 7, 8, -1],    // axe
    [6, 1, 4, 5, -1],    // hoe
    [6, 1, 4, 5, -1],    // shovel
    [6, 1, 4, 5, -1],    // pickaxe
    [13, 8, 11, 12, -1], // boots
    [9, 5, 7, 8, -1],    // chestplate
    [11, 5, 7, 9, 10],   // helmet
    [9, 5, 7, 8, -1],    // leggings
];

/// 1.21: rolls the portal chest and compares it with the loot requirements.
pub fn portal_loot_1_21(
    seed: i64,
    info: &SeedInfo,
    required: &RpLootRequirements,
    mc_version: i32,
    overworld: &Generator,
) -> bool {
    let Some(pos) = info.ruined_portal else { return false };
    let Some(chest) = loot::ruined_portal_chest(seed, pos, mc_version, overworld) else {
        return false;
    };
    let chest = [chest];
    let has = |item| loot::count(&chest, item);

    let mut iron = has("iron_nugget") / 9;
    let gold = (has("gold_nugget") + 9 * has("gold_ingot") + 81 * has("gold_block")) / 9;
    let looting = chest[0]
        .items
        .iter()
        .filter(|stack| stack.item == "golden_sword")
        .filter_map(|stack| stack.enchant)
        .filter(|&(enchant, _)| enchant == "looting")
        .map(|(_, level)| level)
        .max()
        .unwrap_or(0);

    if required.light != 0 && has("flint_and_steel") + has("fire_charge") == 0 {
        // Without a lighter, one iron ingot plus flint can make one.
        if has("flint") == 0 || iron == 0 {
            return false;
        }
        iron -= 1;
    }

    iron >= required.iron && gold >= required.gold && has("obsidian") >= required.obby && looting >= required.looting
}

/// Before 1.21: rolls the portal chest and compares it with the loot requirements.
pub fn portal_loot(seed: i64, info: &SeedInfo, required: &RpLootRequirements, mc_version: i32) -> bool {
    let Some(pos) = info.ruined_portal else { return false };
    let salt = 40005;

    let loot_table_seed = if mc_version >= mc::MC_1_18 {
        xoroshiro_feature_rng(seed, pos.x, pos.z, salt).next_long()
    } else {
        legacy_feature_rng(seed, pos.x, pos.z, salt).next_long()
    };
    let mut rng = JavaRng::new(loot_table_seed);

    let (mut iron_nuggets, mut gold_nuggets, mut flint, mut obsidian, mut looting) = (0, 0, 0, 0, 0);
    let mut has_light = false;

    for _ in 0..4 + rng.next_int(5) {
        let item = pick_weighted(rng.next_int(398), &LOOT);
        let [_, class, a, b] = LOOT[item];

        match class {
            0 => {
                if item == 3 || item == 4 {
                    has_light = true;
                }
            }
            1 => {
                let count = a + rng.next_int(b - a + 1);
                match item {
                    0 => obsidian += count,
                    1 => flint += count,
                    2 => iron_nuggets += count,
                    6 => gold_nuggets += count,
                    21 => gold_nuggets += 9 * count,
                    24 => gold_nuggets += 81 * count,
                    _ => {}
                }
            }
            _ => {
                let [enchants, single_level @ ..] = ENCHANTS[a as usize];
                let enchant = rng.next_int(enchants);
                if !single_level.contains(&enchant) {
                    // Not every enchant goes up to level 3, but only looting matters here.
                    let level = rng.next_int(3) + 1;
                    if item == 7 && enchant == 5 {
                        looting = level;
                    }
                }
            }
        }
    }

    let mut iron = iron_nuggets / 9;
    let gold = gold_nuggets / 9;

    if required.light != 0 {
        // Without a lighter, one iron ingot plus flint can make one.
        if !has_light && flint > 0 && iron > 0 {
            iron -= 1;
            has_light = true;
        }
        if !has_light {
            return false;
        }
    }

    iron >= required.iron && gold >= required.gold && obsidian >= required.obby && looting >= required.looting
}
