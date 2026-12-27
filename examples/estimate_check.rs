//! Compares the estimated time of searches with how long they really take.
//! cargo run --release --example estimate_check [seconds per search] [part of the names to check]

use goats::cubiomes::mc;
use goats::estimate::{estimate, Estimate};
use goats::filter::{BtLoot, DtLootRequirements, Filter, RpLootRequirements, ShipLootRequirements};
use goats::search::{run_with, Control};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const ALL: i32 = 0b1111;

fn on(mc_version: i32) -> Filter {
    Filter {
        mc_version,
        ..Default::default()
    }
}

fn treasure(f: Filter, range: i32, bt_minimum: i32, loot: BtLoot) -> Filter {
    Filter {
        buried_treasure: true,
        bt_range: range,
        bt_exclude_range: range,
        bt_minimum,
        bt_maximum: 8,
        bt_quadrants: ALL,
        check_bt_loot: loot != BtLoot::default(),
        bt_loot: loot,
        ..f
    }
}

fn ship(f: Filter, range: i32, ship_types: i32, loot: ShipLootRequirements) -> Filter {
    Filter {
        shipwreck: true,
        ship_range: range,
        ship_types,
        ship_quadrants: ALL,
        check_ship_loot: loot != ShipLootRequirements::default(),
        ship_loot: loot,
        ..f
    }
}

fn village(f: Filter, range: i32) -> Filter {
    Filter {
        village: true,
        village_range: range,
        village_biome_code: 0b11111,
        village_quadrants: ALL,
        ..f
    }
}

fn temple(f: Filter, range: i32, loot: DtLootRequirements) -> Filter {
    Filter {
        desert_temple: true,
        dt_range: range,
        dt_quadrants: ALL,
        check_dt_loot: loot != DtLootRequirements::default(),
        dt_loot: loot,
        ..f
    }
}

fn portal(f: Filter, range: i32, loot: RpLootRequirements) -> Filter {
    Filter {
        ruined_portal: true,
        rp_range: range,
        check_rp_loot: loot != RpLootRequirements::default(),
        rp_loot: loot,
        ..f
    }
}

fn nether(f: Filter, range: i32) -> Filter {
    Filter {
        bastion: true,
        bast_range: range,
        bast_types: ALL,
        bast_quadrants: ALL,
        fortress: true,
        fort_range: range,
        fort_quadrants: ALL,
        ..f
    }
}

