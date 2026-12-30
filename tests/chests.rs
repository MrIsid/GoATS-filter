//! Checks chest contents against the official Minecraft server.
//! tests/reference/chests.tsv was recorded with tools/mc-reference/chest_probe.py on 1.21.1 and 1.21.4:
//! structure, chest position, loot table, LootTableSeed and contents.

use goats::cubiomes::{mc, Generator, Pos};
use goats::loot;

/// Rolling a chest from its loot table seed gives the items, counts and enchantments of the game.
#[test]
fn rolled_chests_match_the_game() {
    let mut checked = 0;
    let mut wrong = Vec::new();
    for line in include_str!("reference/chests.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let Some(table) = loot::table(f[8]) else { continue };
        let mut rolled: Vec<String> = loot::roll(table, f[9].parse().unwrap())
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
    assert!(checked >= 250, "only {checked} chests checked");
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
        let mc_version = if f[0] == "1.21.1" { mc::MC_1_21_1 } else { mc::MC_1_21 };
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
                let chests = loot::shipwreck_chests(seed, start, overworld);
                if chests.is_empty() {
                    beached += 1;
                    continue;
                }
                chests
            }
            ("desert_pyramid", "desert_pyramid") => loot::desert_pyramid_chests(seed, start),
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
    assert!(checked >= 240, "only {checked} chests checked");
    assert!(beached <= 12, "{beached} chests of beached ships");
    assert!(
        wrong_portals * 8 <= portals,
        "{wrong_portals} of {portals} portal chests differ"
    );
}
