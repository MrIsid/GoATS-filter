//! The multithreaded random search.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::filter::{Filter, SeedInfo};
use crate::logic::{biome_filter, structure_filter, BiomeResult, Generators};
use crate::rng::MASK48;
use crate::seedinfo::write_seed_info;

/// How many world seeds to try on one structure seed before giving up on it.
const BIOME_FAIL_LIMIT: u32 = 100;

/// xoshiro256** seeded through splitmix64; one independent stream per thread.
struct SeedSource([u64; 4]);

impl SeedSource {
    fn new(mut state: u64) -> Self {
        let mut next = || {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            z ^ (z >> 31)
        };
        SeedSource([next(), next(), next(), next()])
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        result
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Seeds that passed every filter.
    pub found: u64,
    /// Seeds run through the filters.
    pub checked: u64,
    /// Seeds ruled out, counting the 65536 sister seeds of each rejected structure seed.
    pub exhausted: u64,
}

struct Output<S, I> {
    seeds: S,
    seed_info: I,
    found: u64,
}

/// Runs the search on "threads" threads until the filter's seed requirement is met.
/// Found seeds go to "seeds"; their details go to "seed_info" when the filter asks for them.
pub fn run<S: Write + Send, I: Write + Send>(
    filter: &Filter,
    threads: usize,
    base_seed: u64,
    seeds: S,
    seed_info: I,
) -> Stats {
    let output = Mutex::new(Output {
        seeds,
        seed_info,
        found: 0,
    });
    let done = AtomicBool::new(filter.seed_requirement == 0);
    let checked = AtomicU64::new(0);
    let exhausted = AtomicU64::new(0);

    std::thread::scope(|scope| {
        for thread in 0..threads.max(1) {
            let (output, done, checked, exhausted) = (&output, &done, &checked, &exhausted);
            scope.spawn(move || {
                let (c, e) = worker(
                    filter,
                    SeedSource::new(base_seed.wrapping_add(thread as u64)),
                    output,
                    done,
                );
                checked.fetch_add(c, Ordering::Relaxed);
                exhausted.fetch_add(e, Ordering::Relaxed);
            });
        }
    });

    let found = output.into_inner().unwrap().found;
    Stats {
        found,
        checked: checked.into_inner(),
        exhausted: exhausted.into_inner(),
    }
}

fn worker<S: Write, I: Write>(
    filter: &Filter,
    mut source: SeedSource,
    output: &Mutex<Output<S, I>>,
    done: &AtomicBool,
) -> (u64, u64) {
    let mut gens = Generators::new(filter.mc_version);
    let mut info = SeedInfo::default();
    let mut structure_seed = None;
    let mut biome_fails = 0;
    let (mut checked, mut exhausted) = (0u64, 0u64);

    while !done.load(Ordering::Relaxed) {
        let random = source.next();
        checked += 1;

        let lower48 = match structure_seed {
            Some(lower48) => lower48,
            None => {
                let lower48 = (random & MASK48) as i64;
                info = SeedInfo::default();
                if !structure_filter(lower48, &mut info, filter) {
                    exhausted += 65536;
                    continue;
                }
                structure_seed = Some(lower48);
                biome_fails = 0;
                lower48
            }
        };

        // Keep the structure seed and try a new upper 16 bits.
        let seed = lower48 | ((random >> 48) << 48) as i64;

        // The biome checks narrow down the lists, so they work on a copy.
        let mut seed_result = info;

        match biome_filter(seed, &mut seed_result, filter, &mut gens) {
            BiomeResult::Pass => {
                let mut out = output.lock().unwrap();
                if out.found >= filter.seed_requirement {
                    checked -= 1;
                    break;
                }
                // Nobody is reading the results any more (closed pipe, full disk): stop searching.
                if print_seed(&mut out, seed, &seed_result, filter).is_err() {
                    done.store(true, Ordering::Relaxed);
                    break;
                }
                out.found += 1;
                if out.found >= filter.seed_requirement {
                    done.store(true, Ordering::Relaxed);
                }
                drop(out);
                exhausted += 1;
                structure_seed = None;
            }
            BiomeResult::Fail => {
                exhausted += 1;
                biome_fails += 1;
                if biome_fails > BIOME_FAIL_LIMIT {
                    exhausted += 65536 - biome_fails as u64;
                    structure_seed = None;
                }
            }
            BiomeResult::FailStructureSeed => {
                exhausted += 65536 - biome_fails as u64;
                structure_seed = None;
            }
        }
    }

    (checked, exhausted)
}

fn print_seed<S: Write, I: Write>(
    out: &mut Output<S, I>,
    seed: i64,
    info: &SeedInfo,
    filter: &Filter,
) -> std::io::Result<()> {
    let mut line = seed.to_string();
    if filter.buried_treasure && filter.check_bt_loot {
        if let Some(bt) = info.buried_treasures.as_slice().first() {
            let l = info.bt_loot;
            line += &format!(
                "  |  BT({},{}): Fe={} Au={} Dia={} Em={} TNT={} Fish={}",
                bt.x, bt.z, l.iron, l.gold, l.diamond, l.emerald, l.tnt, l.food
            );
        }
    }
    writeln!(out.seeds, "{line}")?;
    out.seeds.flush()?;

    if filter.output_seed_info {
        write_seed_info(&mut out.seed_info, seed, info, filter)?;
    }
    Ok(())
}
