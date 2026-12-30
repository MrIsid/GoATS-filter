//! End-to-end check of the search loop and its output files.

use goats::filter::{Filter, SeedInfo};
use goats::logic::{biome_filter, structure_filter, BiomeResult, Generators};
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
