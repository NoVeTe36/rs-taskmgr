//! `tm-bench watch` samples a running process. `tm-bench views` times sorting and grouping.
//! Exit code: 0 when it measured, 2 when it could not.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

const USAGE: &str = "usage:
  tm-bench watch --pid <PID> --seconds <N> --out <result.json>
  tm-bench views --rows <N>";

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
        ["views", "--rows", rows] => {
            let rows = rows.parse().context("--rows is not a whole number")?;
            let json = tm_bench::views::report(rows).context("--rows must be at least 1")?;
            print!("{json}");
            Ok(())
        }
        _ => bail!("unknown arguments\n{USAGE}"),
    }
}

#[cfg(windows)]
fn watch(pid: u32, seconds: u64, out: &Path) -> Result<()> {
    use std::time::{Duration, Instant};

    use tm_bench::process::Process;
    use tm_bench::report::{SAMPLE_WINDOW, WatchReport};

    let process = Process::open(pid)?;
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut samples = Vec::new();
    while Instant::now() < end {
        samples.push(process.sample(SAMPLE_WINDOW)?);
    }
    let json = WatchReport::new(&samples)
        .context("--seconds must be at least 1")?
        .to_json();
    std::fs::write(out, &json).with_context(|| format!("cannot write {}", out.display()))?;
    print!("{json}");
    Ok(())
}

#[cfg(not(windows))]
fn watch(_pid: u32, _seconds: u64, _out: &Path) -> Result<()> {
    bail!("watch works on Windows only")
}
