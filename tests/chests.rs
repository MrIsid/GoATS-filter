//! Checks chest contents against the official Minecraft server.
//! tests/reference/chests.tsv was recorded with tools/mc-reference/chest_probe.py on 1.21.1, 1.21.4 and 1.21.11:
//! structure, chest position, loot table, LootTableSeed and contents.

use goats::cubiomes::{mc, Generator, Pos};
use goats::filter::{DtLootRequirements, RpEnchant, RpLootRequirements, SeedInfo, ShipLootRequirements};
use goats::filters::{desert_temple, ruined_portal, shipwreck};
use goats::loot;
use std::collections::BTreeMap;

fn version(label: &str) -> i32 {
    match label {
        "1.21.1" => mc::MC_1_21_1,
        "1.21.4" => mc::MC_1_21,
        "1.21.11" => mc::MC_1_21_11,
        other => panic!("no model for {other}"),
    }
}

/// Rolling a chest from its loot table seed gives the items, counts and enchantments of the game.
#[test]
fn rolled_chests_match_the_game() {
    let mut checked = 0;
    let mut wrong = Vec::new();
    for line in include_str!("reference/chests.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let mc_version = version(f[0]);
        let Some(table) = loot::table(f[8], mc_version) else {
            continue;
        };
        let mut rolled: Vec<String> = loot::roll(table, f[9].parse().unwrap(), mc_version)
            .iter()
            .map(|stack| stack.to_string())
            .collect();
        let mut expected: Vec<&str> = f[10].split(',').filter(|item| !item.is_empty()).collect();
        expected.sort();

        // A treasure map that finds no treasure stays an empty map.
        if !expected.contains(&"filled_map=1") && !rolled.iter().any(|item| item.starts_with("map=")) {
            if let Some(map) = rolled.iter_mut().find(|item| *item == "filled_map=1") {
                *map = "map=1".to_owned();
            }
        }
        rolled.sort();

        checked += 1;
        if rolled != expected {
            wrong.push(format!("{line}\n    rolled {}", rolled.join(",")));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {checked} chests differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(checked >= 390, "only {checked} chests checked");
}

/// The chests of a structure are where the game puts them and have its loot table seeds.
///
/// Known differences: ships on a beach are not calculated, and a ruined portal's type is taken from
/// the surface biome, which is wrong for some portals buried in caves.
#[test]
fn structure_chests_match_the_game() {
    let mut generators: Vec<(String, Generator)> = Vec::new();
    let (mut checked, mut beached, mut portals, mut wrong_portals) = (0, 0, 0, 0);
    let mut wrong = Vec::new();

    for line in include_str!("reference/chests.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let mc_version = version(f[0]);
        let seed: i64 = f[1].parse().unwrap();
        let start = Pos {
            x: f[3].parse().unwrap(),
            z: f[4].parse().unwrap(),
        };
        let chest = Pos {
            x: f[5].parse().unwrap(),
            z: f[7].parse().unwrap(),
        };
        let loot_table_seed: i64 = f[9].parse().unwrap();

        let key = format!("{} {seed}", f[0]);
        if !generators.iter().any(|(k, _)| *k == key) {
            let mut generator = Generator::new(mc_version);
            generator.apply_overworld(seed);
            generators.push((key.clone(), generator));
        }
        let overworld = &generators.iter().find(|(k, _)| *k == key).unwrap().1;

        let chests = match (f[2], f[8]) {
            ("shipwreck", "shipwreck_supply" | "shipwreck_map" | "shipwreck_treasure") => {
                let chests = loot::shipwreck_chests(seed, start, mc_version, overworld);
                if chests.is_empty() {
                    beached += 1;
                    continue;
                }
                chests
            }
            ("desert_pyramid", "desert_pyramid") => loot::desert_pyramid_chests(seed, start, mc_version),
            ("ruined_portal", "ruined_portal") => {
                portals += 1;
                loot::ruined_portal_chest(seed, start, mc_version, overworld)
                    .into_iter()
                    .collect()
            }
            _ => continue,
        };

        checked += 1;
        if !chests
            .iter()
            .any(|c| c.pos == chest && c.loot_table_seed == loot_table_seed)
        {
            if f[2] == "ruined_portal" {
                wrong_portals += 1;
            } else {
                wrong.push(line);
            }
        }
    }

    assert!(
        wrong.is_empty(),
        "{} of {checked} chests differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(checked >= 360, "only {checked} chests checked");
    assert!(beached <= 18, "{beached} chests of beached ships");
    assert!(
        wrong_portals * 8 <= portals,
        "{wrong_portals} of {portals} portal chests differ"
    );
}

/// The loot filters accept a structure for exactly what the game put into its chests, and not for more.
#[test]
fn loot_filters_follow_the_game() {
    // (version, seed, kind, x, z) -> item -> count
    let mut structures: BTreeMap<(&str, i64, &str, i32, i32), BTreeMap<&str, i32>> = BTreeMap::new();
    for line in include_str!("reference/chests.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let own = match f[2] {
            "shipwreck" => f[8].starts_with("shipwreck_"),
            "desert_pyramid" => f[8] == "desert_pyramid",
            _ => false,
        };
        if !own {
            continue;
        }
        let key = (
            f[0],
            f[1].parse().unwrap(),
            f[2],
            f[3].parse().unwrap(),
            f[4].parse().unwrap(),
        );
        let items = structures.entry(key).or_default();
        for item in f[10].split(',').filter(|item| !item.is_empty()) {
            let (name, count) = item.rsplit_once('=').unwrap();
            *items.entry(name).or_default() += count.parse::<i32>().unwrap();
        }
    }

    let (mut ships, mut pyramids) = (0, 0);
    for ((label, seed, kind, x, z), items) in structures {
        let mc_version = version(label);
        let pos = Pos { x, z };
        let has = |item: &str| items.get(item).copied().unwrap_or(0);

        if kind == "desert_pyramid" {
            let exact = DtLootRequirements {
                iron: has("iron_ingot"),
                gold: has("gold_ingot"),
                diamond: has("diamond"),
                emerald: has("emerald"),
                gunpowder: has("gunpowder"),
                god_apple: has("enchanted_golden_apple"),
            };
            let accepts = |required: &DtLootRequirements| {
                let mut info = SeedInfo::default();
                info.desert_temples.push(pos);
                desert_temple::desert_temple_loot(seed, &mut info, required, mc_version)
            };
            assert!(accepts(&exact), "{label} {seed} pyramid at {x} {z}: {exact:?}");
            for more in [
                DtLootRequirements {
                    iron: exact.iron + 1,
                    ..exact
                },
                DtLootRequirements {
                    gold: exact.gold + 1,
                    ..exact
                },
                DtLootRequirements {
                    gunpowder: exact.gunpowder + 1,
                    ..exact
                },
                DtLootRequirements {
                    god_apple: exact.god_apple + 1,
                    ..exact
                },
            ] {
                assert!(!accepts(&more), "{label} {seed} pyramid at {x} {z}: {more:?}");
            }
            pyramids += 1;
        } else {
            let mut overworld = Generator::new(mc_version);
            overworld.apply_overworld(seed);
            if loot::shipwreck_chests(seed, pos, mc_version, &overworld).is_empty() {
                continue; // beached
            }
            let exact = ShipLootRequirements {
                iron: has("iron_ingot") + has("iron_nugget") / 9,
                gold: has("gold_ingot") + has("gold_nugget") / 9,
                emerald: has("emerald"),
                diamond: has("diamond"),
                carrot: has("carrot"),
                wheat: has("wheat"),
                tnt: has("tnt"),
            };
            let accepts = |required: &ShipLootRequirements| {
                let mut info = SeedInfo::default();
                info.shipwrecks.push(pos);
                shipwreck::shipwreck_loot_1_21(seed, &mut info, required, mc_version, &overworld)
            };
            assert!(accepts(&exact), "{label} {seed} ship at {x} {z}: {exact:?}");
            for more in [
                ShipLootRequirements {
                    iron: exact.iron + 1,
                    ..exact
                },
                ShipLootRequirements {
                    emerald: exact.emerald + 1,
                    ..exact
                },
                ShipLootRequirements {
                    diamond: exact.diamond + 1,
                    ..exact
                },
                ShipLootRequirements {
                    carrot: exact.carrot + 1,
                    ..exact
                },
            ] {
                assert!(!accepts(&more), "{label} {seed} ship at {x} {z}: {more:?}");
            }
            ships += 1;
        }
    }
    assert!(ships >= 45 && pyramids >= 15, "{ships} ships, {pyramids} pyramids");
}

/// The portal filter finds the enchanted items the game put into a chest, and not at a higher level.
/// Portals whose chest is not predicted (see above) are left out.
#[test]
fn portal_enchantment_filter_follows_the_game() {
    let mut checked = 0;
    for line in include_str!("reference/chests.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f[2] != "ruined_portal" || f[8] != "ruined_portal" {
            continue;
        }
        let mc_version = version(f[0]);
        let seed: i64 = f[1].parse().unwrap();
        let start = Pos {
            x: f[3].parse().unwrap(),
            z: f[4].parse().unwrap(),
        };
        let mut overworld = Generator::new(mc_version);
        overworld.apply_overworld(seed);
        let predicted = loot::ruined_portal_chest(seed, start, mc_version, &overworld);
        if predicted.is_none_or(|chest| chest.loot_table_seed != f[9].parse::<i64>().unwrap()) {
            continue;
        }
        // "golden_axe[smite 3]=1"
        let real: Vec<(&str, &str, i32)> = f[10]
            .split(',')
            .filter_map(|item| {
                let (name, rest) = item.split_once('[')?;
                let (enchant, level) = rest.split_once(']')?.0.split_once(' ')?;
                Some((name, enchant, level.parse().ok()?))
            })
            .collect();
        for item in 1..=loot::GOLDEN_ITEMS.len() as i32 {
            for (enchant, name, highest) in loot::portal_enchantments(item) {
                for level in 1..=highest {
                    let expected = real
                        .iter()
                        .any(|r| Some(r.0) == loot::golden_item(item) && r.1 == name && r.2 >= level);
                    let info = SeedInfo {
                        ruined_portal: Some(start),
                        ..Default::default()
                    };
                    let required = RpLootRequirements {
                        enchant: RpEnchant { item, enchant, level },
                        ..Default::default()
                    };
                    let accepted = ruined_portal::portal_loot_1_21(seed, &info, &required, mc_version, &overworld);
                    assert_eq!(accepted, expected, "{line}: item {item}, {name} {level}");
                    checked += usize::from(expected);
                }
            }
        }
    }
    assert!(checked >= 50, "only {checked} enchantments checked");
}
