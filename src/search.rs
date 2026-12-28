//! The multithreaded random search.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::cubiomes::mc;
use crate::filter::{Filter, SeedInfo};
use crate::filters::buried_treasure::worlds_without_loot;
use crate::logic::{loot_filter, overworld_filter, structure_filter, structure_seed_filter, Generators};
use crate::odds;
use crate::rng::MASK48;
use crate::seedinfo::write_seed_info;

/// How many world seeds to try on one structure seed before giving up on it.
pub(crate) const BIOME_FAIL_LIMIT: u32 = 100;
/// World seeds that share a structure seed.
pub(crate) const WORLD_SEEDS: u32 = 65536;

/// xoshiro256** seeded through splitmix64; one independent stream per thread.
pub(crate) struct SeedSource([u64; 4]);

impl SeedSource {
    pub(crate) fn new(mut state: u64) -> Self {
        let mut next = || {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            z ^ (z >> 31)
        };
        SeedSource([next(), next(), next(), next()])
    }

    pub(crate) fn next(&mut self) -> u64 {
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

/// Lets another thread stop a running search and watch its progress.
#[derive(Debug, Default)]
pub struct Control {
    /// Set to true to make the search return as soon as possible.
    pub stop: AtomicBool,
    /// Seeds run through the filters so far (updated in batches).
    pub checked: AtomicU64,
    /// Structure seeds (lower 48 bits) tried so far.
    pub structure_seeds: AtomicU64,
    /// Run the search threads below normal priority, for a program with a window.
    pub background: bool,
}

/// How many seeds a thread checks between updates of Control::checked.
const PROGRESS_BATCH: u64 = 4096;

struct Output<F> {
    on_found: F,
    found: u64,
}

/// Runs the search on "threads" threads until the filter's seed requirement is met.
/// Found seeds go to "seeds"; their details go to "seed_info" when the filter asks for them.
pub fn run<S: Write + Send, I: Write + Send>(
    filter: &Filter,
    threads: usize,
    base_seed: u64,
    mut seeds: S,
    mut seed_info: I,
) -> Stats {
    run_with(filter, threads, base_seed, &Control::default(), |seed, info| {
        print_seed(&mut seeds, &mut seed_info, seed, info, filter)
    })
}

/// Like run, but hands every found seed to "on_found" and can be stopped through "control".
/// The search also stops when "on_found" returns an error.
pub fn run_with<F>(filter: &Filter, threads: usize, base_seed: u64, control: &Control, on_found: F) -> Stats
where
    F: FnMut(i64, &SeedInfo) -> std::io::Result<()> + Send,
{
    let output = Mutex::new(Output { on_found, found: 0 });
    let done = AtomicBool::new(filter.seed_requirement == 0);
    let checked = AtomicU64::new(0);
    let exhausted = AtomicU64::new(0);

    std::thread::scope(|scope| {
        for thread in 0..threads.max(1) {
            let (output, done, checked, exhausted) = (&output, &done, &checked, &exhausted);
            scope.spawn(move || {
                if control.background {
                    crate::priority::lower_current_thread();
                }
                let (c, e) = worker(
                    filter,
                    SeedSource::new(base_seed.wrapping_add(thread as u64)),
                    output,
                    done,
                    control,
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

fn worker<F: FnMut(i64, &SeedInfo) -> std::io::Result<()>>(
    filter: &Filter,
    mut source: SeedSource,
    output: &Mutex<Output<F>>,
    done: &AtomicBool,
    control: &Control,
) -> (u64, u64) {
    let mut gens = Generators::new(filter.mc_version);
    let mut info = SeedInfo::default();
    let mut structure_seed = None;
    // Looking ahead takes several world seeds at a time: a waste if one of them is likely to pass.
    let skip_chests = filter.mc_version >= mc::MC_1_18
        && filter.buried_treasure
        && filter.check_bt_loot
        && odds::treasure(&filter.bt_loot) < 1.0 / 64.0;
    // World seeds tried of this structure seed, and those whose loot was right but not their biomes.
    let mut first_upper16 = 0;
    let mut tries = 0;
    let mut biome_fails = 0;
    let (mut checked, mut exhausted) = (0u64, 0u64);
    let mut reported = 0u64;
    let mut structure_seeds = 0u64;

    while !done.load(Ordering::Relaxed) && !control.stop.load(Ordering::Relaxed) {
        if checked - reported >= PROGRESS_BATCH {
            control.checked.fetch_add(checked - reported, Ordering::Relaxed);
            reported = checked;
            control
                .structure_seeds
                .fetch_add(std::mem::take(&mut structure_seeds), Ordering::Relaxed);
        }
        checked += 1;

        let lower48 = match structure_seed {
            Some(lower48) => lower48,
            None => {
                let random = source.next();
                let lower48 = (random & MASK48) as i64;
                first_upper16 = (random >> 48) as u32;
                info = SeedInfo::default();
                structure_seeds += 1;
                if !structure_filter(lower48, &mut info, filter)
                    || !structure_seed_filter(lower48, &mut info, filter, &mut gens)
                {
                    exhausted += WORLD_SEEDS as u64;
                    continue;
                }
                structure_seed = Some(lower48);
                tries = 0;
                biome_fails = 0;
                lower48
            }
        };

        if skip_chests {
            // Most chests lack a rare loot, and telling so is all that most world seeds need.
            let most = (WORLD_SEEDS - tries).min(PROGRESS_BATCH as u32);
            let skipped = worlds_without_loot(lower48, &info, filter, first_upper16 + tries, most);
            tries += skipped;
            checked += skipped as u64;
            exhausted += skipped as u64;
            if tries == WORLD_SEEDS {
                checked -= 1;
                structure_seed = None;
                continue;
            }
        }

        // Keep the structure seed and go through its upper 16 bits: at random, many would come twice.
        let upper16 = (first_upper16 + tries) % WORLD_SEEDS;
        let seed = lower48 | i64::from(upper16) << 48;

        // The biome checks narrow down the lists, so they work on a copy.
        let mut seed_result = info;
        tries += 1;
        exhausted += 1;

        // Loot is cheap to check, so after a miss the next world seed is the better choice. Biomes are
        // not, and the wanted ones may be impossible with these structures.
        let mut passes = loot_filter(seed, &mut seed_result, filter);
        if passes && !overworld_filter(seed, &mut seed_result, filter, &mut gens) {
            passes = false;
            biome_fails += 1;
        }

        if passes {
            let mut out = output.lock().unwrap();
            if out.found >= filter.seed_requirement {
                checked -= 1;
                break;
            }
            // Nobody is reading the results any more (closed pipe, full disk): stop searching.
            if (out.on_found)(seed, &seed_result).is_err() {
                done.store(true, Ordering::Relaxed);
                break;
            }
            out.found += 1;
            if out.found >= filter.seed_requirement {
                done.store(true, Ordering::Relaxed);
            }
            drop(out);
            structure_seed = None;
        } else if biome_fails > BIOME_FAIL_LIMIT || tries >= WORLD_SEEDS {
            exhausted += (WORLD_SEEDS - tries) as u64;
            structure_seed = None;
        }
    }

    control
        .checked
        .fetch_add(checked.saturating_sub(reported), Ordering::Relaxed);
    control.structure_seeds.fetch_add(structure_seeds, Ordering::Relaxed);
    (checked, exhausted)
}

/// The line printed for a found seed: the seed, then the buried treasure loot when it was filtered.
pub fn seed_line(seed: i64, info: &SeedInfo, filter: &Filter) -> String {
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
    line
}

fn print_seed<S: Write, I: Write>(
    seeds: &mut S,
    seed_info: &mut I,
    seed: i64,
    info: &SeedInfo,
    filter: &Filter,
) -> std::io::Result<()> {
    writeln!(seeds, "{}", seed_line(seed, info, filter))?;
    seeds.flush()?;

    if filter.output_seed_info {
        write_seed_info(seed_info, seed, info, filter)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "20 3 0 0 0 0 0 0 0 1 1 1 1 1 0 0 0 0 0 0 15 0 0 0 0 0 0 0";

    #[test]
    fn run_with_reports_the_seeds_run_prints() {
        let filter = Filter::parse(CODE).unwrap();
        let mut printed = Vec::new();
        run(&filter, 1, 7, &mut printed, std::io::sink());

        let mut reported = Vec::new();
        let control = Control::default();
        let stats = run_with(&filter, 1, 7, &control, |seed, info| {
            reported.push(seed_line(seed, info, &filter));
            Ok(())
        });

        assert_eq!(stats.found, 3);
        assert_eq!(control.checked.load(Ordering::Relaxed), stats.checked);
        assert_eq!(
            String::from_utf8(printed).unwrap().lines().collect::<Vec<_>>(),
            reported
        );
    }

    #[test]
    fn a_stopped_search_returns() {
        // Asks for more seeds than will ever be found before the stop.
        let filter = Filter::parse(&CODE.replacen(" 3 ", " -1 ", 1)).unwrap();
        let control = Control::default();
        let mut found = 0;
        let stats = run_with(&filter, 2, 7, &control, |_, _| {
            found += 1;
            if found == 2 {
                control.stop.store(true, Ordering::Relaxed);
            }
            Ok(())
        });
        assert!(stats.found >= 2 && stats.found < 100);
    }
}
