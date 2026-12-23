//! `watch` measures a running process, `collect` gives it one to measure, `snapshot` prints what the
//! collector sees and `views` times sorting and grouping. `open` and `scroll` run the window, built
//! with the feature `measure`, and `gpus` times the start of each graphics adapter.
//! Exit code: 0 when it worked, 2 when it did not.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tm_bench::open::{self, Starts};
use tm_bench::snapshot::Options;
use tm_bench::timing::Timing;

const USAGE: &str = "usage:
  tm-bench watch --pid <PID> --seconds <N> --out <result.json>
  tm-bench collect --interval-ms <N> --seconds <N>
  tm-bench snapshot [--sort cpu|memory|io] [--top <N>]
  tm-bench views --rows <N>
  tm-bench gpus
  tm-bench open --exe <rs-taskmgr.exe> --runs <N>
  tm-bench scroll --exe <rs-taskmgr.exe> --seconds <N> [--stall-source]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tm-bench: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    match words[..] {
        ["watch", "--pid", pid, "--seconds", seconds, "--out", _] => {
            let pid = pid.parse().context("--pid is not a process id")?;
            let seconds = seconds.parse().context("--seconds is not a whole number")?;
            watch(pid, seconds, &PathBuf::from(&args[6]))
        }
        ["collect", "--interval-ms", interval, "--seconds", seconds] => {
            let interval = interval
                .parse()
                .context("--interval-ms is not a whole number")?;
            let seconds = seconds.parse().context("--seconds is not a whole number")?;
            collect(
                Duration::from_millis(interval),
                Duration::from_secs(seconds),
            )
        }
        ["snapshot", ref options @ ..] => snapshot(Options::parse(options).context(USAGE)?),
        ["views", "--rows", rows] => {
            let rows = rows.parse().context("--rows is not a whole number")?;
            let json = tm_bench::views::report(rows).context("--rows must be at least 1")?;
            print!("{json}");
            Ok(())
        }
        #[cfg(windows)]
        ["gpus"] => {
            print!("{}", tm_bench::gpus::report()?);
            Ok(())
        }
        ["open", "--exe", _, "--runs", runs] => {
            let runs = runs.parse().context("--runs is not a whole number")?;
            let starts = Starts::run(runs, |out| start_window(&args[2], &[], out))?;
            let timing = starts.time_to_list().context("--runs must be at least 1")?;
            print!("{}", starts.to_text());
            println!("{{ \"runs\": {runs}, \"open\": {} }}", timing.to_json());
            Ok(())
        }
        ["scroll", "--exe", _, "--seconds", seconds, ref stall @ ..]
            if matches!(stall, [] | ["--stall-source"]) =>
        {
            let mut options = vec!["--autoscroll", seconds];
            options.extend(stall);
            let frames = open::frames(|out| start_window(&args[2], &options, out))?;
            let count = frames.len();
            let timing = Timing::from_times(frames).context("no frames")?;
            println!("{{ \"frames\": {count}, \"frame\": {} }}", timing.to_json());
            Ok(())
        }
        _ => bail!("unknown arguments\n{USAGE}"),
    }
}

/// Runs the window until it has written `out`.
fn start_window(exe: &OsStr, options: &[&str], out: &Path) -> Result<()> {
    let status = Command::new(exe)
        .arg("--measure")
        .arg(out)
        .args(options)
        .status()
        .with_context(|| format!("cannot start {}", exe.display()))?;
    if !status.success() {
        bail!("the window ended with {status}");
    }
    Ok(())
}

#[cfg(windows)]
fn watch(pid: u32, seconds: u64, out: &Path) -> Result<()> {
    use std::time::Instant;

    use tm_bench::process::{BenchError, Process, cycle_clock};
    use tm_bench::report::{Cycles, SAMPLE_WINDOW, WatchReport};

    let process = Process::open(pid)?;
    let cycles = || -> Result<Cycles, BenchError> {
        Ok(Cycles {
            clock: cycle_clock(),
            process: process.cycles()?,
            threads: process.threads()?,
        })
    };
    let before = cycles()?;
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut samples = Vec::new();
    while Instant::now() < end {
        samples.push(process.sample(SAMPLE_WINDOW)?);
    }
    let after = cycles()?;
    let json = WatchReport::new(&samples)
        .context("--seconds must be at least 1")?
        .to_json();
    std::fs::write(out, &json).with_context(|| format!("cannot write {}", out.display()))?;
    print!("{json}{}", before.to_json(&after));
    Ok(())
}

#[cfg(not(windows))]
fn watch(_pid: u32, _seconds: u64, _out: &Path) -> Result<()> {
    bail!("watch works on Windows only")
}

/// Runs the collector as the app will, without a UI.
#[cfg(windows)]
fn collect(interval: Duration, length: Duration) -> Result<()> {
    use std::sync::mpsc;
    use std::time::Instant;

    use tm_collector::{Collector, Pace, SourceError, SystemSource};
    use tm_core::RawSample;
    use tm_win::WindowsSource;

    struct Timed(WindowsSource, mpsc::Sender<Duration>);

    impl SystemSource for Timed {
        fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
            let start = Instant::now();
            let result = self.0.sample(sample);
            // Nobody listens once the time is up.
            let _ = self.1.send(start.elapsed());
            result
        }
    }

    println!("pid {}", std::process::id());
    let (sender, times) = mpsc::channel();
    let open = Box::new(|| {
        let source = Timed(WindowsSource::new()?, sender);
        Ok(Box::new(source) as Box<dyn SystemSource>)
    });
    let collector = Collector::start(open, Pace::Every(interval), Box::new(|| ()))
        .context("cannot start the sampling thread")?;
    std::thread::sleep(length);
    if let Some(error) = collector.error() {
        return Err(SourceError::clone(&error).into());
    }
    let times: Vec<_> = times.try_iter().collect();
    let count = times.len();
    let timing = Timing::from_times(times).context("--seconds is too short")?;
    println!(
        "{{ \"samples\": {count}, \"sample\": {} }}",
        timing.to_json()
    );
    Ok(())
}

/// Compares two samples one second apart.
#[cfg(windows)]
fn snapshot(options: Options) -> Result<()> {
    use tm_collector::SystemSource;
    use tm_core::{Differ, RawSample};

    let mut source = tm_win::WindowsSource::new()?;
    let mut sample = RawSample::default();
    let mut differ = Differ::new();
    source.sample(&mut sample)?;
    differ.advance(&mut sample);
    std::thread::sleep(Duration::from_secs(1));
    source.sample(&mut sample)?;
    let snapshot = differ.advance(&mut sample);
    print!("{}", tm_bench::snapshot::render(&snapshot, options));
    Ok(())
}

#[cfg(not(windows))]
fn collect(_interval: Duration, _length: Duration) -> Result<()> {
    bail!("collect works on Windows only")
}

#[cfg(not(windows))]
fn snapshot(_options: Options) -> Result<()> {
    bail!("snapshot works on Windows only")
}
