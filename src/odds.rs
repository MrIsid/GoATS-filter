//! The exact chance that chests hold given amounts of items, worked out from the loot tables.
//! Unlike trying random chests, this also gives the chance of very rare contents.

use crate::loot::{Entry, Pool, Then};
use std::collections::HashMap;

/// How many items of each tracked kind a chest holds.
pub type Counts = [u16; 8];

/// The chance of every possible content.
#[derive(Clone, Debug)]
pub struct Odds(HashMap<Counts, f64>);

impl Odds {
    /// Nothing, for certain.
    pub fn nothing() -> Self {
        Odds(HashMap::from([(Counts::default(), 1.0)]))
    }

    /// One roll of a pool. "items" are the tracked kinds.
    fn roll(pool: &Pool, items: &[&str]) -> Self {
        let total: i32 = pool.entries.iter().map(|entry| entry.0).sum();
        let mut odds = HashMap::new();
        for &Entry(weight, item, then) in pool.entries {
            let chance = f64::from(weight) / f64::from(total);
            let slot = items.iter().position(|&tracked| tracked == item);
            let (min, max) = match then {
                Then::Stack(min, max) if slot.is_some() => (min, max.max(min)),
                _ => (1, 1),
            };
            for count in min..=max {
                let mut counts = Counts::default();
                if let Some(slot) = slot {
                    counts[slot] = count as u16;
                }
                *odds.entry(counts).or_insert(0.0) += chance / f64::from(max - min + 1);
            }
        }
        Odds(odds)
    }

    /// Both contents together. Counts above "caps" are not told apart.
    pub fn and(&self, other: &Odds, caps: &Counts) -> Odds {
        let mut odds = HashMap::new();
        for (a, p) in &self.0 {
            for (b, q) in &other.0 {
                let sum = std::array::from_fn(|i| (a[i] + b[i]).min(caps[i]));
                *odds.entry(sum).or_insert(0.0) += p * q;
            }
        }
        Odds(odds)
    }

    /// The contents of a chest with these pools.
    pub fn of<'a>(pools: impl IntoIterator<Item = &'a Pool>, items: &[&str], caps: &Counts) -> Odds {
        let mut chest = Odds::nothing();
        for pool in pools {
            let one = Odds::roll(pool, items);
            let (min, max) = pool.rolls;
            let mut rolled = Odds::nothing();
            let mut sum: HashMap<Counts, f64> = HashMap::new();
            for rolls in 0..=max {
                if rolls >= min {
                    for (counts, p) in &rolled.0 {
                        *sum.entry(*counts).or_insert(0.0) += p / f64::from(max - min + 1);
                    }
                }
                rolled = rolled.and(&one, caps);
            }
            chest = chest.and(&Odds(sum), caps);
        }
        chest
    }

    /// The chance that the content passes a test.
    pub fn chance(&self, test: impl Fn(&Counts) -> bool) -> f64 {
        self.0.iter().filter(|(counts, _)| test(counts)).map(|(_, p)| p).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cubiomes::mc;
    use crate::loot;
    use crate::rng::JavaRng;

    #[test]
    fn the_chance_matches_rolled_chests() {
        let items = ["diamond", "emerald", "iron_ingot", "gold_ingot"];
        let caps = [3, 12, 12, 4, 0, 0, 0, 0];
        for name in ["shipwreck_treasure", "desert_pyramid"] {
            let table = loot::table(name, mc::MC_1_21).unwrap();
            let odds = Odds::of(table.into_iter().flatten(), &items, &caps);
            assert!((odds.chance(|_| true) - 1.0).abs() < 1e-9);
            for wanted in [[1, 0, 0, 0], [2, 0, 0, 0], [0, 10, 0, 0], [1, 2, 5, 1]] {
                let chance = odds.chance(|has| (0..4).all(|i| has[i] >= wanted[i]));
                let mut seeds = JavaRng::new(5);
                let tries = 200_000;
                let hits = (0..tries).filter(|_| {
                    let table = loot::table(name, mc::MC_1_21).unwrap();
                    let chest = loot::roll(table, seeds.next_long(), mc::MC_1_21);
                    (0..4).all(|i| {
                        let has: i32 = chest.iter().filter(|s| s.item == items[i]).map(|s| s.count).sum();
                        has >= i32::from(wanted[i])
                    })
                });
                let rolled = hits.count() as f64 / f64::from(tries);
                let error = (chance * (1.0 - chance) / f64::from(tries)).sqrt();
                println!("{name} {wanted:?}: calculated {chance:.6}, rolled {rolled:.6}");
                assert!((rolled - chance).abs() < 5.0 * error + 1e-5);
            }
        }
    }
}
