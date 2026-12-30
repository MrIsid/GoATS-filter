//! End-to-end check of the search loop and its output files.

use goats::cubiomes::{mc, Generator, Pos};
use goats::filter::{BtLoot, Filter, SeedInfo, ShipLootRequirements};
use goats::filters::buried_treasure::worlds_without_loot;
use goats::filters::shipwreck::ship_layout;
use goats::logic::{biome_filter, loot_filter, structure_filter, structure_seed_filter, BiomeResult, Generators};
use goats::loot;
use goats::search;

#[test]
fn finds_the_requested_number_of_valid_seeds() {
    // 1.20, 5 seeds, with seed info: a buried treasure within 4 chunks holding 10 iron and 1 diamond.
    let filter = Filter::parse("20 5 1 0 0 0 0 0 0 1 4 4 1 8 10 0 0 0 1 0 15 0 0 0 0 0 0 0").unwrap();
    let (mut seeds, mut seed_info) = (Vec::new(), Vec::new());

    let stats = search::run(&filter, 3, 7, &mut seeds, &mut seed_info);
    assert_eq!(stats.found, 5);
    assert!(stats.checked >= 5 && stats.exhausted >= 5);

    let seeds = String::from_utf8(seeds).unwrap();
    let seed_info = String::from_utf8(seed_info).unwrap();
    assert_eq!(seeds.lines().count(), 5);
    assert_eq!(seed_info.matches("SEED\n").count(), 5);
    assert_eq!(seed_info.matches("BT\n").count(), 5);

    let mut gens = Generators::new(filter.mc_version);
    for line in seeds.lines() {
        let (seed, details) = line.split_once("  |  ").expect("loot details");
        let seed: i64 = seed.parse().unwrap();

        let mut info = SeedInfo::default();
        assert!(structure_filter(seed & 0xFFFF_FFFF_FFFF, &mut info, &filter));
        assert_eq!(biome_filter(seed, &mut info, &filter, &mut gens), BiomeResult::Pass);

        let bt = info.buried_treasures.as_slice()[0];
        let l = info.bt_loot;
        assert!(l.iron >= 10 && l.diamond >= 1);
        let expected = format!(
            "BT({},{}): Fe={} Au={} Dia={} Em={} TNT={} Fish={}",
            bt.x, bt.z, l.iron, l.gold, l.diamond, l.emerald, l.tnt, l.food
        );
        assert_eq!(details, expected);
        assert!(seed_info.contains(&format!("SEED\n{seed}\nBT\n{} {}\n", bt.x, bt.z)));
    }
}

#[test]
fn a_fixed_rng_seed_repeats_the_search_on_one_thread() {
    let filter = Filter::parse("16 3 0 0 0 0 1 12 31 15").unwrap();
    let run = || {
        let mut seeds = Vec::new();
        search::run(&filter, 1, 99, &mut seeds, std::io::sink());
        seeds
    };
    let first = run();
    assert_eq!(first, run());
    assert_eq!(String::from_utf8(first).unwrap().lines().count(), 3);
}

