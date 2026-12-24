//! Reads what the window, built with the feature `measure`, writes about itself: a line for each
//! step of the start, its name and when it was done, in microseconds since 1970. Then a line for each
//! frame, with its time in microseconds.

use std::fmt::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::timing::Timing;

/// The step that ends the start: the frame with the list.
const LAST_STEP: &str = "list";

/// How long the steps of each start took, all counted from the start of the program.
#[derive(Debug)]
pub struct Starts(Vec<Vec<(String, Duration)>>);

impl Starts {
    /// Starts the window `runs` times.
    ///
    /// `start` runs the window, which writes to the given file, and returns after it has closed.
    ///
    /// # Errors
    ///
    /// If a run fails, or writes something else than expected.
    pub fn run(runs: u32, mut start: impl FnMut(&Path) -> Result<()>) -> Result<Self> {
        let mut all = Vec::new();
        for _ in 0..runs {
            let started = SystemTime::now();
            let steps = run(&mut start)?.steps.into_iter().map(|(step, done)| {
                let time = done.duration_since(started);
                let time = time.with_context(|| {
                    format!("\"{step}\" was done before the start: the clock was changed")
                })?;
                Ok((step, time))
            });
            all.push(steps.collect::<Result<_>>()?);
        }
        Ok(Self(all))
    }

    /// The time until the list was there. `None` without a run.
    pub fn time_to_list(&self) -> Option<Timing> {
        let lists = self.0.iter().filter_map(|steps| Some(steps.last()?.1));
        Timing::from_times(lists.collect())
    }

    /// A line for each run, in the order of the runs, so that a slow first one shows.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (number, steps) in self.0.iter().enumerate() {
            let _ = write!(text, "run {}:", number + 1);
            for (step, time) in steps {
                let _ = write!(text, " {step} {:.0} ms", time.as_secs_f64() * 1000.0);
            }
            text.push('\n');
        }
        text
    }
}

/// The time of each frame of one run.
///
/// # Errors
///
/// If the run fails or writes something else than expected.
pub fn frames(start: impl FnOnce(&Path) -> Result<()>) -> Result<Vec<Duration>> {
    Ok(run(start)?.frames)
}

struct Written {
    /// Ends with [`LAST_STEP`].
    steps: Vec<(String, SystemTime)>,
    frames: Vec<Duration>,
}

fn run(start: impl FnOnce(&Path) -> Result<()>) -> Result<Written> {
    let out = std::env::temp_dir().join(format!("tm-bench-{}.txt", std::process::id()));
    // A file left by another run must not count as the result of this one.
    let _ = std::fs::remove_file(&out);
    let result = start(&out).and_then(|()| {
        std::fs::read_to_string(&out).with_context(|| format!("cannot read {}", out.display()))
    });
    let _ = std::fs::remove_file(&out);
    parse(&result?)
}

fn parse(text: &str) -> Result<Written> {
    let mut written = Written {
        steps: Vec::new(),
        frames: Vec::new(),
    };
    for line in text.lines() {
        let micros = |number: &str| {
            let number = number.parse().map(Duration::from_micros);
            number.with_context(|| format!("the window wrote \"{line}\""))
        };
        match line.split_once(' ') {
            Some((step, done)) => {
                let done = UNIX_EPOCH + micros(done)?;
                written.steps.push((step.to_owned(), done));
            }
            None => written.frames.push(micros(line)?),
        }
    }
    match written.steps.last() {
        Some((step, _)) if step == LAST_STEP => Ok(written),
        _ => anyhow::bail!("the window did not say when the list was there"),
    }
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
    fn steps_count_from_each_start() {
        let _guard = ONE_AT_A_TIME.lock();
        let mut runs = 0;
        let starts = Starts::run(3, |out| {
            runs += 1;
            let (main, list) = (micros_from_now(500_000), micros_from_now(runs * 1_000_000));
            Ok(fs::write(out, format!("main {main}\nlist {list}\n"))?)
        })
        .unwrap();
        let timing = starts.time_to_list().unwrap();
        assert_eq!(runs, 3);
        let near = |time: Duration, seconds: f64| (time.as_secs_f64() - seconds).abs() < 0.5;
        assert!(near(timing.p50, 2.0) && near(timing.max, 3.0), "{timing:?}");
        let text = starts.to_text();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[2].starts_with("run 3: main 5"), "{text}");
        assert!(lines[2].contains(" ms list 30"), "{text}");
    }

    #[test]
    fn frames_come_after_the_steps() {
        let _guard = ONE_AT_A_TIME.lock();
        let frames = frames(|out| Ok(fs::write(out, "main 3\nlist 5\n16000\n17000")?)).unwrap();
        assert_eq!(frames, [16_000, 17_000].map(Duration::from_micros));
    }

    #[test]
    fn failed_runs_are_errors() {
        let _guard = ONE_AT_A_TIME.lock();
        assert!(Starts::run(1, |_| bail!("no window")).is_err());
        assert!(frames(|_| bail!("no window")).is_err());
        assert!(frames(|_| Ok(())).is_err(), "no file");
        assert!(frames(|out| Ok(fs::write(out, "")?)).is_err());
        assert!(frames(|out| Ok(fs::write(out, "list 5\nx")?)).is_err());
        assert!(frames(|out| Ok(fs::write(out, "main 5\n16000")?)).is_err());
        // Nor does an earlier file count.
        assert!(frames(|_| Ok(())).is_err());
    }
}
