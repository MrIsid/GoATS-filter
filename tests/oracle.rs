//! Compares the Rust port with the original C filters on random seeds.
//! Run with: cargo test --release --features c-oracle
#![cfg(feature = "c-oracle")]

use std::ffi::CString;
use std::os::raw::{c_char, c_int};

use goats::cubiomes::Pos;
use goats::filter::{Filter, SeedInfo};
use goats::logic::{biome_filter, structure_filter, BiomeResult, Generators};

extern "C" {
    fn goats_oracle(code: *const c_char, seed: i64, out: *mut c_int, written: *mut c_int) -> c_int;
}

fn put(out: &mut Vec<i32>, list: &[Pos]) {
    out.push(list.len() as i32);
    for pos in list {
        out.extend([pos.x, pos.z]);
    }
}

fn flatten(info: &SeedInfo, filter: &Filter) -> Vec<i32> {
    let mut out = Vec::new();
    put(&mut out, info.fortresses.as_slice());
    put(&mut out, info.bastions.as_slice());
    put(&mut out, info.villages.as_slice());
    put(&mut out, info.jungle_temples.as_slice());
    put(&mut out, info.ruined_portal.as_slice());
    put(&mut out, info.buried_treasures.as_slice());
    put(&mut out, info.lava_pools.as_slice());
    put(&mut out, info.shipwrecks.as_slice());
    put(&mut out, info.magma_ravines.as_slice());
    put(&mut out, info.desert_temples.as_slice());
    if filter.buried_treasure && filter.check_bt_loot {
        let l = info.bt_loot;
        out.extend([l.iron, l.gold, l.tnt, l.emerald, l.diamond, l.food]);
    }
    if filter.spawn_point {
        out.extend([info.spawn_point.x, info.spawn_point.z]);
    }
    out
}

/// Result code (0 structure fail, 1 biome fail, 2 structure seed fail, 3 pass) and seed info on a pass.
fn rust_eval(filter: &Filter, gens: &mut Generators, seed: i64) -> (i32, Vec<i32>) {
    let mut info = SeedInfo::default();
    if !structure_filter(seed & 0xFFFF_FFFF_FFFF, &mut info, filter) {
        return (0, vec![]);
    }
    match biome_filter(seed, &mut info, filter, gens) {
        BiomeResult::Fail => (1, vec![]),
        BiomeResult::FailStructureSeed => (2, vec![]),
        BiomeResult::Pass => (3, flatten(&info, filter)),
    }
}

fn c_eval(code: &CString, seed: i64) -> (i32, Vec<i32>) {
    let mut out = [0 as c_int; 256];
    let mut written = 0;
    let result = unsafe { goats_oracle(code.as_ptr(), seed, out.as_mut_ptr(), &mut written) };
    (result, out[..written as usize].to_vec())
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
}

/// Filter code sections after "version seeds info", in the order config.py writes them.
#[derive(Default)]
struct Sections {
    bastion: &'static str,
    fortress: &'static str,
    stronghold: &'static str,
    village: &'static str,
    ruined_portal: &'static str,
    lava_pool: &'static str,
    buried_treasure: &'static str,
    spawn: &'static str,
    end_towers: &'static str,
    shipwreck: &'static str,
    magma_ravine: &'static str,
    jungle_temple: &'static str,
    desert_temple: &'static str,
    end_cage: &'static str,
}

impl Sections {
    fn code(&self, version: i32) -> String {
        let sections = [
            self.bastion,
            self.fortress,
            self.stronghold,
            self.village,
            self.ruined_portal,
            self.lava_pool,
            self.buried_treasure,
            self.spawn,
            self.end_towers,
            self.shipwreck,
            self.magma_ravine,
            self.jungle_temple,
            self.desert_temple,
            self.end_cage,
        ];
        let body: Vec<String> = sections
            .iter()
            .map(|s| if s.is_empty() { "0".into() } else { format!("1 {s}") })
            .collect();
        format!("{version} 1 1 {}", body.join(" "))
    }
}

