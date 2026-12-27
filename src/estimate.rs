//! How long a search is likely to take.
//!
//! A search tries structure seeds (the lower 48 bits) and, for each that has the wanted structures
//! in place, world seeds. The expected number of finds per structure seed is the product of:
//!
//! 1. The chance that the structures are in place. Each kind of structure is placed with random
//!    numbers of its own, so the kinds are tried separately and their chances multiplied.
//! 2. The chance that the biomes suit them. One climate decides over all of them, so they are tried
//!    together, on world seeds.
//! 3. The chance that the chests hold the loot, calculated from the loot tables (from 1.21 on).
//!
//! The number of structure seeds per second is measured with the search itself.

use crate::cubiomes::{mc, structure, Generator, Pos};
use crate::filter::{within_chunks, Filter, List, SeedInfo};
use crate::filters::{desert_temple, ruined_portal, shipwreck};
use crate::logic::{biome_filter, structure_filter, BiomeResult, Generators};
use crate::rng::{JavaRng, MASK48};
use crate::search::{run_with, Control, SeedSource, BIOME_FAIL_LIMIT};
use crate::{loot, odds};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Estimate {
    /// The average time between two finds, in seconds, and the average number of seeds checked for one.
    /// "spread" is the standard error of the time, relative to it.
    Every { seconds: f64, seeds: f64, spread: f64 },
    /// Nothing was found while sampling: one find takes longer than this many seconds.
    Over { seconds: f64 },
    /// The loot tables cannot give what is asked for.
    Never,
}

/// How long each of the steps may take.
const STEP: Duration = Duration::from_millis(700);
/// Samples after which a step is exact enough.
const ENOUGH: usize = 4000;

/// A chance from samples: the share of passes and its relative standard error.
struct Share {
    chance: f64,
    variance: f64,
    seen: bool,
}

/// Parts of a filter that depend on the same random numbers.
#[derive(Clone, Copy)]
enum Part {
    /// Bastions and fortresses share their places; the stronghold check looks at the fortress.
    Nether,
    Village,
    Portal,
    Treasure,
    Shipwreck,
    /// Before 1.13 both temples share their places.
    Temples,
    Ravine,
    EndCage,
}

impl Part {
    const ALL: [Part; 8] = [
        Part::Nether,
        Part::Village,
        Part::Portal,
        Part::Treasure,
        Part::Shipwreck,
        Part::Temples,
        Part::Ravine,
        Part::EndCage,
    ];

    /// The filter with only this part, if it is on.
    fn of(self, f: &Filter) -> Option<Filter> {
        let mut alone = Filter {
            bastion: false,
            fortress: false,
            stronghold: false,
            village: false,
            ruined_portal: false,
            buried_treasure: false,
            shipwreck: false,
            jungle_temple: false,
            desert_temple: false,
            magma_ravine: false,
            end_cage: false,
            ..f.clone()
        };
        let on = match self {
            Part::Nether => {
                (alone.bastion, alone.fortress, alone.stronghold) = (f.bastion, f.fortress, f.stronghold);
                f.bastion || f.fortress || f.stronghold && f.fsg_stronghold
            }
            Part::Village => {
                alone.village = f.village;
                f.village
            }
            Part::Portal => {
                alone.ruined_portal = f.ruined_portal;
                f.ruined_portal
            }
            Part::Treasure => {
                alone.buried_treasure = f.buried_treasure;
                f.buried_treasure
            }
            Part::Shipwreck => {
                alone.shipwreck = f.shipwreck;
                f.shipwreck
            }
            Part::Temples => {
                (alone.jungle_temple, alone.desert_temple) = (f.jungle_temple, f.desert_temple);
                f.jungle_temple || f.desert_temple
            }
            Part::Ravine => {
                alone.magma_ravine = f.magma_ravine;
                f.magma_ravine
            }
            Part::EndCage => {
                alone.end_cage = f.end_cage;
                f.end_cage
            }
        };
        on.then_some(alone)
    }

    /// Copies the structures of this part.
    fn copy(self, from: &SeedInfo, to: &mut SeedInfo) {
        match self {
            Part::Nether => (to.bastions, to.fortresses) = (from.bastions, from.fortresses),
            Part::Village => to.villages = from.villages,
            Part::Portal => to.ruined_portal = from.ruined_portal,
            Part::Treasure => to.buried_treasures = from.buried_treasures,
            Part::Shipwreck => to.shipwrecks = from.shipwrecks,
            Part::Temples => (to.jungle_temples, to.desert_temples) = (from.jungle_temples, from.desert_temples),
            Part::Ravine => to.magma_ravines = from.magma_ravines,
            Part::EndCage => {}
        }
    }
}

