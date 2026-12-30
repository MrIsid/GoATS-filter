#[cfg(feature = "gui")]
mod gui;

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use goats::filter::Filter;
use goats::search;

const USAGE: &str = "Usage: goats                 opens the window
       goats [THREADS] [--filter FILE] [--seed-info FILE] [--rng-seed N]

  THREADS           number of search threads (default 1)
  --filter FILE     filter code written by config.py (default data/filter.txt)
  --seed-info FILE  where to write details of found seeds (default data/seedinfo.txt)
  --rng-seed N      makes the random search repeatable";

struct Args {
    threads: usize,
    filter: String,
    seed_info: String,
    rng_seed: Option<u64>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        threads: 1,
        filter: "data/filter.txt".into(),
        seed_info: "data/seedinfo.txt".into(),
        rng_seed: None,
    };
    let mut argv = std::env::args().skip(1);

    while let Some(arg) = argv.next() {
        let mut value = |name: &str| argv.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Err(String::new()),
            "--filter" => args.filter = value("--filter")?,
            "--seed-info" => args.seed_info = value("--seed-info")?,
            "--rng-seed" => {
                args.rng_seed = Some(value("--rng-seed")?.parse().map_err(|_| "--rng-seed needs a number")?)
            }
            threads => args.threads = threads.parse().map_err(|_| format!("unknown argument '{threads}'"))?,
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    #[cfg(feature = "gui")]
    if let Some(dir) = std::env::args().skip_while(|arg| arg != "--ui-self-test").nth(1) {
        return match gui::self_test(std::path::Path::new(&dir)) {
            Ok(()) => {
                println!("Window self test passed; screenshots are in {dir}.");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Window self test failed: {error}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(feature = "gui")]
    if std::env::args().len() == 1 {
        return match gui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Cannot open the window ({error}).\n\n{USAGE}");
                ExitCode::FAILURE
            }
        };
    }

    let args = match parse_args() {
        Ok(args) => args,
        Err(message) if message.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let code = match std::fs::read_to_string(&args.filter) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Failed to read filter code from {}: {error}", args.filter);
            return ExitCode::FAILURE;
        }
    };

    let filter = match Filter::parse(&code) {
        Ok(filter) => filter,
        Err(error) => {
            eprintln!(
                "Error in the filter code ({error}). Regenerate it with config.py instead of editing it by hand."
            );
            return ExitCode::FAILURE;
        }
    };

    let mut seed_info = match File::create(&args.seed_info) {
        Ok(file) => BufWriter::new(file),
        Err(error) => {
            eprintln!("Cannot open the seed info file {}: {error}", args.seed_info);
            return ExitCode::FAILURE;
        }
    };

    println!("Starting to filter...");
    println!("Selected thread count: {}", args.threads);

    let rng_seed = args.rng_seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64)
    });

    let start = Instant::now();
    let stats = search::run(&filter, args.threads, rng_seed, io::stdout(), &mut seed_info);
    let elapsed = start.elapsed().as_secs_f64();

    if filter.output_seed_info {
        let _ = write!(seed_info, "END_SEEDS");
    }
    if let Err(error) = seed_info.flush() {
        eprintln!("Failed to write {}: {error}", args.seed_info);
        return ExitCode::FAILURE;
    }

    // Written without println!, which would panic if stdout was closed by the reader.
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "\nEnded filter. Stats:");
    let _ = writeln!(
        out,
        "-> Output {} seeds ({:.2} per second)",
        stats.found,
        stats.found as f64 / elapsed
    );
    let _ = writeln!(
        out,
        "-> Checked {} seeds ({:.2} per second)",
        stats.checked,
        stats.checked as f64 / elapsed
    );
    let _ = writeln!(
        out,
        "-> Exhausted {} seeds ({:.2} per second)",
        stats.exhausted,
        stats.exhausted as f64 / elapsed
    );
    let _ = writeln!(out, "-> Total time: {elapsed:.6} seconds");
    let percent = 100.0 * stats.found as f64 / stats.checked as f64;
    let _ = writeln!(out, "-> {percent:.9}% of seeds checked succeeded");

    ExitCode::SUCCESS
}
