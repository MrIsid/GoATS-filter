//! The exact chance that a structure's chests meet a filter's loot requirements, worked out from
//! the loot tables. Unlike trying random chests, this also gives the chance of very rare contents.

use crate::filter::{BtLoot, DtLootRequirements, RpLootRequirements, ShipLootRequirements};
use crate::filters::{buried_treasure, shipwreck};
use crate::loot::{self, Entry, Pool, Then};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Amounts of up to six tracked things.
type Counts = [u16; 6];

/// Hashes the few small numbers of Counts; the standard hasher takes most of the time here.
#[derive(Default)]
struct QuickHasher(u64);

impl Hasher for QuickHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(0x517cc1b727220a95);
        }
    }
}

type Chances = HashMap<Counts, f64, BuildHasherDefault<QuickHasher>>;

/// The chance of every possible content.
struct Odds(Chances);

fn only(slot: usize, count: i32) -> Counts {
    let mut counts = Counts::default();
    counts[slot] = count as u16;
    counts
}

/// Amounts at or above the required ones are all the same, which keeps the number of contents small.
fn capped(required: [i32; 6]) -> Counts {
    required.map(|count| count.clamp(0, 60_000) as u16)
}

fn enough(has: &Counts, required: &Counts) -> bool {
    has.iter().zip(required).all(|(has, required)| has >= required)
}

/// What one roll of a pool can give. "worth" says what a stack counts for.
fn outcomes(pool: &Pool, mc_version: i32, worth: impl Fn(&str, i32) -> Counts) -> Vec<(Counts, f64)> {
    let total: i32 = pool.entries.iter().map(|entry| entry.0).sum();
    let mut outcomes = Vec::new();
    for &Entry(weight, item, then) in pool.entries {
        let chance = f64::from(weight) / f64::from(total);
        match then {
            Then::Stack(min, max) => {
                let each = chance / f64::from(max - min + 1);
                outcomes.extend((min..=max).map(|count| (worth(item, count), each)));
            }
            // Only of these can an enchantment be asked for: "item:enchantment", counted by its level.
            Then::Enchanted if item.starts_with("golden_") => {
                let options = loot::enchantments(item, mc_version);
                for &(enchant, levels) in &options {
                    let each = chance / options.len() as f64 / f64::from(levels);
                    outcomes.extend((1..=levels).map(|level| (worth(&format!("{item}:{enchant}"), level), each)));
                }
            }
            _ => outcomes.push((worth(item, 1), chance)),
        }
    }
    outcomes
}

/// The rows of the older tables: weight, smallest and largest count; each row has its own slot.
fn row_outcomes(rows: &[[i32; 3]]) -> Vec<(Counts, f64)> {
    let total: i32 = rows.iter().map(|row| row[0]).sum();
    let mut outcomes = Vec::new();
    for (slot, &[weight, min, max]) in rows.iter().enumerate() {
        let each = f64::from(weight) / f64::from(total) / f64::from(max - min + 1);
        outcomes.extend((min..=max).map(|count| (only(slot, count), each)));
    }
    outcomes
}

impl Odds {
    fn nothing() -> Self {
        Odds(Chances::from_iter([(Counts::default(), 1.0)]))
    }

    fn and(&self, outcomes: &[(Counts, f64)], cap: &Counts) -> Odds {
        let mut odds = Chances::default();
        for (a, p) in &self.0 {
            for (b, q) in outcomes {
                let sum = std::array::from_fn(|i| a[i].saturating_add(b[i]).min(cap[i]));
                *odds.entry(sum).or_insert(0.0) += p * q;
            }
        }
        Odds(odds)
    }