/// Compares both implementations on random seeds until enough reach each stage.
/// Returns (seeds compared, structure passes, full passes).
fn compare(
    name: &str,
    sections: &Sections,
    version: i32,
    structure_passes_wanted: u32,
    uppers: u32,
) -> (u32, u32, u32) {
    let code = sections.code(version);
    let filter = Filter::parse(&code).unwrap();
    let c_code = CString::new(code.clone()).unwrap();
    let mut gens = Generators::new(filter.mc_version);
    let mut rng = Rng(version as u64 * 1000 + name.len() as u64);
    let (mut compared, mut structure_passes, mut passes) = (0, 0, 0);

    for _ in 0..3_000_000 {
        if structure_passes >= structure_passes_wanted {
            break;
        }
        let base = rng.next() as i64;
        let first = rust_eval(&filter, &mut gens, base);
        assert_eq!(first, c_eval(&c_code, base), "{name}: code '{code}' seed {base}");
        compared += 1;
        if first.0 == 0 {
            continue;
        }
        structure_passes += 1;
        passes += (first.0 == 3) as u32;

        for _ in 0..uppers {
            let seed = (base & 0xFFFF_FFFF_FFFF) | ((rng.next() >> 48) << 48) as i64;
            let result = rust_eval(&filter, &mut gens, seed);
            assert_eq!(result, c_eval(&c_code, seed), "{name}: code '{code}' seed {seed}");
            compared += 1;
            passes += (result.0 == 3) as u32;
        }
    }

    println!("{name} 1.{version}: compared {compared}, structure passes {structure_passes}, full passes {passes}");
    assert!(
        structure_passes > 0,
        "{name} 1.{version}: no seed reached the biome stage"
    );
    (compared, structure_passes, passes)
}

fn check(name: &str, sections: Sections, versions: &[i32], structure_passes_wanted: u32, uppers: u32) {
    let mut passes = 0;
    for &version in versions {
        passes += compare(name, &sections, version, structure_passes_wanted, uppers).2;
    }
    assert!(passes > 0, "{name}: no seed passed, so the pass path was not compared");
}

