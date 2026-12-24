//! Options for `tm-bench`. Only with the feature `measure`.

use std::fmt::Write;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use tm_collector::{SourceError, SystemSource};
use tm_core::RawSample;
use tm_ui::Services;

/// The first percentages need two samples.
const SAMPLES_BEFORE_THE_STALL: u32 = 3;

#[derive(Default)]
pub struct Options {
    out: PathBuf,
    scroll: Duration,
    stall_source: bool,
}

impl Options {
    /// `None` without `--measure`.
    pub fn from_args() -> Result<Option<Self>> {
        let mut args = std::env::args_os().skip(1);
        if args.len() == 0 {
            return Ok(None);
        }
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--measure") => {
                    options.out = args.next().context("--measure needs a file")?.into();
                }
                Some("--autoscroll") => {
                    let seconds = args.next().context("--autoscroll needs seconds")?;
                    let seconds = seconds.to_str().and_then(|text| text.parse().ok());
                    options.scroll =
                        Duration::from_secs(seconds.context("--autoscroll needs whole seconds")?);
                }
                Some("--stall-source") => options.stall_source = true,
                _ => bail!("unknown argument {}", arg.display()),
            }
        }
        if options.out.as_os_str().is_empty() {
            bail!("--measure is missing");
        }
        Ok(Some(options))
    }

    /// Writes a line for each step of the start, its name and when it was done, in microseconds
    /// since 1970. Then a line for each frame, with its time in microseconds.
    pub fn run(self, mut services: Services) -> Result<()> {
        let open = services.open_source;
        services.open_source = Box::new(move || {
            let source = open()?;
            tm_ui::reached("source");
            Ok(Box::new(Measuring {
                source,
                left: self.stall_source.then_some(SAMPLES_BEFORE_THE_STALL),
            }))
        });
        let measured = tm_ui::run_measured(services, self.scroll)?;
        let mut text = String::new();
        for (step, done) in measured.steps {
            let done = done.duration_since(UNIX_EPOCH)?.as_micros();
            writeln!(text, "{step} {done}")?;
        }
        for frame in measured.frames {
            writeln!(text, "{}", frame.as_micros())?;
        }
        std::fs::write(&self.out, text)
            .with_context(|| format!("cannot write {}", self.out.display()))
    }
}

/// Notes the first sample. Can work at first, and then never answer again.
struct Measuring {
    source: Box<dyn SystemSource>,
    /// How many samples are left before the stall, if there is to be one.
    left: Option<u32>,
}

impl SystemSource for Measuring {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        if self.left == Some(0) {
            loop {
                std::thread::park();
            }
        }
        self.left = self.left.map(|left| left - 1);
        let result = self.source.sample(sample);
        tm_ui::reached("sample");
        result
    }
}