    /// Adds "min" to "max" rolls, each number as likely as the others.
    fn rolls(self, (min, max): (i32, i32), outcomes: &[(Counts, f64)], cap: &Counts) -> Odds {
        let mut merged = Chances::default();
        for (counts, chance) in outcomes {
            let counts: Counts = std::array::from_fn(|i| counts[i].min(cap[i]));
            *merged.entry(counts).or_insert(0.0) += chance;
        }
        let outcomes: Vec<_> = merged.into_iter().collect();

        let mut rolled = self;
        let mut sum = Chances::default();
        for rolls in 0..=max {
            if rolls >= min {
                for (counts, p) in &rolled.0 {
                    *sum.entry(*counts).or_insert(0.0) += p / f64::from(max - min + 1);
                }
            }
            if rolls < max {
                rolled = rolled.and(&outcomes, cap);
            }
        }
        Odds(sum)
    }

    fn chance(&self, test: impl Fn(&Counts) -> bool) -> f64 {
        let passing = self.0.iter().filter(|(counts, _)| test(counts));
        passing.map(|(_, p)| p).sum()
    }
}

/// The chance that a buried treasure holds at least this. The table is the same in every version.
pub fn treasure(required: &BtLoot) -> f64 {
    // The three groups of items come from different pools, so their chances multiply.
    let part = |rolls, rows: &[[i32; 3]], cap: Counts| {
        let odds = Odds::nothing().rolls(rolls, &row_outcomes(rows), &cap);
        odds.chance(|has| enough(has, &cap))
    };
    part(
        (5, 8),
        &buried_treasure::INGOT_POOL,
        capped([required.iron, required.gold, required.tnt, 0, 0, 0]),
    ) * part(
        (1, 3),
        &buried_treasure::GEM_POOL,
        capped([required.emerald, required.diamond, 0, 0, 0, 0]),
    ) * part((2, 2), &[[1, 2, 4]], capped([required.food, 0, 0, 0, 0, 0]))
}

/// The chance that an ocean shipwreck of one of the allowed kinds holds at least this. From 1.21 on.
pub fn ship(required: &ShipLootRequirements, allowed_types: i32, mc_version: i32) -> Option<f64> {
    let pools = |name| loot::table(name, mc_version).map(|table| table.into_iter().flatten());

    let cap = capped([required.iron, required.gold, required.emerald, required.diamond, 0, 0]);
    let mut treasure = Odds::nothing();
    for pool in pools("shipwreck_treasure")? {
        let rolled = outcomes(pool, mc_version, |item, count| match item {
            "iron_ingot" => only(0, count),
            "gold_ingot" => only(1, count),
            "emerald" => only(2, count),
            "diamond" => only(3, count),
            "iron_nugget" => only(4, count),
            "gold_nugget" => only(5, count),
            _ => Counts::default(),
        });
        // Nine nuggets count as an ingot. All nuggets come from the same pool.
        let mut loose = cap;
        (loose[4], loose[5]) = (u16::MAX, u16::MAX);
        let odds = Odds::nothing().rolls(pool.rolls, &rolled, &loose);
        let ingots = |c: Counts| [c[0] + c[4] / 9, c[1] + c[5] / 9, c[2], c[3], 0, 0];
        let ingots: Vec<_> = odds.0.into_iter().map(|(counts, p)| (ingots(counts), p)).collect();
        treasure = treasure.rolls((1, 1), &ingots, &cap);
    }
    let back = treasure.chance(|has| enough(has, &cap));

    let cap = capped([required.carrot, required.wheat, required.tnt, 0, 0, 0]);
    let mut supply = Odds::nothing();
    for pool in pools("shipwreck_supply")? {
        let rolled = outcomes(pool, mc_version, |item, count| match item {
            "carrot" => only(0, count),
            "wheat" => only(1, count),
            "tnt" => only(2, count),
            _ => Counts::default(),
        });
        supply = supply.rolls(pool.rolls, &rolled, &cap);
    }
    let front = supply.chance(|has| enough(has, &cap));

    let no_back = required.iron + required.gold + required.emerald + required.diamond == 0;
    let no_front = required.carrot + required.wheat + required.tnt == 0;
    let kinds = shipwreck::TYPE_PIECES
        .iter()
        .filter(|&&pieces| allowed_types & (1 << pieces) != 0);
    let chances: Vec<f64> = kinds
        .map(|pieces| match pieces {
            0 => back * front,
            1 if no_front => back,
            2 if no_back => front,
            _ => 0.0,
        })
        .collect();
    Some(chances.iter().sum::<f64>() / chances.len().max(1) as f64)
}

