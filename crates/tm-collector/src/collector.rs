use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use tm_core::{Differ, LONGEST_GAP, RawSample, Snapshot};

use crate::source::{SourceError, SystemSource};

/// How long after a new starting point the second sample is taken, so that rates show up soon.
pub const WARM_UP: Duration = Duration::from_millis(250);

/// Keeps a mistaken pace from using a whole core.
const SHORTEST_REST: Duration = Duration::from_millis(10);
/// Far enough below [`LONGEST_GAP`] that a slow sample does not cost the rates.
const LONGEST_REST: Duration = Duration::from_secs(LONGEST_GAP.as_secs() / 2);

/// How often to sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// The rest between two samples, from 10 ms to half of [`LONGEST_GAP`]. Anything else is
    /// brought into that range.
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

/// How long to rest before the next sample.
#[derive(Clone, Copy)]
enum Rest {
    /// There is no starting point yet.
    None,
    /// There is one, but no rates.
    WarmUp,
    Full,
}

impl Rest {
    fn length(self, every: Duration) -> Duration {
        let every = every.clamp(SHORTEST_REST, LONGEST_REST);
        match self {
            Self::None => Duration::ZERO,
            Self::WarmUp => every.min(WARM_UP),
            Self::Full => every,
        }
    }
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
        let mut rest = Rest::None;
        loop {
            let received = match pace {
                Pace::Paused => paces.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Pace::Every(every) => {
                    let left = rest.length(every).saturating_sub(rested_since.elapsed());
                    paces.recv_timeout(left)
                }
            };
            match received {
                Ok(new) => {
                    if pace == Pace::Paused && new != Pace::Paused {
                        self.differ.reset();
                        self.is_warming_up = true;
                        rest = Rest::None;
                    }
                    pace = new;
                }
                Err(RecvTimeoutError::Timeout) => {
                    let Some(next) = self.take_sample() else {
                        return;
                    };
                    rest = next;
                    rested_since = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// `None` to stop for good.
    fn take_sample(&mut self) -> Option<Rest> {
        let result = self.source.sample(&mut self.sample);
        let shared = self.shared.upgrade()?;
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
                let was_warming_up = std::mem::take(&mut self.is_warming_up);
                Some(if was_warming_up {
                    Rest::WarmUp
                } else {
                    Rest::Full
                })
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
                (!is_final).then_some(Rest::Full)
            }
        }
    }
}