/// The shipwreck loot is checked before the biomes; the result must be that of looking at the
/// chests of the ships that the world really has.
#[test]
fn shipwreck_loot_before_biomes_accepts_the_same_seeds() {
    let filter = Filter {
        mc_version: mc::MC_1_21_11,
        shipwreck: true,
        ship_range: 16,
        ship_types: 0b111,
        ship_quadrants: 0b1111,
        check_ship_loot: true,
        ship_loot: ShipLootRequirements {
            iron: 4,
            diamond: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut gens = Generators::new(filter.mc_version);
    let mut overworld = Generator::new(filter.mc_version);
    let (mut seed, mut passed) = (1i64, 0);

    for _ in 0..20_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let lower48 = seed & 0xFFFF_FFFF_FFFF;
        let mut info = SeedInfo::default();
        if !structure_filter(lower48, &mut info, &filter) {
            continue;
        }
        overworld.apply_overworld(seed);
        let has_loot = |pos: &&Pos| {
            let chests = loot::shipwreck_chests(seed, **pos, filter.mc_version, &overworld);
            let has = |item| loot::count(&chests, item);
            has("iron_ingot") + has("iron_nugget") / 9 >= 4 && has("diamond") >= 1
        };
        let ships = info.shipwrecks;
        let expected: Vec<_> = ships.as_slice().iter().filter(has_loot).map(|p| (p.x, p.z)).collect();

        let mut found = info;
        let accepted = biome_filter(seed, &mut found, &filter, &mut gens) == BiomeResult::Pass;
        assert_eq!(accepted, !expected.is_empty(), "{seed}");
        if accepted {
            let found: Vec<_> = found.shipwrecks.as_slice().iter().map(|p| (p.x, p.z)).collect();
            assert_eq!(found, expected, "{seed}");
            assert!(structure_seed_filter(lower48, &mut info, &filter, &mut gens), "{seed}");
            // Only the ships without a treasure chest are dropped for the whole structure seed.
            let kinds = info.shipwrecks.as_slice().iter().map(|&pos| ship_layout(seed, pos).1);
            assert!(kinds.into_iter().all(|kind| ![2, 5, 8].contains(&kind)), "{seed}");
            passed += 1;
        }
    }
    assert!(passed >= 100, "{passed}");
}

/// Which End towers a world has is known from its structure seed: no world seed may be spent on the wrong ones.
#[test]
fn wrong_end_towers_drop_the_whole_structure_seed() {
    let filter = Filter {
        mc_version: mc::MC_1_21_11,
        end_towers: true,
        zero_direction: 0b01,
        zero_towers: 0b1,
        ..Default::default()
    };
    let mut gens = Generators::new(filter.mc_version);
    let mut kept = 0;
    for lower48 in 0..200i64 {
        let whole = structure_seed_filter(lower48, &mut SeedInfo::default(), &filter, &mut gens);
        for upper16 in [0, 1, 0x7FFF, -1] {
            let seed = lower48 | upper16 << 48;
            let one = biome_filter(seed, &mut SeedInfo::default(), &filter, &mut gens) == BiomeResult::Pass;
            assert_eq!(whole, one, "{seed}");
        }
        kept += i32::from(whole);
    }
    assert!(kept > 0 && kept < 200, "{kept}");
}

/// Skipping world seeds by their treasure chests must stop at every one that has the loot.
#[test]
fn no_world_seed_with_the_treasure_is_skipped() {
    let filter = Filter {
        mc_version: mc::MC_1_21_11,
        buried_treasure: true,
        bt_range: 6,
        bt_exclude_range: 6,
        bt_minimum: 1,
        bt_maximum: 8,
        bt_quadrants: 0b1111,
        check_bt_loot: true,
        bt_loot: BtLoot {
            iron: 18,
            diamond: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    let (first, count) = (0xFF00u32, 3000);
    let (mut several, mut hits) = (0, 0);
    for i in 0..100i64 {
        let lower48 = i.wrapping_mul(6364136223846793005) & 0xFFFF_FFFF_FFFF;
        let mut info = SeedInfo::default();
        if !structure_filter(lower48, &mut info, &filter) {
            continue;
        }
        several += i32::from(info.buried_treasures.len() > 1);
        let world = |n: u32| lower48 | i64::from((first + n) & 0xFFFF) << 48;
        let expected: Vec<u32> = (0..count)
            .filter(|&n| loot_filter(world(n), &mut info.clone(), &filter))
            .collect();

        let mut found = Vec::new();
        let mut n = 0;
        loop {
            n += worlds_without_loot(lower48, &info, &filter, first + n, count - n);
            if n >= count {
                break;
            }
            found.push(n);
            n += 1;
        }
        assert_eq!(found, expected, "{lower48}");
        hits += found.len();
    }
    assert!(several > 10 && hits > 100, "{several} {hits}");
}