fn main() {
    let limit: u64 = std::env::args().nth(1).map_or(40, |text| text.parse().unwrap());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let (v16, v18, v21, v2111) = (mc::MC_1_16, mc::MC_1_18, mc::MC_1_21, mc::MC_1_21_11);
    let none = ShipLootRequirements::default();
    let diamonds = |diamond| ShipLootRequirements { diamond, ..none };
    let cases = [
        ("1.21.11 ship, 3 diamonds", ship(on(v2111), 16, 0b011, diamonds(3))),
        ("1.21.11 ship, 4 diamonds", ship(on(v2111), 20, 0b011, diamonds(4))),
        ("1.21.11 treasure, 4 diamonds, 8 TNT", {
            treasure(
                on(v2111),
                4,
                1,
                BtLoot {
                    diamond: 4,
                    tnt: 8,
                    ..Default::default()
                },
            )
        }),
        ("1.21 one treasure, 3 diamonds, no other within 16", {
            let loot = BtLoot {
                diamond: 3,
                ..Default::default()
            };
            Filter {
                bt_exclude_range: 16,
                bt_maximum: 1,
                ..treasure(village(on(v21), 3), 3, 1, loot)
            }
        }),
        ("1.21 three treasures", treasure(on(v21), 6, 3, BtLoot::default())),
        ("1.21 two treasures, 2 diamonds each", {
            treasure(
                on(v21),
                8,
                2,
                BtLoot {
                    diamond: 2,
                    ..Default::default()
                },
            )
        }),
        (
            "1.21.11 temple, 8 diamonds",
            temple(
                on(v2111),
                16,
                DtLootRequirements {
                    diamond: 8,
                    ..Default::default()
                },
            ),
        ),
        (
            "1.21.11 temple, 2 god apples",
            temple(
                on(v2111),
                24,
                DtLootRequirements {
                    god_apple: 2,
                    ..Default::default()
                },
            ),
        ),
        (
            "1.21 portal, looting 3",
            portal(
                on(v21),
                8,
                RpLootRequirements {
                    looting: 3,
                    ..Default::default()
                },
            ),
        ),
        (
            "1.21.11 village + temple + ship",
            temple(ship(village(on(v2111), 8), 12, 0b111, none), 12, Default::default()),
        ),
        (
            "1.21.11 village + ship 1 diamond",
            ship(village(on(v2111), 6), 8, 0b011, diamonds(1)),
        ),
        ("1.21 village + bastion + fortress", nether(village(on(v21), 4), 8)),
        (
            "1.18 village + portal looting 2",
            portal(
                village(on(v18), 5),
                6,
                RpLootRequirements {
                    looting: 2,
                    ..Default::default()
                },
            ),
        ),
        ("1.16 village + portal + treasure", {
            treasure(
                portal(village(on(v16), 4), 6, Default::default()),
                5,
                1,
                BtLoot {
                    iron: 8,
                    ..Default::default()
                },
            )
        }),
        (
            "1.16 ship, 2 diamonds + village",
            ship(village(on(v16), 5), 8, 0b011, diamonds(2)),
        ),
        (
            "1.16 bastion + fortress + temple",
            temple(nether(on(v16), 6), 6, Default::default()),
        ),
        ("1.21.11 spawn near origin + village", {
            Filter {
                spawn_point: true,
                sp_range: 16,
                sp_accuracy: false,
                ..village(on(v2111), 3)
            }
        }),
        ("1.21.11 stronghold within 1000 + village", {
            Filter {
                stronghold: true,
                sh_range_from_ref: 1000,
                ..village(on(v2111), 4)
            }
        }),
        ("1.21 end cage + village + ship", {
            Filter {
                end_cage: true,
                cage_limit: 60,
                ..ship(village(on(v21), 5), 6, 0b111, none)
            }
        }),
        (
            "slow: 1.21.11 village + ship 3 diamonds",
            ship(village(on(v2111), 6), 8, 0b011, diamonds(3)),
        ),
        ("slow: 1.21.11 village + temple 5 diamonds + ship 1 diamond", {
            let loot = DtLootRequirements {
                diamond: 5,
                ..Default::default()
            };
            ship(temple(village(on(v2111), 8), 12, loot), 10, 0b011, diamonds(1))
        }),
        ("slow: 1.21.11 nether + village + portal looting 3 + treasure", {
            let looting = RpLootRequirements {
                looting: 3,
                ..Default::default()
            };
            let loot = BtLoot {
                diamond: 1,
                ..Default::default()
            };
            treasure(portal(nether(village(on(v2111), 6), 8), 8, looting), 6, 1, loot)
        }),
        ("slow: 1.21 five treasures", treasure(on(v21), 6, 5, BtLoot::default())),
        (
            "slow: 1.16 ship, 3 diamonds + village",
            ship(village(on(v16), 5), 8, 0b011, diamonds(3)),
        ),
        (
            "slow: 1.21.11 ship, 4 diamonds, wide",
            ship(on(v2111), 24, 0b011, diamonds(4)),
        ),
    ];

    println!("| Search | Estimated, s | Real, s | Finds | Estimated / real |");
    println!("|---|---|---|---|---|");
    let wanted = std::env::args().nth(2).unwrap_or_default();
    for (name, filter) in cases.into_iter().filter(|case| case.0.contains(&wanted)) {
        let start = Instant::now();
        let guess = estimate(&filter, threads, &AtomicBool::new(false)).unwrap();
        let took = start.elapsed().as_secs_f64();

        let control = Control {
            background: true,
            ..Default::default()
        };
        let found = AtomicU64::new(0);
        let start = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let endless = Filter {
                    seed_requirement: u64::MAX,
                    ..filter.clone()
                };
                run_with(&endless, threads, 99, &control, |_, _| {
                    found.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                })
            });
            while start.elapsed() < Duration::from_secs(limit) && found.load(Ordering::Relaxed) < 400 {
                std::thread::sleep(Duration::from_millis(5));
            }
            control.stop.store(true, Ordering::Relaxed);
        });
        let finds = found.into_inner();
        let real = start.elapsed().as_secs_f64() / finds as f64;
        match guess {
            Estimate::Every { seconds, spread, .. } => println!(
                "| {name} | {seconds:.4} ±{:.0}% (in {took:.1} s) | {real:.4} | {finds} | {:.2} |",
                100.0 * spread,
                seconds / real
            ),
            other => println!("| {name} | {other:?} | {real:.4} | {finds} | |"),
        }
    }
}