/// The filter without its loot requirements.
fn without_loot(f: &Filter) -> Filter {
    let mut f = f.clone();
    if f.buried_treasure && f.check_bt_loot {
        // Only treasures with the loot count towards the maximum.
        f.bt_maximum = i32::MAX;
    }
    (f.check_bt_loot, f.check_rp_loot, f.check_ship_loot, f.check_dt_loot) = (false, false, false, false);
    f
}

/// Runs "work" on all threads until it is cancelled or the time is up.
fn on_threads(threads: usize, cancel: &AtomicBool, work: impl Fn(SeedSource, &dyn Fn() -> bool) + Sync) {
    let start = Instant::now();
    std::thread::scope(|scope| {
        for thread in 0..threads.max(1) {
            let work = &work;
            scope.spawn(move || {
                crate::priority::lower_current_thread();
                let go_on = || start.elapsed() < STEP && !cancel.load(Ordering::Relaxed);
                work(SeedSource::new(0x60a75 + thread as u64), &go_on);
            });
        }
    });
}

/// Tries one part alone: the share of structure seeds with it, and examples.
fn place(filter: &Filter, threads: usize, cancel: &AtomicBool) -> (Share, Vec<(i64, SeedInfo)>) {
    let tried = AtomicU64::new(0);
    let examples = Mutex::new(Vec::new());
    on_threads(threads, cancel, |mut source, go_on| {
        while go_on() && examples.lock().unwrap().len() < ENOUGH {
            // Whole batches only, or the share would lean towards passes.
            let mut passed = Vec::new();
            for _ in 0..1024 {
                let lower48 = (source.next() & MASK48) as i64;
                let mut info = SeedInfo::default();
                if structure_filter(lower48, &mut info, filter) {
                    passed.push((lower48, info));
                }
            }
            tried.fetch_add(1024, Ordering::Relaxed);
            examples.lock().unwrap().append(&mut passed);
        }
    });
    let examples = examples.into_inner().unwrap();
    let (tried, passes) = (tried.into_inner().max(1) as f64, examples.len());
    let share = Share {
        chance: passes.max(1) as f64 / tried,
        variance: 1.0 / passes.max(1) as f64,
        seen: passes > 0,
    };
    (share, examples)
}

/// The chance that a structure of each kind has the loot, 1 where nothing is asked for.
struct Loot {
    treasure: f64,
    ship: f64,
    temple: f64,
    portal: f64,
}

/// The share of random seeds that pass.
fn tried(threads: usize, cancel: &AtomicBool, passes: impl Fn(i64) -> bool + Sync) -> Share {
    let (tries, hits) = (AtomicU64::new(0), AtomicU64::new(0));
    on_threads(threads, cancel, |mut source, go_on| {
        while go_on() && hits.load(Ordering::Relaxed) < 10 * ENOUGH as u64 {
            let found = (0..1024).filter(|_| passes(source.next() as i64)).count();
            hits.fetch_add(found as u64, Ordering::Relaxed);
            tries.fetch_add(1024, Ordering::Relaxed);
        }
    });
    let hits = hits.into_inner();
    Share {
        chance: hits.max(1) as f64 / tries.into_inner().max(1) as f64,
        variance: 1.0 / hits.max(1) as f64,
        seen: hits > 0,
    }
}

impl Loot {
    /// Whether no loot is asked for.
    fn certain(&self) -> bool {
        self.treasure == 1.0 && self.ship == 1.0 && self.temple == 1.0 && self.portal == 1.0
    }

