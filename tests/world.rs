//! Compares the world spawn and the nearest stronghold with the official game.
//!
//! tests/reference/world.tsv was recorded with tools/mc-reference/world_probe.py.
//!
//! One difference is known and tolerated below: in 26.4.1 the stronghold of seed -777 sits three
//! chunks from where the 1.21 model puts it. Strongholds move to a nearby suitable biome, so this
//! is another place where 26.x biomes are not those of the 1.21 model.

use goats::cubiomes::{mc, Generator, Pos, Strongholds};

fn mc_version(label: &str) -> i32 {
    match label {
        "1.21.1" => mc::MC_1_21_1,
        "1.21.4" | "26.4.1" => mc::MC_1_21,
        other => panic!("no model for {other}"),
    }
}

#[test]
fn spawn_and_strongholds_match_the_game() {
    let mut wrong = Vec::new();
    let mut checked = 0;

    for line in include_str!("reference/world.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let (label, kind) = (f[0], f[2]);
        let seed: i64 = f[1].parse().unwrap();
        let game = Pos {
            x: f[3].parse().unwrap(),
            z: f[4].parse().unwrap(),
        };
        let v = mc_version(label);
        let mut generator = Generator::new(v);
        generator.apply_overworld(seed);

        let matches = match kind {
            "spawn" => generator.spawn() == game,
            "stronghold" => {
                // The game reports the chunk corner; the nearest stronghold is one of the first three.
                let mut strongholds = Strongholds::new(v, seed);
                (0..3)
                    .filter_map(|_| strongholds.next(&generator))
                    .any(|pos| (pos.x >> 4, pos.z >> 4) == (game.x >> 4, game.z >> 4))
            }
            other => panic!("unknown row {other}"),
        };
        let known = label == "26.4.1" && seed == -777 && kind == "stronghold";
        if matches == known {
            wrong.push(line.to_string());
        }
        checked += 1;
    }

    assert!(
        wrong.is_empty(),
        "{} of {checked} rows differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!(checked, 96);
}
