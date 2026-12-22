use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use tm_core::{Differ, RawSample, Snapshot};

use crate::source::{SourceError, SystemSource};

/// How long after a new starting point the second sample is taken, so that rates show up soon.
pub const WARM_UP: Duration = Duration::from_millis(250);

/// How often to sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// The rest between two samples. Above [`tm_core::LONGEST_GAP`] there are no rates.
    Every(Duration),
    Paused,
}

/// Owns the sampling thread. No method waits for a sample in progress, and neither does dropping:
/// the thread then ends by itself after that sample.
#[derive(Debug)]
pub struct Collector {
    paces: Sender<Pace>,
    shared: Arc<Shared>,
}

impl Collector {
    /// Starts sampling. `notify` runs on the sampling thread after each snapshot and each new
    /// error.
    ///
    /// # Errors
    ///
    /// If the thread cannot be started.
    pub fn start(
        source: Box<dyn SystemSource>,
        pace: Pace,
        notify: Box<dyn Fn() + Send>,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let (paces, received) = mpsc::channel();
        let sampler = Sampler {
            source,
            notify,
            shared: Arc::downgrade(&shared),
            differ: Differ::new(),
            sample: RawSample::default(),
            is_warming_up: true,
        };
        thread::Builder::new()
            .name("collector".into())
            .spawn(move || sampler.run(pace, &received))?;
        Ok(Self { paces, shared })
    }

    /// Takes effect after the sample in progress. Leaving [`Pace::Paused`] samples at once.
    pub fn set_pace(&self, pace: Pace) {
        // Fails only after an `Unsupported` error ended the thread; `error` still tells why.
        let _ = self.paces.send(pace);
    }

    #[must_use]
    pub fn latest(&self) -> Option<Arc<Snapshot>> {
        self.shared.lock().latest.clone()
    }

    /// Why the last sample failed. `None` after a sample that worked.
    #[must_use]
    pub fn error(&self) -> Option<Arc<SourceError>> {
        self.shared.lock().error.clone()
    }
}

#[derive(Debug, Default)]
struct Shared(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    latest: Option<Arc<Snapshot>>,
    error: Option<Arc<SourceError>>,
}

impl Shared {
    /// Held only to swap or clone an `Arc`, so a poisoned state is still a whole one.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What to do after a sample.
enum Next {
    WarmUp,
    Rest,
    Stop,
}

struct Sampler {
    source: Box<dyn SystemSource>,
    notify: Box<dyn Fn() + Send>,
    /// Dead once the [`Collector`] is dropped.
    shared: Weak<Shared>,
    differ: Differ,
    sample: RawSample,
    /// The next sample is only a starting point, without rates.
    is_warming_up: bool,
}

impl Sampler {
    fn run(mut self, mut pace: Pace, paces: &Receiver<Pace>) {
        // Counting from the end of a sample leaves a pause however slow the source is.
        let mut rested_since = Instant::now();
        let mut rest = Duration::ZERO;
        loop {
            let received = match pace {
                Pace::Paused => paces.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Pace::Every(_) => paces.recv_timeout(rest.saturating_sub(rested_since.elapsed())),
            };
            match received {
                Ok(new) => {
                    match (pace, new) {
                        (Pace::Paused, Pace::Every(_)) => {
                            self.differ.reset();
                            self.is_warming_up = true;
                            rest = Duration::ZERO;
                        }
                        (_, Pace::Every(every)) => rest = every,
                        (_, Pace::Paused) => {}
                    }
                    pace = new;
                }
                Err(RecvTimeoutError::Timeout) => {
                    let next = self.take_sample();
                    rested_since = Instant::now();
                    rest = match (next, pace) {
                        (Next::Stop, _) => return,
                        (Next::WarmUp, Pace::Every(every)) => every.min(WARM_UP),
                        (Next::Rest, Pace::Every(every)) => every,
                        (_, Pace::Paused) => Duration::ZERO,
                    };
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn take_sample(&mut self) -> Next {
        let result = self.source.sample(&mut self.sample);
        let Some(shared) = self.shared.upgrade() else {
            return Next::Stop;
        };
        match result {
            Ok(()) => {
                let snapshot = Arc::new(self.differ.advance(&mut self.sample));
                let old = {
                    let mut state = shared.lock();
                    state.error = None;
                    state.latest.replace(snapshot)
                };
                drop(old);
                (self.notify)();
                if std::mem::take(&mut self.is_warming_up) {
                    Next::WarmUp
                } else {
                    Next::Rest
                }
            }
            Err(error) => {
                let is_final = matches!(error, SourceError::Unsupported { .. });
                let is_new = {
                    let mut state = shared.lock();
                    let is_new = state.error.as_deref() != Some(&error);
                    state.error = Some(Arc::new(error));
                    is_new
                };
                if is_new {
                    (self.notify)();
                }
                if is_final { Next::Stop } else { Next::Rest }
            }
        }
    }
}