    /// Also returns the variance the sampled chances add, and whether each was seen at all.
    fn new(f: &Filter, threads: usize, cancel: &AtomicBool) -> (Self, f64, bool) {
        let v = f.mc_version;
        let (mut variance, mut seen) = (0.0, true);
        let mut sample = |passes: &(dyn Fn(i64) -> bool + Sync)| {
            let share = tried(threads, cancel, passes);
            variance += share.variance;
            seen &= share.seen;
            share.chance
        };
        // The old random numbers of neighbouring chunks are alike, so the place matters: any near the origin.
        let place = |seed: i64| {
            let mut rng = JavaRng::new(!seed);
            let mut chunk = || 16 * (rng.next_int(20) - 10);
            Pos { x: chunk(), z: chunk() }
        };
        let calculated = loot::supported(v);

        let mut loot = Loot {
            treasure: 1.0,
            ship: 1.0,
            temple: 1.0,
            portal: 1.0,
        };
        if f.buried_treasure && f.check_bt_loot {
            loot.treasure = odds::treasure(&f.bt_loot);
        }
        if f.shipwreck && f.check_ship_loot {
            let chance = odds::ship(&f.ship_loot, f.ship_types, v).filter(|_| calculated);
            loot.ship = chance.unwrap_or_else(|| {
                // Only among the allowed kinds of ship: the others are gone before the loot is checked.
                let kinds = shipwreck::TYPE_PIECES;
                let allowed = kinds
                    .iter()
                    .filter(|&&pieces| f.ship_types & (1 << pieces) != 0)
                    .count();
                let both = sample(&|seed| {
                    let mut info = SeedInfo::default();
                    info.shipwrecks.push(place(seed));
                    shipwreck::shipwreck_type(seed, &mut info, f.ship_types)
                        && shipwreck::shipwreck_loot(seed, &mut info, &f.ship_loot, v)
                });
                both * kinds.len() as f64 / allowed.max(1) as f64
            });
        }
        if f.desert_temple && f.check_dt_loot {
            let chance = odds::temple(&f.dt_loot, v).filter(|_| calculated);
            loot.temple = chance.unwrap_or_else(|| {
                sample(&|seed| {
                    let mut info = SeedInfo::default();
                    info.desert_temples.push(place(seed));
                    desert_temple::desert_temple_loot(seed, &mut info, &f.dt_loot, v)
                })
            });
        }
        if f.ruined_portal && f.check_rp_loot {
            let chance = odds::portal(&f.rp_loot, v).filter(|_| calculated);
            loot.portal = chance.unwrap_or_else(|| {
                sample(&|seed| {
                    let info = SeedInfo {
                        ruined_portal: Some(place(seed)),
                        ..Default::default()
                    };
                    ruined_portal::portal_loot(seed, &info, &f.rp_loot, v)
                })
            });
        }
        (loot, variance, seen)
    }

    /// The chance that enough of the structures of a seed have the loot. "outer" treasures with the
    /// loot are too far away to be wanted but count towards the maximum.
    fn of(&self, info: &SeedInfo, outer: i32, f: &Filter) -> f64 {
        // Written so that tiny chances are not rounded away.
        let any = |chance: f64, count: usize| -(count.max(1) as f64 * (-chance).ln_1p()).exp_m1();
        let mut chance = self.portal;
        if self.ship < 1.0 {
            chance *= any(self.ship, info.shipwrecks.len());
        }
        if self.temple < 1.0 {
            chance *= any(self.temple, info.desert_temples.len());
        }
        if self.treasure < 1.0 {
            let exactly = |n: i32, k: i32| {
                let ways: f64 = (0..k).map(|i| f64::from(n - i) / f64::from(i + 1)).product();
                ways * self.treasure.powi(k) * (1.0 - self.treasure).powi(n - k)
            };
            let near = info.buried_treasures.len() as i32;
            let mut total = 0.0;
            for k in f.bt_minimum.max(0)..=near.min(f.bt_maximum) {
                let far: f64 = (0..=outer.min(f.bt_maximum - k)).map(|k| exactly(outer, k)).sum();
                total += exactly(near, k) * far;
            }
            chance *= total;
        }
        chance
    }
}

/// Adds the positions that are not in the list yet.
fn join<const N: usize>(list: &mut List<Pos, N>, more: &List<Pos, N>) {
    for &pos in more.as_slice() {
        if !list.as_slice().iter().any(|has| has.x == pos.x && has.z == pos.z) {
            list.push(pos);
        }
    }
}

/// Treasures that generate outside the wanted range, for the seed the generator is set to.
fn outer_treasures(info: &SeedInfo, f: &Filter, overworld: &mut Generator) -> i32 {
    let far = info.buried_treasures.as_slice().iter();
    far.filter(|&&pos| !within_chunks(pos, f.bt_range))
        .filter(|&&pos| overworld.viable_structure_pos(structure::TREASURE, pos) != 0)
        .count() as i32
}

