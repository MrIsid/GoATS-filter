//! Checks structure positions and biome viability against the official Minecraft server.
//! tests/reference/structures.tsv was recorded with tools/mc-reference/structure_probe.py:
//! every position where a structure can attempt to generate, and whether the game put one there.
//!
//! Two differences are known and tolerated below:
//! - Pyramids also need the terrain under all four corners to reach sea level. Cubiomes has no
//!   terrain height for 1.18+, so the model accepts some positions the game rejects.
//! - 26.4.1 puts a snowy beach where 1.21.4 has ocean at one recorded treasure position, so its
//!   biomes are not always those of the 1.21 model.

use goats::cubiomes::{mc, structure, structure_pos, Generator, Pos};
use goats::filter::SeedInfo;
use goats::filters::buried_treasure::{bt_at_chunk, bt_biome};
use goats::filters::{bastion, desert_temple, fortress, jungle_temple, shipwreck, village};

fn mc_version(label: &str) -> i32 {
    match label {
        "1.21.1" => mc::MC_1_21_1,
        "1.21.4" | "1.21.11" | "26.4.1" => mc::MC_1_21,
        other => panic!("no model for {other}"),
    }
}

fn structure_id(kind: &str) -> i32 {
    match kind {
        "village" => structure::VILLAGE,
        "desert_pyramid" => structure::DESERT_PYRAMID,
        "jungle_pyramid" => structure::JUNGLE_PYRAMID,
        "shipwreck" => structure::SHIPWRECK,
        "ruined_portal" => structure::RUINED_PORTAL,
        "buried_treasure" => structure::TREASURE,
        "bastion_remnant" => structure::BASTION,
        "fortress" => structure::FORTRESS,
        other => panic!("unknown structure {other}"),
    }
}

/// Whether a difference between the game and the model is one of the known ones.
fn tolerated(label: &str, seed: i64, kind: &str, pos: Pos, in_game: bool) -> bool {
    let pyramid = kind == "desert_pyramid" || kind == "jungle_pyramid";
    let beach_26 = label == "26.4.1" && seed == 1000 && kind == "buried_treasure" && pos == (Pos { x: 201, z: -103 });
    (pyramid && !in_game) || (beach_26 && in_game)
}

#[test]
fn structures_match_the_game() {
    let text = include_str!("reference/structures.tsv");
    let mut checked = 0;
    let mut wrong = Vec::new();
    let mut known = 0;

    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (label, kind) = (f[0], f[2]);
        let seed: i64 = f[1].parse().unwrap();
        let pos = Pos {
            x: f[3].parse().unwrap(),
            z: f[4].parse().unwrap(),
        };
        let in_game = f[5] == "1";
        let v = mc_version(label);
        let id = structure_id(kind);

        let attempt = if id == structure::TREASURE {
            bt_at_chunk(seed, pos.x >> 4, pos.z >> 4)
        } else {
            (-1..=0).any(|rx| (-1..=0).any(|rz| structure_pos(id, v, seed, rx, rz) == Some(pos)))
        };

        let mut generator = Generator::new(v);
        if id == structure::BASTION || id == structure::FORTRESS {
            generator.apply_nether(seed);
        } else {
            generator.apply_overworld(seed);
        }
        let predicted = attempt && generator.viable_structure_pos(id, pos) != 0;

        // The filter's own biome step must agree as well.
        let mut info = SeedInfo::default();
        let kept = match kind {
            "village" => {
                info.villages.push(pos);
                let allowed = match f[6] {
                    "village_plains" => 0b10000,
                    "village_desert" => 0b01000,
                    "village_savanna" => 0b00100,
                    "village_taiga" => 0b00010,
                    "village_snowy" => 0b00001,
                    _ => 0b11111,
                };
                Some(village::village_biome(&mut info, allowed, &mut generator))
            }
            "desert_pyramid" => {
                info.desert_temples.push(pos);
                Some(desert_temple::desert_temple_biome(&mut info, &mut generator))
            }
            "jungle_pyramid" => {
                info.jungle_temples.push(pos);
                Some(jungle_temple::jungle_temple_biome(&mut info, &mut generator))
            }
            "shipwreck" => {
                info.shipwrecks.push(pos);
                let kept = shipwreck::shipwreck_biome(&mut info, v, &mut generator);
                // The filter drops beached wrecks on purpose.
                Some(if f[6] == "shipwreck_beached" { !kept } else { kept })
            }
            "buried_treasure" => {
                info.buried_treasures.push(pos);
                Some(bt_biome(&mut info, 16, 1, 8, &mut generator))
            }
            "bastion_remnant" => {
                info.bastions.push(pos);
                Some(bastion::bastion_biome(seed, &mut info, &mut generator))
            }
            "fortress" => {
                info.fortresses.push(pos);
                Some(fortress::fortress_biome(seed, &mut info, &mut generator))
            }
            _ => None,
        };
        if let Some(kept) = kept {
            if kept != in_game && !tolerated(label, seed, kind, pos, in_game) {
                wrong.push(format!(
                    "{label} {seed} {kind} {} {}: game {in_game}, filter {kept}",
                    pos.x, pos.z
                ));
            }
        }

        checked += 1;
        if predicted != in_game && tolerated(label, seed, kind, pos, in_game) {
            known += 1;
        } else if predicted != in_game {
            wrong.push(format!(
                "{label} {seed} {kind} {} {}: game {in_game}, model {predicted}",
                pos.x, pos.z
            ));
        }
    }

    assert!(checked >= 1700, "only {checked} rows");
    assert!(known <= 16, "{known} tolerated differences");
    assert!(
        wrong.is_empty(),
        "{} of {checked} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
