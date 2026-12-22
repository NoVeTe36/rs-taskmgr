//! Throwaway probe: which Windows calls can feed the task manager, and what do they cost?
//!
//! The result holds numbers and error codes only: no process names, paths or command lines.
//! It never reads another process's memory and never opens a network connection.

#[cfg(windows)]
mod probe;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use anyhow::{Context, bail};

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [flag, out] = &args[..] else {
        bail!("usage: api-probe --out <probe.json>");
    };
    if flag != "--out" {
        bail!("usage: api-probe --out <probe.json>");
    }
    let json = probe::run()?;
    std::fs::write(out, &json).context("cannot write the result")?;
    print!("{json}");
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("api-probe works on Windows only");
}