/// Estimates how long the search takes per find on this many threads. Takes a few seconds itself.
/// Returns nothing when cancelled.
pub fn estimate(filter: &Filter, threads: usize, cancel: &AtomicBool) -> Option<Estimate> {
    let (loot, mut variance, mut seen) = Loot::new(filter, threads, cancel);
    if loot.treasure * loot.ship * loot.temple * loot.portal == 0.0 {
        return Some(Estimate::Never);
    }
    let relaxed = without_loot(filter);

    let mut placed = 1.0;
    let mut parts = Vec::new();
    for part in Part::ALL {
        if let Some(alone) = part.of(&relaxed) {
            let (share, examples) = place(&alone, threads, cancel);
            placed *= share.chance;
            variance += share.variance;
            seen &= share.seen;
            parts.push((part, examples));
        }
    }

    // The expected finds of a structure seed whose structures are in place.
    let mut suited = 1.0;
    if seen {
        let sums = Mutex::new((0u64, 0.0, 0.0));
        on_threads(threads, cancel, |mut source, go_on| {
            let mut gens = Generators::new(filter.mc_version);
            while go_on() && sums.lock().unwrap().0 < 8 * ENOUGH as u64 {
                let mut lower48 = (source.next() & MASK48) as i64;
                let mut info = SeedInfo::default();
                for (part, examples) in &parts {
                    let (seed, example) = &examples[(source.next() % examples.len() as u64) as usize];
                    part.copy(example, &mut info);
                    // The biomes of the Nether depend on the structure seed.
                    if matches!(part, Part::Nether) {
                        lower48 = *seed;
                    }
                }
                // Before 1.18 a structure has the same loot in all world seeds of a structure seed.
                let fixed_loot = filter.mc_version < mc::MC_1_18;
                let limited = filter.buried_treasure && filter.check_bt_loot;
                // The logarithm of the chance that no world seed so far is a find.
                let mut missed = 0.0;
                let mut built: Option<(SeedInfo, i32)> = None;
                for _ in 0..=BIOME_FAIL_LIMIT {
                    let seed = lower48 | ((source.next() >> 48) << 48) as i64;
                    let mut result = info;
                    match biome_filter(seed, &mut result, &relaxed, &mut gens) {
                        BiomeResult::Pass => {
                            let outer = if limited {
                                outer_treasures(&info, filter, &mut gens.overworld)
                            } else {
                                0
                            };
                            if !fixed_loot {
                                missed += (-loot.of(&result, outer, filter)).ln_1p();
                                if missed < -7.0 {
                                    break;
                                }
                                continue;
                            }
                            // Another world seed only helps if it builds other structures.
                            let Some((all, least)) = &mut built else {
                                built = Some((result, outer));
                                if loot.certain() {
                                    break;
                                }
                                continue;
                            };
                            join(&mut all.buried_treasures, &result.buried_treasures);
                            join(&mut all.shipwrecks, &result.shipwrecks);
                            join(&mut all.desert_temples, &result.desert_temples);
                            *least = outer.min(*least);
                        }
                        BiomeResult::Fail => {}
                        BiomeResult::FailStructureSeed => break,
                    }
                }
                let found = match built {
                    Some((all, outer)) => loot.of(&all, outer, filter),
                    None => -f64::exp_m1(missed),
                };
                let mut sums = sums.lock().unwrap();
                (sums.0, sums.1, sums.2) = (sums.0 + 1, sums.1 + found, sums.2 + found * found);
            }
        });
        let (n, sum, squares) = sums.into_inner().unwrap();
        let n = n.max(1) as f64;
        seen = sum > 0.0;
        suited = if seen { sum / n } else { 1.0 / n };
        variance += if seen { squares / (sum * sum) } else { 1.0 };
    }

    // The search itself, for its speed and, if finds are common, for their rate.
    let control = Control {
        background: true,
        ..Default::default()
    };
    let endless = Filter {
        seed_requirement: u64::MAX,
        output_seed_info: false,
        ..filter.clone()
    };
    let start = Instant::now();
    let stats = std::thread::scope(|scope| {
        let search = scope.spawn(|| run_with(&endless, threads, 0x5eed, &control, |_, _| Ok(())));
        while start.elapsed() < STEP && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
        control.stop.store(true, Ordering::Relaxed);
        search.join().unwrap()
    });
    let time = start.elapsed().as_secs_f64();
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if stats.found >= 30 {
        let found = stats.found as f64;
        return Some(Estimate::Every {
            seconds: time / found,
            seeds: stats.checked as f64 / found,
            spread: found.sqrt().recip(),
        });
    }

    let structure_seeds = control.structure_seeds.into_inner().max(1) as f64;
    let needed = 1.0 / (placed * suited);
    let seconds = needed * time / structure_seeds;
    Some(if seen {
        Estimate::Every {
            seconds,
            seeds: needed * stats.checked as f64 / structure_seeds,
            spread: variance.sqrt(),
        }
    } else {
        Estimate::Over { seconds }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_chances_are_kept() {
        let loot = Loot {
            treasure: 1.0,
            ship: 1e-20,
            temple: 1.0,
            portal: 1.0,
        };
        let mut info = SeedInfo::default();
        info.shipwrecks.push(Pos { x: 0, z: 0 });
        info.shipwrecks.push(Pos { x: 160, z: 0 });
        let chance = loot.of(&info, 0, &Filter::default());
        assert!((chance / 2e-20 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn far_treasures_count_towards_the_maximum() {
        let loot = Loot {
            treasure: 0.5,
            ship: 1.0,
            temple: 1.0,
            portal: 1.0,
        };
        let f = Filter {
            bt_minimum: 1,
            bt_maximum: 1,
            ..Default::default()
        };
        let mut info = SeedInfo::default();
        info.buried_treasures.push(Pos { x: 9, z: 9 });
        assert_eq!(loot.of(&info, 0, &f), 0.5);
        // The two far ones must both lack the loot.
        assert_eq!(loot.of(&info, 2, &f), 0.125);
    }
}
