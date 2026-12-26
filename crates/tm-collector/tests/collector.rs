#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use tm_collector::{Collector, OpenSource, Pace, SourceError, SystemSource, WARM_UP};
use tm_core::{LONGEST_GAP, ProcessKey, RawCore, RawProcess, RawSample, Snapshot};

/// Longer than any test should have to wait.
const PATIENCE: Duration = Duration::from_secs(10);
/// Time enough for a sample that must not come.
const QUIET: Duration = Duration::from_millis(400);
/// Room for a busy test machine.
const SLACK: Duration = Duration::from_millis(500);

const FAST: Pace = Pace::Every(Duration::from_millis(20));

fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// One process, and the real time. The number passed to `act` counts the calls from 1.
struct FakeSource<F> {
    act: F,
    count: u32,
    started: Instant,
}

impl<F: FnMut(u32) -> Result<(), SourceError> + Send> SystemSource for FakeSource<F> {
    fn sample(&mut self, sample: &mut RawSample) -> Result<(), SourceError> {
        self.count += 1;
        (self.act)(self.count)?;
        *sample = RawSample {
            at: self.started.elapsed(),
            processes: vec![RawProcess {
                key: ProcessKey { pid: 4, created: 1 },
                parent_pid: 0,
                name: OsStr::new("a.exe").into(),
                image_path: None,
                session: 1,
                cpu_time: 0,
                working_set: 0,
                private_bytes: 0,
                read_bytes: 0,
                write_bytes: 0,
            }],
            ..RawSample::default()
        };
        sample.system.cores = vec![RawCore::default()];
        Ok(())
    }
}

/// Starts a collector, and a channel that gets the time of each notification.
fn start(
    pace: Pace,
    act: impl FnMut(u32) -> Result<(), SourceError> + Send + 'static,
) -> (Collector, Receiver<Instant>) {
    start_opening(pace, opened(act))
}

fn opened(act: impl FnMut(u32) -> Result<(), SourceError> + Send + 'static) -> OpenSource {
    Box::new(|| {
        Ok(Box::new(FakeSource {
            act,
            count: 0,
            started: Instant::now(),
        }))
    })
}

fn start_opening(pace: Pace, open: OpenSource) -> (Collector, Receiver<Instant>) {
    let (sender, notified) = mpsc::channel();
    let notify = move || {
        let _ = sender.send(Instant::now());
    };
    let collector = Collector::start(open, pace, Box::new(notify)).unwrap();
    (collector, notified)
}

fn has_rates(snapshot: &Snapshot) -> bool {
    snapshot.processes[0].cpu_percent.is_some()
}

#[test]
fn second_sample_comes_after_warm_up() {
    let (collector, notified) = start(Pace::Every(Duration::from_secs(5)), |_| Ok(()));
    let first = notified.recv_timeout(PATIENCE).unwrap();
    assert!(!has_rates(&collector.latest().unwrap()));
    let wait = notified.recv_timeout(PATIENCE).unwrap() - first;
    assert!(has_rates(&collector.latest().unwrap()));
    assert!(
        wait >= WARM_UP - ms(20) && wait < WARM_UP + SLACK,
        "{wait:?}"
    );
    assert_eq!(
        notified.recv_timeout(WARM_UP + SLACK),
        Err(RecvTimeoutError::Timeout)
    );
}