/// The chance that the four chests of a desert pyramid together hold at least this. From 1.21 on.
pub fn temple(required: &DtLootRequirements, mc_version: i32) -> Option<f64> {
    let r = required;
    if r.gunpowder > 0 {
        // Gunpowder comes from a pool without any of the others, so its chance is separate.
        let powder = DtLootRequirements {
            gunpowder: r.gunpowder,
            ..Default::default()
        };
        let others = DtLootRequirements { gunpowder: 0, ..*r };
        if others != DtLootRequirements::default() {
            return Some(temple(&powder, mc_version)? * temple(&others, mc_version)?);
        }
    }
    let cap = capped([r.iron, r.gold, r.diamond, r.emerald, r.gunpowder, r.god_apple]);
    let mut odds = Odds::nothing();
    for _ in 0..4 {
        for pool in loot::table("desert_pyramid", mc_version)?.into_iter().flatten() {
            let rolled = outcomes(pool, mc_version, |item, count| match item {
                "iron_ingot" => only(0, count),
                "gold_ingot" => only(1, count),
                "diamond" => only(2, count),
                "emerald" => only(3, count),
                "gunpowder" => only(4, count),
                "enchanted_golden_apple" => only(5, count),
                _ => Counts::default(),
            });
            odds = odds.rolls(pool.rolls, &rolled, &cap);
        }
    }
    Some(odds.chance(|has| enough(has, &cap)))
}

