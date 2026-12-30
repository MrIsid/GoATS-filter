//! How long a search will take: worked out in the background while the filters are set, and
//! corrected by what the running search finds.

use super::*;
use egui::RichText;
use goats::estimate::{estimate, Estimate};

/// The filters must be left alone for this long before the work starts.
const SETTLED: Duration = Duration::from_millis(500);
/// How many finds the estimate is worth when it is combined with real ones.
const TRUST: f64 = 3.0;

#[derive(Default)]
struct Work {
    cancel: AtomicBool,
    result: Mutex<Option<Estimate>>,
}

pub struct Forecast {
    filter: Filter,
    threads: usize,
    since: Instant,
    work: Option<Arc<Work>>,
}

impl Drop for Forecast {
    fn drop(&mut self) {
        if let Some(work) = &self.work {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Forecast {
    /// The estimate, once it is ready.
    pub fn result(&self) -> Option<Estimate> {
        *self.work.as_ref()?.result.lock().unwrap()
    }
}

impl Forecast {
    /// The estimate, if it was made for this very search: with the filters hidden it is not kept up to date.
    pub fn result_for(&self, filter: &Filter, threads: usize) -> Option<Estimate> {
        let mut filter = filter.clone();
        filter.seed_requirement = self.filter.seed_requirement;
        self.result()
            .filter(|_| self.filter == filter && self.threads == threads)
    }
}

/// Whether the filter asks for anything at all.
fn asks(f: &Filter) -> bool {
    f.bastion
        || f.fortress
        || f.stronghold
        || f.village
        || f.ruined_portal
        || f.lava_pool
        || f.buried_treasure
        || f.spawn_point
        || f.end_towers
        || f.end_cage
        || f.shipwreck
        || f.magma_ravine
        || f.jungle_temple
        || f.desert_temple
}

/// "about" a time, in one unit.
fn rough_time(seconds: f64) -> String {
    const MINUTE: f64 = 60.0;
    const HOUR: f64 = 60.0 * MINUTE;
    const DAY: f64 = 24.0 * HOUR;
    let unit = |size: f64, one: &str, many: &str| {
        let count = (seconds / size).round().max(1.0);
        format!("about {count:.0} {}", if count == 1.0 { one } else { many })
    };
    match seconds {
        s if s < 1.0 => "under a second".to_owned(),
        s if s < 1.5 * MINUTE => unit(1.0, "second", "seconds"),
        s if s < 1.5 * HOUR => unit(MINUTE, "minute", "minutes"),
        s if s < 2.0 * DAY => unit(HOUR, "hour", "hours"),
        s if s < 730.0 * DAY => unit(DAY, "day", "days"),
        s if s < 1000.0 * 365.0 * DAY => unit(365.0 * DAY, "year", "years"),
        _ => "over 1000 years".to_owned(),
    }
}

/// The time a seed took to find.
pub fn took_text(seconds: f64) -> String {
    if seconds < 0.1 {
        "< 0.1 s".to_owned()
    } else {
        short_time(seconds)
    }
}

/// The time a seed was expected to take, for a column beside the real one.
pub fn expected_text(seconds: f64) -> String {
    match seconds {
        s if s < 0.1 => "< 0.1 s".to_owned(),
        s if s < 10.0 => format!("~ {s:.1} s"),
        _ => rough_time(seconds).replace("about", "~"),
    }
}

/// The average time per find: the estimate counts as a few finds, so real ones soon outweigh it.
fn time_per_find(estimated: Option<f64>, elapsed: f64, found: usize) -> Option<f64> {
    match estimated {
        Some(seconds) => Some((TRUST * seconds + elapsed) / (TRUST + found as f64)),
        None if found > 0 => Some(elapsed / found as f64),
        None => None,
    }
}

impl Tab {
    /// Starts or drops the work on the estimate, as the form changes.
    pub(super) fn forecast(&mut self, ctx: &egui::Context, threads: usize) {
        let filter = (!self.running())
            .then(|| self.code().and_then(|code| Filter::parse(&code)).ok())
            .flatten()
            .map(|filter| Filter {
                seed_requirement: 1,
                ..filter
            })
            .filter(asks);
        let Some(filter) = filter else {
            self.forecast = None;
            return;
        };
        let same = self
            .forecast
            .as_ref()
            .is_some_and(|f| f.filter == filter && f.threads == threads);
        if !same {
            self.forecast = Some(Forecast {
                filter,
                threads,
                since: Instant::now(),
                work: None,
            });
        }
        let Some(forecast) = &mut self.forecast else { return };
        if forecast.work.is_some() {
            return;
        }
        if let Some(left) = SETTLED.checked_sub(forecast.since.elapsed()) {
            ctx.request_repaint_after(left);
            return;
        }
        let work = Arc::new(Work::default());
        forecast.work = Some(work.clone());
        let (filter, ctx) = (forecast.filter.clone(), ctx.clone());
        std::thread::spawn(move || {
            *work.result.lock().unwrap() = estimate(&filter, threads, &work.cancel);
            ctx.request_repaint();
        });
    }

    /// The estimate under the start button, before a search.
    pub(super) fn forecast_ui(&self, ui: &mut egui::Ui) {
        let Some(forecast) = self.forecast.as_ref().filter(|_| !self.running()) else {
            return;
        };
        let (text, hint) = match forecast.result() {
            None => ("Estimating the time\u{2026}".to_owned(), String::new()),
            Some(Estimate::Never) => (
                "Impossible: these chests never hold that much loot.".to_owned(),
                "Worked out from the game's loot tables".to_owned(),
            ),
            Some(Estimate::Over { .. }) => (
                "Very rare or impossible: a quick test found nothing like it.".to_owned(),
                "Try a larger distance or fewer filters".to_owned(),
            ),
            Some(Estimate::Every { seconds, .. }) => {
                // A search ends when it has as many seeds as are kept.
                let count = self.filter.seed_requirement.min(MAX_RESULTS as u64);
                let text = if self.unlimited || count == 1 {
                    format!("One seed in {}.", rough_time(seconds))
                } else {
                    format!("{count} seeds in {}.", rough_time(seconds * count as f64))
                };
                let hint = format!(
                    "One seed in {} on average, on this computer. Luck decides: half of the seeds come in under \
                     70% of that time, and 1 in 20 takes over 3 times as long.",
                    rough_time(seconds)
                );
                (text, hint)
            }
        };
        let label = ui.label(RichText::new(text).small().color(theme().faint));
        if !hint.is_empty() {
            label.on_hover_text(hint);
        }
    }

    /// The time a running search still needs: to its end, or to the next seed if it has none.
    pub(super) fn time_left(&self) -> Option<(&'static str, String)> {
        let run = self.run.as_ref().filter(|_| self.running())?;
        let found = run.shared.results.lock().unwrap().len();
        let each = time_per_find(run.expected(), run.started.elapsed().as_secs_f64(), found)?;
        let wanted = run.filter.seed_requirement;
        if wanted >= u64::MAX - 1 {
            return Some(("Next seed in", rough_time(each)));
        }
        let left = wanted.min(MAX_RESULTS as u64).saturating_sub(found as u64) as f64;
        Some(("Time left", rough_time(each * left)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_rough() {
        for (seconds, text) in [
            (0.2, "under a second"),
            (1.0, "about 1 second"),
            (75.0, "about 75 seconds"),
            (600.0, "about 10 minutes"),
            (86_400.0, "about 24 hours"),
            (864_000.0, "about 10 days"),
            (1e12, "over 1000 years"),
        ] {
            assert_eq!(rough_time(seconds), text);
        }
    }

    #[test]
    fn real_finds_outweigh_the_estimate() {
        assert_eq!(time_per_find(Some(10.0), 0.0, 0), Some(10.0));
        // Ten times slower than estimated.
        assert!(time_per_find(Some(10.0), 10_000.0, 100).unwrap() > 90.0);
        // Nothing for a long time: the expected time grows.
        assert!(time_per_find(Some(10.0), 300.0, 0).unwrap() > 100.0);
        assert_eq!(time_per_find(None, 5.0, 0), None);
    }
}