// All tests share the oracle's static state, so they run from one test function.
#[test]
fn rust_port_matches_the_c_filters() {
    check(
        "bastion",
        Sections {
            bastion: "8 6 15",
            ..Default::default()
        },
        &[16, 17, 19, 20, 21],
        40,
        3,
    );
    check(
        "bastion+fortress",
        Sections {
            bastion: "10 15 15",
            fortress: "10 0 15",
            ..Default::default()
        },
        &[16, 20, 21],
        40,
        3,
    );
    check(
        "double spawner",
        Sections {
            fortress: "12 1 15",
            ..Default::default()
        },
        &[12, 16, 20, 21],
        15,
        2,
    );
    check(
        "fsg stronghold",
        Sections {
            fortress: "10 0 15",
            stronghold: "1 400 0",
            ..Default::default()
        },
        &[15, 16, 20, 21],
        30,
        4,
    );
    check(
        "fsg stronghold ocean",
        Sections {
            stronghold: "1 500 1",
            ..Default::default()
        },
        &[16],
        30,
        6,
    );
    check(
        "close stronghold",
        Sections {
            stronghold: "0 1400 0",
            ..Default::default()
        },
        &[8, 12, 16, 18, 20, 21],
        60,
        1,
    );
    check(
        "close stronghold ocean",
        Sections {
            stronghold: "0 1800 1",
            ..Default::default()
        },
        &[16],
        120,
        1,
    );
    check(
        "village",
        Sections {
            village: "12 31 15",
            ..Default::default()
        },
        &[8, 13, 16, 18, 20, 21],
        40,
        4,
    );
    check(
        "village biomes",
        Sections {
            village: "16 20 5",
            ..Default::default()
        },
        &[14, 16, 20, 21],
        40,
        4,
    );
    check(
        "ruined portal",
        Sections {
            ruined_portal: "8 1 0 0 0 0 0",
            ..Default::default()
        },
        &[16, 17, 18, 20, 21],
        40,
        4,
    );
    // 1.21 loot is left out: the Rust filters follow the game's chests there (tests/chests.rs), the C code does not.
    check(
        "ruined portal loot",
        Sections {
            ruined_portal: "10 0 1 1 1 1 0",
            ..Default::default()
        },
        &[16, 17, 18, 19, 20],
        40,
        6,
    );
    check(
        "ruined portal looting",
        Sections {
            ruined_portal: "12 0 0 0 0 0 1",
            ..Default::default()
        },
        &[16, 20],
        30,
        6,
    );
    check(
        "lava pool",
        Sections {
            lava_pool: "6 1",
            ..Default::default()
        },
        &[14, 16],
        150,
        0,
    );
    check(
        "buried treasure",
        Sections {
            buried_treasure: "4 6 1 3 0 0 0 0 0 0 15",
            ..Default::default()
        },
        &[13, 15, 16, 18, 20, 21],
        40,
        4,
    );
    check(
        "buried treasure loot",
        Sections {
            buried_treasure: "5 5 1 8 8 2 0 0 1 4 15",
            ..Default::default()
        },
        &[13, 14, 15, 16, 17, 18, 19, 20, 21],
        60,
        8,
    );
    check(
        "buried treasure quadrant",
        Sections {
            buried_treasure: "4 6 1 8 0 0 1 0 0 0 9",
            ..Default::default()
        },
        &[16, 20, 21],
        60,
        12,
    );
    check(
        "spawn estimate",
        Sections {
            spawn: "150 0",
            ..Default::default()
        },
        &[12, 16, 18, 20, 21],
        150,
        0,
    );
    check(
        "spawn accurate",
        Sections {
            spawn: "200 1",
            ..Default::default()
        },
        &[16, 20, 21],
        40,
        0,
    );
    check(
        "end towers",
        Sections {
            end_towers: "3 992",
            ..Default::default()
        },
        &[9, 16, 20, 21],
        300,
        0,
    );
    check(
        "end towers front",
        Sections {
            end_towers: "2 31",
            ..Default::default()
        },
        &[16],
        300,
        0,
    );
    check(
        "end towers back",
        Sections {
            end_towers: "1 1023",
            ..Default::default()
        },
        &[16],
        300,
        0,
    );
    check(
        "shipwreck",
        Sections {
            shipwreck: "10 7 0 0 0 0 0 0 0 15",
            ..Default::default()
        },
        &[13, 16, 18, 20, 21],
        40,
        4,
    );
    check(
        "shipwreck type",
        Sections {
            shipwreck: "12 5 0 0 0 0 0 0 0 15",
            ..Default::default()
        },
        &[13, 16, 20, 21],
        40,
        4,
    );
    // 1.18+ shipwreck loot is left out: the C code reads ship rotations before rolling them there.
    check(
        "shipwreck treasure",
        Sections {
            shipwreck: "14 7 4 0 2 0 0 0 0 15",
            ..Default::default()
        },
        &[13, 15, 16, 17],
        60,
        4,
    );
    check(
        "shipwreck food",
        Sections {
            shipwreck: "14 7 0 0 0 0 4 8 0 15",
            ..Default::default()
        },
        &[13, 16, 17],
        60,
        4,
    );
    check(
        "shipwreck both",
        Sections {
            shipwreck: "16 7 2 1 0 0 0 0 1 15",
            ..Default::default()
        },
        &[14, 16],
        60,
        4,
    );
    check(
        "magma ravine",
        Sections {
            magma_ravine: "8 15",
            ..Default::default()
        },
        &[13, 16, 17],
        60,
        6,
    );
    check(
        "jungle temple",
        Sections {
            jungle_temple: "20 15",
            ..Default::default()
        },
        &[8, 13, 16, 18, 20, 21],
        40,
        6,
    );
    check(
        "desert temple",
        Sections {
            desert_temple: "20 0 0 0 0 0 0 15",
            ..Default::default()
        },
        &[8, 13, 16, 18, 20, 21],
        40,
        6,
    );
    check(
        "desert temple loot",
        Sections {
            desert_temple: "24 3 4 0 2 6 0 15",
            ..Default::default()
        },
        &[8, 13, 15, 16, 17, 18, 19, 20],
        60,
        6,
    );
    check(
        "desert temple apple",
        Sections {
            desert_temple: "24 0 0 1 0 0 1 15",
            ..Default::default()
        },
        &[16, 20, 21],
        15,
        4,
    );
    check(
        "end cage",
        Sections {
            end_cage: "3",
            ..Default::default()
        },
        &[9, 13, 16, 20, 21],
        30,
        0,
    );
    check(
        "combined",
        Sections {
            village: "20 31 15",
            buried_treasure: "8 8 1 8 0 0 0 0 0 0 15",
            shipwreck: "20 7 0 0 0 0 0 0 0 15",
            spawn: "1000 0",
            end_towers: "3 1023",
            ..Default::default()
        },
        &[16, 18, 20, 21],
        40,
        30,
    );
    check(
        "nether",
        Sections {
            bastion: "12 15 15",
            fortress: "12 0 15",
            ruined_portal: "12 0 0 0 0 0 0",
            ..Default::default()
        },
        &[16, 20, 21],
        30,
        4,
    );
}
