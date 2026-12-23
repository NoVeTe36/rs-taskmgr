//! The last minute of the whole machine, for charts. Only in memory.

use std::collections::VecDeque;
use std::time::Duration;

use crate::snapshot::SystemRow;

/// How far back the history goes.
pub const HISTORY: Duration = Duration::from_secs(60);
/// Samples this far apart have a pause between them. The slowest pace rests for 2 seconds.
const PAUSE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    /// Percent of every processor.
    Cpu,
    /// Percent of the memory in use.
    Memory,
    /// Bytes read and written per second, on every disk.
    Disk,
    /// Bytes received and sent per second.
    Network,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Duration,
    cpu: Option<f32>,
    memory: Option<f32>,
    disk: Option<f32>,
    network: Option<f32>,
}

impl Sample {
    fn new(at: Duration, system: &SystemRow) -> Self {
        let memory = system.memory.filter(|memory| memory.total > 0);
        let disks = system.disks.as_deref();
        Self {
            at,
            cpu: system.cpu_percent,
            memory: memory.map(|memory| {
                let used = memory.total.saturating_sub(memory.available);
                (used as f64 / memory.total as f64 * 100.0) as f32
            }),
            disk: disks.map(|disks| {
                let rates = disks
                    .iter()
                    .map(|disk| disk.read_per_sec as f32 + disk.write_per_sec as f32);
                rates.sum()
            }),
            network: system
                .network
                .map(|network| network.received_per_sec as f32 + network.sent_per_sec as f32),
        }
    }

    fn value(&self, series: Series) -> Option<f32> {
        match series {
            Series::Cpu => self.cpu,
            Series::Memory => self.memory,
            Series::Disk => self.disk,
            Series::Network => self.network,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct History {
    /// From old to new.
    samples: VecDeque<Sample>,
}

impl History {
    /// Adds the numbers of a snapshot, and forgets what is older than [`HISTORY`] by then.
    pub fn push(&mut self, at: Duration, system: &SystemRow) {
        self.samples.push_back(Sample::new(at, system));
        self.samples
            .retain(|sample| sample.at <= at && at - sample.at <= HISTORY);
    }

    /// Where each value is in the minute before `now`, from 0 to 1 for now, and the value.
    ///
    /// `None` interrupts the line: there was a pause, or Windows gave no number.
    pub fn points(
        &self,
        series: Series,
        now: Duration,
    ) -> impl Iterator<Item = (f32, Option<f32>)> {
        let place =
            move |at: Duration| 1.0 - now.saturating_sub(at).as_secs_f32() / HISTORY.as_secs_f32();
        let mut before = None;
        let samples = self.samples.iter();
        samples
            .filter(move |sample| now.saturating_sub(sample.at) <= HISTORY)
            .flat_map(move |sample| {
                let since = before.replace(sample.at);
                let pause = since.filter(|&since| sample.at - since >= PAUSE);
                let gap = pause.map(|since| (place(since), None));
                let point = (place(sample.at), sample.value(series));
                gap.into_iter().chain([point])
            })
    }

    /// The largest value in the minute before `now`, or 0 without any.
    #[must_use]
    pub fn largest(&self, series: Series, now: Duration) -> f32 {
        let values = self.points(series, now).filter_map(|(_, value)| value);
        values.fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiskRate, Memory, NetworkRate};

    const fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn cpu(percent: f32) -> SystemRow {
        SystemRow {
            cpu_percent: Some(percent),
            ..SystemRow::default()
        }
    }

    #[test]
    fn keeps_sixty_seconds() {
        for pace in [1, 2] {
            let mut history = History::default();
            for at in (0..=200).step_by(pace) {
                history.push(seconds(at), &cpu(at as f32));
            }
            let points: Vec<_> = history.points(Series::Cpu, seconds(200)).collect();
            assert_eq!(points.len(), 60 / pace + 1);
            assert_eq!(
                history.samples.len(),
                points.len(),
                "old samples are let go"
            );
            assert_eq!(points.first(), Some(&(0.0, Some(140.0))));
            assert_eq!(points.last(), Some(&(1.0, Some(200.0))));
        }
    }

    #[test]
    fn gaps_stay_gaps() {
        let mut history = History::default();
        history.push(seconds(10), &cpu(1.0));
        history.push(seconds(12), &SystemRow::default());
        history.push(seconds(14), &cpu(2.0));
        // Paused for half a minute.
        history.push(seconds(44), &cpu(3.0));
        let values: Vec<_> = history
            .points(Series::Cpu, seconds(44))
            .map(|(_, value)| value)
            .collect();
        assert_eq!(values, [Some(1.0), None, Some(2.0), None, Some(3.0)]);
    }

    #[test]
    fn older_time_starts_again() {
        let mut history = History::default();
        history.push(seconds(100), &cpu(1.0));
        history.push(seconds(5), &cpu(2.0));
        assert_eq!(history.points(Series::Cpu, seconds(5)).count(), 1);
    }

    #[test]
    fn every_series_has_its_own_numbers() {
        let disk = |id| DiskRate {
            id,
            read_per_sec: 100,
            write_per_sec: 50,
            busy_percent: 0.0,
        };
        let system = SystemRow {
            cpu_percent: Some(7.0),
            core_percent: Vec::new(),
            memory: Some(Memory {
                total: 200,
                available: 50,
                commit_used: 0,
                commit_limit: 0,
            }),
            disks: Some(vec![disk(0), disk(1)]),
            network: Some(NetworkRate {
                received_per_sec: 3,
                sent_per_sec: 4,
            }),
        };
        let mut history = History::default();
        history.push(seconds(1), &system);
        let largest = |series| history.largest(series, seconds(1));
        assert_eq!(largest(Series::Cpu), 7.0);
        assert_eq!(largest(Series::Memory), 75.0);
        assert_eq!(largest(Series::Disk), 300.0);
        assert_eq!(largest(Series::Network), 7.0);
        assert_eq!(History::default().largest(Series::Cpu, seconds(1)), 0.0);
    }
}
