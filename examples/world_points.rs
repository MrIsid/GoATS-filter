//! Prints the model's world spawn and first three strongholds as "seed kind x z" lines,
//! for comparison with tools/mc-reference/world_probe.py.
//!
//! Usage: cargo run --release --example world_points -- VERSION SEED...

use goats::cubiomes::{Generator, Strongholds};
use goats::filter::Filter;

fn main() {
    let mut args = std::env::args().skip(1);
    let version = args.next().expect("version");
    let mc_version = Filter::parse(&format!("{version} 1 0")).expect("version").mc_version;

    for seed in args {
        let seed: i64 = seed.parse().expect("seed");
        let mut generator = Generator::new(mc_version);
        generator.apply_overworld(seed);
        let spawn = generator.spawn();
        println!("{seed}\tspawn\t{}\t{}", spawn.x, spawn.z);
        let est = generator.estimate_spawn();
        println!("{seed}\tspawn_estimate\t{}\t{}", est.x, est.z);
        let mut strongholds = Strongholds::new(mc_version, seed);
        for _ in 0..3 {
            if let Some(pos) = strongholds.next(&generator) {
                println!("{seed}\tstronghold\t{}\t{}", pos.x, pos.z);
            }
        }
    }
}