/// The chance that the chest of a ruined portal meets the requirements. From 1.21 on.
pub fn portal(required: &RpLootRequirements, mc_version: i32) -> Option<f64> {
    let r = required;
    let light = i32::from(r.light != 0);
    let wish = r.wish();
    // Iron and gold in nuggets, obsidian, something to light with, flint, the enchanted item.
    let cap = capped([
        9 * (r.iron + light),
        9 * r.gold,
        r.obby,
        light,
        light,
        i32::from(wish.is_some()),
    ]);
    let mut odds = Odds::nothing();
    for pool in loot::table("ruined_portal", mc_version)?.into_iter().flatten() {
        let rolled = outcomes(pool, mc_version, |item, count| match item {
            "iron_nugget" => only(0, count),
            "gold_nugget" => only(1, count),
            "gold_ingot" => only(1, 9 * count),
            "gold_block" => only(1, 81 * count),
            "obsidian" => only(2, count),
            "flint_and_steel" | "fire_charge" => only(3, 1),
            "flint" => only(4, 1),
            _ => match (item.split_once(':'), wish) {
                (Some((item, enchant)), Some(wish)) if wish.accepts(item, enchant, count) => only(5, 1),
                _ => Counts::default(),
            },
        });
        odds = odds.rolls(pool.rolls, &rolled, &cap);
    }
    Some(odds.chance(|&[iron, gold, obsidian, lighter, flint, enchanted]| {
        // Without a lighter, an iron ingot and flint make one.
        let make = light == 1 && lighter == 0;
        let iron = i32::from(iron) / 9 - i32::from(make);
        (!make || flint > 0 && iron >= 0)
            && iron >= r.iron
            && gold >= cap[1]
            && obsidian >= cap[2]
            && enchanted >= cap[5]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cubiomes::{mc, Pos};
    use crate::filter::RpEnchant;
    use crate::filter::SeedInfo;
    use crate::filters::desert_temple;
    use crate::rng::{JavaRng, Xoroshiro};

    /// Compares a calculated chance with the share of random chests that pass.
    fn check(name: &str, chance: f64, mut passes: impl FnMut(i64) -> bool) {
        let mut seeds = JavaRng::new(5);
        let tries = 200_000;
        let hits = (0..tries).filter(|_| passes(seeds.next_long())).count();
        let rolled = hits as f64 / f64::from(tries);
        println!("{name}: calculated {chance:.6}, rolled {rolled:.6}");
        let error = (chance * (1.0 - chance) / f64::from(tries)).sqrt();
        assert!((rolled - chance).abs() < 5.0 * error + 1e-5, "{name}");
    }

    #[test]
    fn treasures_match_rolled_chests() {
        for [iron, gold, tnt, emerald, diamond, food] in [
            [0, 0, 0, 0, 1, 0],
            [8, 4, 1, 0, 0, 0],
            [5, 0, 0, 4, 1, 6],
            [0, 0, 0, 0, 4, 0],
        ] {
            let wanted = BtLoot {
                iron,
                gold,
                tnt,
                emerald,
                diamond,
                food,
            };
            check(&format!("{wanted:?}"), treasure(&wanted), |seed| {
                let has = buried_treasure::bt_roll_loot(seed);
                has.iron >= iron
                    && has.gold >= gold
                    && has.tnt >= tnt
                    && has.emerald >= emerald
                    && has.diamond >= diamond
                    && has.food >= food
            });
        }
    }

    #[test]
    fn pyramids_match_rolled_chests() {
        for version in [mc::MC_1_21, mc::MC_1_21_11] {
            for [iron, gold, diamond, emerald, gunpowder, god_apple] in
                [[0, 0, 3, 0, 0, 0], [5, 5, 0, 2, 0, 0], [0, 0, 0, 0, 20, 1]]
            {
                let wanted = DtLootRequirements {
                    iron,
                    gold,
                    diamond,
                    emerald,
                    gunpowder,
                    god_apple,
                };
                check(&format!("{wanted:?}"), temple(&wanted, version).unwrap(), |seed| {
                    let mut info = SeedInfo::default();
                    info.desert_temples.push(Pos { x: 160, z: 320 });
                    desert_temple::desert_temple_loot(seed, &mut info, &wanted, version)
                });
            }
        }
    }

    #[test]
    fn ships_match_rolled_chests() {
        let version = mc::MC_1_21_11;
        let has = |stacks: &[loot::Stack], item: &str| -> i32 {
            stacks.iter().filter(|s| s.item == item).map(|s| s.count).sum()
        };
        for [iron, gold, emerald, diamond, carrot, wheat, tnt] in [
            [0, 0, 0, 1, 0, 0, 0],
            [10, 2, 3, 0, 0, 0, 0],
            [5, 0, 0, 0, 5, 0, 0],
            [0, 0, 0, 0, 0, 8, 1],
        ] {
            let wanted = ShipLootRequirements {
                iron,
                gold,
                emerald,
                diamond,
                carrot,
                wheat,
                tnt,
            };
            // Whole ships only: a treasure and a supply chest.
            check(&format!("{wanted:?}"), ship(&wanted, 1, version).unwrap(), |seed| {
                let mut seeds = Xoroshiro::new(seed);
                let back = loot::roll(
                    loot::table("shipwreck_treasure", version).unwrap(),
                    seeds.next_long(),
                    version,
                );
                let front = loot::roll(
                    loot::table("shipwreck_supply", version).unwrap(),
                    seeds.next_long(),
                    version,
                );
                has(&back, "iron_ingot") + has(&back, "iron_nugget") / 9 >= iron
                    && has(&back, "gold_ingot") + has(&back, "gold_nugget") / 9 >= gold
                    && has(&back, "emerald") >= emerald
                    && has(&back, "diamond") >= diamond
                    && has(&front, "carrot") >= carrot
                    && has(&front, "wheat") >= wheat
                    && has(&front, "tnt") >= tnt
            });
        }
    }

    #[test]
    fn portals_match_rolled_chests() {
        let version = mc::MC_1_21_11;
        let has = |stacks: &[loot::Stack], item: &str| -> i32 {
            stacks.iter().filter(|s| s.item == item).map(|s| s.count).sum()
        };
        for [iron, gold, light, obby, looting] in [[0, 0, 0, 0, 3], [1, 0, 1, 2, 0], [0, 9, 0, 0, 0], [2, 1, 1, 0, 1]] {
            let wanted = RpLootRequirements {
                iron,
                gold,
                light,
                obby,
                looting,
                ..Default::default()
            };
            check(&format!("{wanted:?}"), portal(&wanted, version).unwrap(), |seed| {
                let chest = loot::roll(loot::table("ruined_portal", version).unwrap(), seed, version);
                let mut ingots = has(&chest, "iron_nugget") / 9;
                let nuggets =
                    has(&chest, "gold_nugget") + 9 * has(&chest, "gold_ingot") + 81 * has(&chest, "gold_block");
                if light != 0 && has(&chest, "flint_and_steel") + has(&chest, "fire_charge") == 0 {
                    if has(&chest, "flint") == 0 || ingots == 0 {
                        return false;
                    }
                    ingots -= 1;
                }
                let swords = chest.iter().filter(|s| s.item == "golden_sword");
                let levels = swords
                    .filter_map(|s| s.enchant)
                    .filter(|e| e.0 == "looting")
                    .map(|e| e.1);
                ingots >= iron
                    && nuggets / 9 >= gold
                    && has(&chest, "obsidian") >= obby
                    && levels.max().unwrap_or(0) >= looting
            });
        }
    }

    #[test]
    fn enchanted_portal_items_match_rolled_chests() {
        let version = mc::MC_1_21_11;
        // Unbreaking on anything, Fortune 2 on a pickaxe, Mending on boots.
        for (item, enchant, level) in [(0, 19, 1), (3, 20, 2), (9, 40, 1)] {
            let wish = RpEnchant { item, enchant, level };
            let wanted = RpLootRequirements {
                enchant: wish,
                ..Default::default()
            };
            check(&format!("{wish:?}"), portal(&wanted, version).unwrap(), |seed| {
                let chest = loot::roll(loot::table("ruined_portal", version).unwrap(), seed, version);
                chest
                    .iter()
                    .any(|s| s.enchant.is_some_and(|e| wish.accepts(s.item, e.0, e.1)))
            });
        }
    }

    #[test]
    fn very_rare_loot_has_a_chance() {
        let chance = ship(
            &ShipLootRequirements {
                diamond: 6,
                ..Default::default()
            },
            1,
            mc::MC_1_21,
        )
        .unwrap();
        // Six picks (one chest in four) that are all the diamond, 5 of 150.
        assert!((chance / (0.25 * (5.0f64 / 150.0).powi(6)) - 1.0).abs() < 1e-9);
        assert_eq!(
            treasure(&BtLoot {
                diamond: 7,
                ..Default::default()
            }),
            0.0
        );
    }

    #[test]
    fn large_requirements_are_calculated() {
        let wanted = DtLootRequirements {
            iron: 20,
            gold: 20,
            diamond: 6,
            emerald: 10,
            gunpowder: 40,
            god_apple: 2,
        };
        let chance = temple(&wanted, mc::MC_1_21).unwrap();
        assert!(chance > 0.0 && chance < 1e-15);
        let wanted = RpLootRequirements {
            iron: 6,
            gold: 30,
            light: 1,
            obby: 6,
            looting: 1,
            ..Default::default()
        };
        // More than eight picks can give.
        assert_eq!(portal(&wanted, mc::MC_1_21), Some(0.0));
        let wanted = ShipLootRequirements {
            iron: 15,
            gold: 10,
            emerald: 15,
            diamond: 4,
            carrot: 30,
            wheat: 30,
            tnt: 3,
        };
        assert_eq!(ship(&wanted, 1, mc::MC_1_21), Some(0.0));
    }
}