#[test]
fn pause_stops_sampling() {
    let (calls, called) = mpsc::channel();
    let (collector, notified) = start(FAST, move |_| {
        calls.send(()).unwrap();
        Ok(())
    });
    notified.recv_timeout(PATIENCE).unwrap();
    collector.set_pace(Pace::Paused);
    // The sample in progress may still finish.
    thread::sleep(ms(100));
    called.try_iter().count();
    assert_eq!(called.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
}

#[test]
fn starting_paused_does_not_sample() {
    let (collector, notified) = start(Pace::Paused, |_| Ok(()));
    assert_eq!(notified.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    collector.set_pace(FAST);
    notified.recv_timeout(PATIENCE).unwrap();
}

#[test]
fn resume_goes_on_from_before_the_pause() {
    let every = Pace::Every(Duration::from_secs(5));
    let (collector, notified) = start(every, |_| Ok(()));
    notified.recv_timeout(PATIENCE).unwrap();
    notified.recv_timeout(PATIENCE).unwrap();
    collector.set_pace(Pace::Paused);
    collector.set_pace(every);
    let first = notified.recv_timeout(Duration::from_secs(2)).unwrap();
    // Without them, the charts would show a gap.
    assert!(has_rates(&collector.latest().unwrap()));
    let wait = notified.recv_timeout(PATIENCE).unwrap() - first;
    assert!(has_rates(&collector.latest().unwrap()));
    assert!(wait < WARM_UP + SLACK, "{wait:?}");
}

#[test]
fn a_shorter_pace_takes_effect_during_the_wait() {
    let (collector, notified) = start(Pace::Every(LONGEST_GAP), |_| Ok(()));
    notified.recv_timeout(PATIENCE).unwrap();
    notified.recv_timeout(PATIENCE).unwrap();
    collector.set_pace(FAST);
    notified.recv_timeout(Duration::from_secs(2)).unwrap();
}

#[test]
fn a_new_pace_keeps_the_immediate_sample_after_a_pause() {
    let (collector, notified) = start(Pace::Paused, |_| Ok(()));
    collector.set_pace(Pace::Every(Duration::from_secs(1)));
    collector.set_pace(Pace::Every(Duration::from_secs(4)));
    notified.recv_timeout(SLACK).unwrap();
}

#[test]
fn a_new_pace_keeps_the_warm_up() {
    let (collector, notified) = start(Pace::Every(Duration::from_secs(2)), |_| Ok(()));
    notified.recv_timeout(PATIENCE).unwrap();
    collector.set_pace(Pace::Every(Duration::from_secs(4)));
    notified.recv_timeout(WARM_UP + SLACK).unwrap();
    assert!(has_rates(&collector.latest().unwrap()));
}

#[test]
fn even_the_slowest_pace_gives_rates() {
    let (collector, notified) = start(Pace::Every(LONGEST_GAP), |_| Ok(()));
    for _ in 0..2 {
        notified.recv_timeout(PATIENCE).unwrap();
    }
    notified.recv_timeout(LONGEST_GAP + SLACK).unwrap();
    assert!(has_rates(&collector.latest().unwrap()));
}

#[test]
fn no_pace_samples_without_rest() {
    let (_collector, notified) = start(Pace::Every(Duration::ZERO), |_| Ok(()));
    thread::sleep(ms(300));
    let count = notified.try_iter().count();
    assert!((2..=31).contains(&count), "{count}");
}

#[test]
fn slow_reader_gets_only_the_newest() {
    let (collector, notified) = start(FAST, |_| Ok(()));
    notified.recv_timeout(PATIENCE).unwrap();
    let old = Arc::downgrade(&collector.latest().unwrap());
    for _ in 0..5 {
        notified.recv_timeout(PATIENCE).unwrap();
    }
    assert!(collector.latest().unwrap().seq >= 6);
    assert!(old.upgrade().is_none());
}

#[test]
fn slow_source_does_not_queue_ticks() {
    let (calls, called) = mpsc::channel();
    let every = ms(50);
    let _running = start(Pace::Every(every), move |_| {
        let started = Instant::now();
        thread::sleep(ms(200));
        calls.send((started, Instant::now())).unwrap();
        Ok(())
    });
    let mut previous_end = None;
    for _ in 0..4 {
        let (started, ended) = called.recv_timeout(PATIENCE).unwrap();
        if let Some(previous) = previous_end.replace(ended) {
            assert!(started - previous >= every, "{:?}", started - previous);
        }
    }
}

#[test]
fn hung_source_does_not_block_callers() {
    let (release, hang) = mpsc::channel::<()>();
    let (calls, called) = mpsc::channel();
    let (collector, notified) = start(FAST, move |_| {
        calls.send(()).unwrap();
        let _ = hang.recv();
        Ok(())
    });
    called.recv_timeout(PATIENCE).unwrap();
    let start = Instant::now();
    collector.set_pace(Pace::Paused);
    assert!(collector.latest().is_none());
    assert!(collector.error().is_none());
    drop(collector);
    assert!(start.elapsed() < ms(50), "{:?}", start.elapsed());

    // Once the call returns, the thread ends without telling anyone.
    drop(release);
    assert_eq!(
        notified.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn dropping_ends_the_thread() {
    let (collector, notified) = start(Pace::Paused, |_| Ok(()));
    drop(collector);
    assert_eq!(
        notified.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn one_failure_is_retried() {
    let failure = SourceError::Windows {
        call: "Fake",
        code: 5,
    };
    let (go, wait) = mpsc::channel::<()>();
    let (collector, notified) = start(FAST, {
        let failure = failure.clone();
        move |call| match call {
            2 => Err(failure.clone()),
            3 => wait.recv().map_err(|_| failure.clone()),
            _ => Ok(()),
        }
    });
    notified.recv_timeout(PATIENCE).unwrap();
    notified.recv_timeout(PATIENCE).unwrap();
    assert_eq!(collector.error().as_deref(), Some(&failure));
    assert_eq!(collector.latest().unwrap().seq, 1);
    go.send(()).unwrap();
    notified.recv_timeout(PATIENCE).unwrap();
    assert!(collector.error().is_none());
    assert!(collector.latest().unwrap().seq >= 2);
}

#[test]
fn start_returns_while_source_opens() {
    let started = Instant::now();
    let (collector, notified) = start_opening(
        FAST,
        Box::new(|| {
            thread::sleep(ms(500));
            opened(|_| Ok(()))()
        }),
    );
    assert!(started.elapsed() < ms(100), "{:?}", started.elapsed());
    assert!(collector.latest().is_none());
    notified.recv_timeout(PATIENCE).unwrap();
    assert!(collector.latest().is_some());
}

#[test]
fn reports_why_source_did_not_open() {
    let failure = SourceError::Unsupported {
        reason: "too old".into(),
    };
    let open: OpenSource = Box::new({
        let failure = failure.clone();
        || Err(failure)
    });
    let (collector, notified) = start_opening(FAST, open);
    notified.recv_timeout(PATIENCE).unwrap();
    assert_eq!(collector.error().as_deref(), Some(&failure));
    assert_eq!(
        notified.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn drop_while_opening_returns_at_once() {
    let (release, hang) = mpsc::channel::<()>();
    let open: OpenSource = Box::new(move || {
        let _ = hang.recv();
        opened(|_| Ok(()))()
    });
    let (collector, notified) = start_opening(FAST, open);
    let started = Instant::now();
    drop(collector);
    assert!(started.elapsed() < ms(100), "{:?}", started.elapsed());
    drop(release);
    assert_eq!(
        notified.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn reports_a_panic_as_stopped() {
    let (collector, notified) = start(FAST, |call| {
        assert!(call < 3, "this panic is part of the test");
        Ok(())
    });
    for _ in 0..3 {
        notified.recv_timeout(PATIENCE).unwrap();
    }
    assert_eq!(collector.error().as_deref(), Some(&SourceError::Stopped));
    assert_eq!(collector.latest().unwrap().seq, 2);
}

#[test]
fn unsupported_stops_the_loop() {
    let (calls, called) = mpsc::channel();
    let failure = SourceError::Unsupported {
        reason: "too old".into(),
    };
    let (collector, notified) = start(FAST, {
        let failure = failure.clone();
        move |_| {
            calls.send(()).unwrap();
            Err(failure.clone())
        }
    });
    notified.recv_timeout(PATIENCE).unwrap();
    assert_eq!(collector.error().as_deref(), Some(&failure));
    collector.set_pace(FAST);
    called.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        called.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}
