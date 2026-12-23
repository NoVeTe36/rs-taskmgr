//! Reads what the window, built with the feature `measure`, writes about itself: whole numbers of
//! microseconds, one on each line. First when the list was there, since 1970, then the time of each
//! frame.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::timing::Timing;

/// From the start of the program to the frame with the list, over `runs` starts.
///
/// `start` runs the window, which writes to the given file, and returns after it has closed.
///
/// # Errors
///
/// If a run fails, writes no numbers, or `runs` is 0.
pub fn time_to_list(runs: u32, mut start: impl FnMut(&Path) -> Result<()>) -> Result<Timing> {
    let mut times = Vec::new();
    for _ in 0..runs {
        let started = SystemTime::now();
        let (shown, _) = run(&mut start)?;
        let time = shown.duration_since(started);
        times.push(time.context("the list was there before the start: the clock was changed")?);
    }
    Timing::from_times(times).context("--runs must be at least 1")
}

/// The time of each frame of one run.
///
/// # Errors
///
/// If the run fails or writes no numbers.
pub fn frames(start: impl FnOnce(&Path) -> Result<()>) -> Result<Vec<Duration>> {
    Ok(run(start)?.1)
}

fn run(start: impl FnOnce(&Path) -> Result<()>) -> Result<(SystemTime, Vec<Duration>)> {
    let out = std::env::temp_dir().join(format!("tm-bench-{}.txt", std::process::id()));
    // A file left by another run must not count as the result of this one.
    let _ = std::fs::remove_file(&out);
    let result = start(&out).and_then(|()| {
        std::fs::read_to_string(&out).with_context(|| format!("cannot read {}", out.display()))
    });
    let _ = std::fs::remove_file(&out);
    let numbers: Vec<u64> = result?
        .lines()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .context("the window wrote something else than numbers")?;
    let (shown, frames) = numbers.split_first().context("the window wrote nothing")?;
    let frames = frames.iter().copied().map(Duration::from_micros).collect();
    Ok((UNIX_EPOCH + Duration::from_micros(*shown), frames))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use anyhow::bail;

    use super::*;

    /// The runs share one file.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn micros_from_now(more: u64) -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros()
            + u128::from(more)
    }

    #[test]
    fn time_to_list_counts_from_each_start() {
        let _guard = ONE_AT_A_TIME.lock();
        let mut runs = 0;
        let timing = time_to_list(3, |out| {
            runs += 1;
            fs::write(out, micros_from_now(runs * 1_000_000).to_string())?;
            Ok(())
        })
        .unwrap();
        assert_eq!(runs, 3);
        let near = |time: Duration, seconds: f64| (time.as_secs_f64() - seconds).abs() < 0.5;
        assert!(near(timing.p50, 2.0) && near(timing.max, 3.0), "{timing:?}");
    }

    #[test]
    fn frames_come_after_the_first_line() {
        let _guard = ONE_AT_A_TIME.lock();
        let frames = frames(|out| Ok(fs::write(out, "5\n16000\n17000")?)).unwrap();
        assert_eq!(frames, [16_000, 17_000].map(Duration::from_micros));
    }

    #[test]
    fn failed_runs_are_errors() {
        let _guard = ONE_AT_A_TIME.lock();
        assert!(time_to_list(0, |_| Ok(())).is_err());
        assert!(frames(|_| bail!("no window")).is_err());
        assert!(frames(|_| Ok(())).is_err(), "no file");
        assert!(frames(|out| Ok(fs::write(out, "")?)).is_err());
        assert!(frames(|out| Ok(fs::write(out, "x")?)).is_err());
        // Nor does an earlier file count.
        assert!(frames(|_| Ok(())).is_err());
    }
}
