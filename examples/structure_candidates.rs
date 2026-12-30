//! Prints every position near the origin where a structure can attempt to generate,
//! as "seed kind x z" lines for tools/mc-reference/structure_probe.py.
//!
//! Usage: cargo run --release --example structure_candidates -- VERSION SEED...

use goats::cubiomes::{structure, structure_pos};
use goats::filter::Filter;
use goats::filters::buried_treasure::bt_at_chunk;

const REGION_STRUCTURES: [(&str, i32); 7] = [
    ("village", structure::VILLAGE),
    ("desert_pyramid", structure::DESERT_PYRAMID),
    ("jungle_pyramid", structure::JUNGLE_PYRAMID),
    ("shipwreck", structure::SHIPWRECK),
    ("ruined_portal", structure::RUINED_PORTAL),
    ("bastion_remnant", structure::BASTION),
    ("fortress", structure::FORTRESS),
];

fn main() {
    let mut args = std::env::args().skip(1);
    let version = args.next().expect("version");
    let mc_version = Filter::parse(&format!("{version} 1 0")).expect("version").mc_version;

    for seed in args {
        let seed: i64 = seed.parse().expect("seed");
        for (name, id) in REGION_STRUCTURES {
            for reg_x in -1..=0 {
                for reg_z in -1..=0 {
                    if let Some(pos) = structure_pos(id, mc_version, seed, reg_x, reg_z) {
                        println!("{seed}\t{name}\t{}\t{}", pos.x, pos.z);
                    }
                }
            }
        }
        for chunk_x in -16..16 {
            for chunk_z in -16..16 {
                if bt_at_chunk(seed, chunk_x, chunk_z) {
                    println!("{seed}\tburied_treasure\t{}\t{}", chunk_x * 16 + 9, chunk_z * 16 + 9);
                }
            }
        }
    }
}
