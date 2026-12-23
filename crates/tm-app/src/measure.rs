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

    /// Writes whole numbers of microseconds, one on each line: when the list was there, since 1970,
    /// and then the time of each frame.
    pub fn run(self, mut services: Services) -> Result<()> {
        if self.stall_source {
            let open = services.open_source;
            services.open_source = Box::new(|| {
                Ok(Box::new(Stalling {
                    source: open()?,
                    left: SAMPLES_BEFORE_THE_STALL,
                }))
            });
        }
        let measured = tm_ui::run_measured(services, self.scroll)?;
        let shown = measured.list_shown.context("the list never appeared")?;
        let mut text = shown.duration_since(UNIX_EPOCH)?.as_micros().to_string();
        for frame in measured.frames {
            write!(text, "\n{}", frame.as_micros())?;
        }
        std::fs::write(&self.out, text)
            .with_context(|| format!("cannot write {}", self.out.display()))
    }
}

/// Works at first, and then never answers again.
struct Stalling {
    source: Box<dyn SystemSource>,
    left: u32,
}

impl SystemSource for Stalling {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        if self.left == 0 {
            loop {
                std::thread::park();
            }
        }
        self.left -= 1;
        self.source.sample(sample)
    }
}
