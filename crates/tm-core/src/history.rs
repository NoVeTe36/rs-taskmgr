//! The last minute of the whole machine, for charts. Only in memory.

use std::collections::VecDeque;
use std::time::Duration;

use crate::snapshot::SystemRow;

/// How far back the history goes.
pub const HISTORY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    /// Percent of every processor.
    Cpu,
    /// Percent of the memory in use.
    Memory,
    /// Percent of the time that the disk with this number was busy.
    Disk(u32),
    /// The same percent of the disk that was busiest just then.
    BusiestDisk,
    /// Bytes received and sent per second.
    Network,
    /// Percent of the busiest engine of the graphics adapter with this LUID.
    Gpu(u64),
    /// The same percent of the graphics adapter that was busiest just then.
    BusiestGpu,
}

#[derive(Clone, Debug)]
struct Sample {
    at: Duration,
    cpu: Option<f32>,
    memory: Option<f32>,
    network: Option<f32>,
    disks: Vec<(u32, f32)>,
    gpus: Vec<(u64, f32)>,
}

impl Sample {
    fn new(at: Duration, system: &SystemRow) -> Self {
        let memory = system.memory.filter(|memory| memory.total > 0);
        Self {
            at,
            cpu: system.cpu_percent,
            memory: memory.map(|memory| {
                let used = memory.total.saturating_sub(memory.available);
                (used as f64 / memory.total as f64 * 100.0) as f32
            }),
            network: system
                .network
                .map(|network| network.received_per_sec as f32 + network.sent_per_sec as f32),
            disks: system
                .disks
                .iter()
                .flatten()
                .filter_map(|disk| Some((disk.id, disk.rate?.busy_percent)))
                .collect(),
            gpus: system
                .gpus
                .iter()
                .filter_map(|gpu| Some((gpu.luid, gpu.busy_percent?)))
                .collect(),
        }
    }

    fn value(&self, series: Series) -> Option<f32> {
        match series {
            Series::Cpu => self.cpu,
            Series::Memory => self.memory,
            Series::Network => self.network,
            Series::Disk(id) => value_of(&self.disks, id),
            Series::Gpu(luid) => value_of(&self.gpus, luid),
            Series::BusiestDisk => largest_of(&self.disks),
            Series::BusiestGpu => largest_of(&self.gpus),
        }
    }
}

fn value_of<Id: PartialEq>(values: &[(Id, f32)], id: Id) -> Option<f32> {
    let of_id = values.iter().find(|(known, _)| *known == id);
    of_id.map(|(_, value)| *value)
}

fn largest_of<Id>(values: &[(Id, f32)]) -> Option<f32> {
    values.iter().map(|(_, value)| *value).reduce(f32::max)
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
    /// `None` interrupts the line: Windows gave no number. A pause does not, because the number
    /// after it is the average since then.
    pub fn points(
        &self,
        series: Series,
        now: Duration,
    ) -> impl Iterator<Item = (f32, Option<f32>)> {
        let place =
            move |at: Duration| 1.0 - now.saturating_sub(at).as_secs_f32() / HISTORY.as_secs_f32();
        let samples = self.samples.iter();
        samples
            .filter(move |sample| now.saturating_sub(sample.at) <= HISTORY)
            .map(move |sample| (place(sample.at), sample.value(series)))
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
    use crate::{DiskRate, DiskRow, GpuLoad, GpuMemory, Memory, NetworkRate};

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
    fn only_unknown_numbers_make_a_gap() {
        let mut history = History::default();
        history.push(seconds(10), &cpu(1.0));
        history.push(seconds(12), &SystemRow::default());
        history.push(seconds(14), &cpu(2.0));
        // Paused for half a minute: the number is the average since then.
        history.push(seconds(44), &cpu(3.0));
        let values: Vec<_> = history
            .points(Series::Cpu, seconds(44))
            .map(|(_, value)| value)
            .collect();
        assert_eq!(values, [Some(1.0), None, Some(2.0), Some(3.0)]);
        let of_disks = history.points(Series::BusiestDisk, seconds(44));
        assert_eq!(of_disks.filter_map(|(_, value)| value).count(), 0);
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
        let disk = |id, busy_percent| DiskRow {
            id,
            rate: Some(DiskRate {
                read_per_sec: 100,
                write_per_sec: 50,
                busy_percent,
            }),
        };
        let gpu = |luid, busy_percent| GpuLoad {
            luid,
            name: "GPU".into(),
            busy_percent,
            dedicated: GpuMemory::default(),
            shared: GpuMemory::default(),
            temperature: None,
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
            disks: Some(vec![disk(0, 30.0), disk(2, 20.0)]),
            network: Some(NetworkRate {
                received_per_sec: 3,
                sent_per_sec: 4,
            }),
            volumes: Vec::new(),
            gpus: vec![gpu(5, Some(60.0)), gpu(6, None)],
        };
        let mut history = History::default();
        history.push(seconds(1), &system);
        let largest = |series| history.largest(series, seconds(1));
        assert_eq!(largest(Series::Cpu), 7.0);
        assert_eq!(largest(Series::Memory), 75.0);
        assert_eq!(largest(Series::Disk(0)), 30.0);
        assert_eq!(largest(Series::Disk(2)), 20.0);
        assert_eq!(largest(Series::Disk(1)), 0.0);
        assert_eq!(largest(Series::Gpu(5)), 60.0);
        assert_eq!(largest(Series::Gpu(6)), 0.0);
        assert_eq!(largest(Series::Network), 7.0);
        assert_eq!(largest(Series::BusiestDisk), 30.0);
        assert_eq!(largest(Series::BusiestGpu), 60.0);
        assert_eq!(History::default().largest(Series::Cpu, seconds(1)), 0.0);
    }
}
