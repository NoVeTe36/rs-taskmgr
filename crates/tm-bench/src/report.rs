//! What `watch` measured, summed up.

use std::collections::BTreeMap;
use std::time::Duration;

/// Time between two samples of `watch`.
pub const SAMPLE_WINDOW: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// Bytes in RAM that no other process shares: Task Manager's "Memory" column.
    pub private_working_set: u64,
    /// Percent of one core, averaged over the window.
    pub cpu_percent: f64,
    /// TCP and UDP endpoints, IPv4 and IPv6, listening ones included.
    pub sockets: u32,
    /// Open kernel handles.
    pub handles: u32,
    /// When the sample ended, counted from any fixed moment.
    pub at: Duration,
    /// CPU time the process has used in its whole life.
    pub cpu_time: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchReport {
    pub samples: usize,
    pub memory_median: u64,
    pub memory_max: u64,
    pub cpu_median: f64,
    pub cpu_max: f64,
    pub sockets_max: u32,
    pub handles_first: u32,
    pub handles_last: u32,
    pub memory_first: u64,
    pub memory_last: u64,
    /// Over the whole watch, the time between windows included.
    pub cpu_mean: f64,
}

impl WatchReport {
    /// `None` when there is nothing to sum up.
    pub fn new(samples: &[Sample]) -> Option<Self> {
        let (first, last) = (samples.first()?, samples.last()?);
        let mut memory: Vec<u64> = samples.iter().map(|s| s.private_working_set).collect();
        let mut cpu: Vec<f64> = samples.iter().map(|s| s.cpu_percent).collect();
        memory.sort_unstable();
        cpu.sort_by(f64::total_cmp);
        let middle = samples.len().saturating_sub(1) / 2;
        Some(Self {
            samples: samples.len(),
            memory_median: *memory.get(middle)?,
            memory_max: *memory.last()?,
            cpu_median: *cpu.get(middle)?,
            cpu_max: *cpu.last()?,
            sockets_max: samples.iter().map(|s| s.sockets).max()?,
            handles_first: first.handles,
            handles_last: last.handles,
            memory_first: first.private_working_set,
            memory_last: last.private_working_set,
            cpu_mean: mean_cpu(first, last),
        })
    }

    pub fn to_json(&self) -> String {
        format!(
            r#"{{
  "samples": {},
  "private_working_set_median_bytes": {},
  "private_working_set_max_bytes": {},
  "private_working_set_first_bytes": {},
  "private_working_set_last_bytes": {},
  "cpu_mean_percent_of_one_core": {:.3},
  "cpu_median_percent_of_one_core": {:.3},
  "cpu_max_percent_of_one_core": {:.3},
  "sockets_max": {},
  "handles_first": {},
  "handles_last": {},
  "note": "Sampled every {} ms: a connection shorter than {} ms can be missed."
}}
"#,
            self.samples,
            self.memory_median,
            self.memory_max,
            self.memory_first,
            self.memory_last,
            self.cpu_mean,
            self.cpu_median,
            self.cpu_max,
            self.sockets_max,
            self.handles_first,
            self.handles_last,
            SAMPLE_WINDOW.as_millis(),
            SAMPLE_WINDOW.as_millis(),
        )
    }
}

fn mean_cpu(first: &Sample, last: &Sample) -> f64 {
    let elapsed = last.at.saturating_sub(first.at);
    if elapsed.is_zero() {
        return last.cpu_percent;
    }
    let used = last.cpu_time.saturating_sub(first.cpu_time);
    100.0 * used.as_secs_f64() / elapsed.as_secs_f64()
}

/// Processor cycles used up to one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cycles {
    /// What one processor could have used until then.
    pub clock: u64,
    pub process: u64,
    /// Name and cycles, by thread id.
    pub threads: BTreeMap<u32, (String, u64)>,
}

impl Cycles {
    /// What was used from `self` to `later`, in percent of one core: the whole process, and then its
    /// threads, the busiest one first.
    pub fn to_json(&self, later: &Self) -> String {
        let clock = later.clock.saturating_sub(self.clock).max(1) as f64;
        let percent = |from: u64, to: u64| 100.0 * to.saturating_sub(from) as f64 / clock;
        let mut threads: Vec<_> = later
            .threads
            .iter()
            .map(|(id, (name, to))| {
                // A thread that is new since then started at zero.
                let from = self.threads.get(id).map_or(0, |(_, cycles)| *cycles);
                (percent(from, *to), name)
            })
            .collect();
        threads.sort_by(|a, b| b.0.total_cmp(&a.0));
        let threads: Vec<_> = threads
            .iter()
            .map(|(percent, name)| format!("[{name:?}, {percent:.3}]"))
            .collect();
        format!(
            "{{ \"cycles_percent_of_one_core\": {:.3}, \"threads\": [{}] }}\n",
            percent(self.process, later.process),
            threads.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_count_what_was_used_in_between() {
        let thread = |name: &str, cycles| (name.to_owned(), cycles);
        let before = Cycles {
            clock: 1_000,
            process: 500,
            threads: BTreeMap::from([(1, thread("main", 400)), (2, thread("gone", 100))]),
        };
        let after = Cycles {
            clock: 3_000,
            process: 700,
            threads: BTreeMap::from([(1, thread("main", 420)), (3, thread("new", 180))]),
        };
        assert_eq!(
            before.to_json(&after),
            "{ \"cycles_percent_of_one_core\": 10.000, \
             \"threads\": [[\"new\", 9.000], [\"main\", 1.000]] }\n"
        );
    }

    fn sample(private_working_set: u64, cpu_percent: f64, sockets: u32) -> Sample {
        Sample {
            private_working_set,
            cpu_percent,
            sockets,
            handles: 7,
            at: Duration::ZERO,
            cpu_time: Duration::ZERO,
        }
    }

    #[test]
    fn a_single_socket_in_any_sample_shows() {
        let report =
            WatchReport::new(&[sample(30, 0.0, 0), sample(10, 4.0, 1), sample(20, 2.0, 0)])
                .unwrap();
        assert_eq!(report.samples, 3);
        assert_eq!((report.memory_median, report.memory_max), (20, 30));
        assert_eq!((report.cpu_median, report.cpu_max), (2.0, 4.0));
        assert_eq!(report.sockets_max, 1);
    }

    #[test]
    fn handles_are_first_and_last_not_the_middle() {
        let with = |handles| Sample {
            handles,
            ..sample(1, 0.0, 0)
        };
        let report = WatchReport::new(&[with(9), with(100), with(12)]).unwrap();
        assert_eq!((report.handles_first, report.handles_last), (9, 12));
        let json = report.to_json();
        assert!(json.contains("\"handles_first\": 9"), "{json}");
        assert!(json.contains("\"handles_last\": 12"), "{json}");
    }

    #[test]
    fn mean_cpu_counts_the_short_bursts() {
        // One window in ten is busy for 60 ms.
        let samples: Vec<_> = (0..=100)
            .map(|number| Sample {
                at: Duration::from_millis(100 * number),
                cpu_time: Duration::from_millis(60 * (number / 10)),
                ..sample(1, 0.0, 0)
            })
            .collect();
        let report = WatchReport::new(&samples).unwrap();
        assert!((report.cpu_mean - 6.0).abs() < 1e-9, "{report:?}");
        let json = report.to_json();
        assert!(
            json.contains("\"cpu_mean_percent_of_one_core\": 6.000"),
            "{json}"
        );
        assert_eq!(
            WatchReport::new(&[sample(1, 3.0, 0)]).unwrap().cpu_mean,
            3.0
        );
    }

    #[test]
    fn memory_shows_where_it_started_and_ended() {
        let samples = [sample(10, 0.0, 0), sample(90, 0.0, 0), sample(30, 0.0, 0)];
        let json = WatchReport::new(&samples).unwrap().to_json();
        assert!(
            json.contains("\"private_working_set_first_bytes\": 10"),
            "{json}"
        );
        assert!(
            json.contains("\"private_working_set_last_bytes\": 30"),
            "{json}"
        );
    }

    #[test]
    fn no_samples_is_no_report() {
        assert_eq!(WatchReport::new(&[]), None);
    }

    #[test]
    fn json_says_what_sampling_can_miss() {
        let json = WatchReport::new(&[sample(1024, 0.5, 0)]).unwrap().to_json();
        assert!(
            json.contains("\"private_working_set_median_bytes\": 1024"),
            "{json}"
        );
        assert!(json.contains("\"sockets_max\": 0"), "{json}");
        assert!(json.contains("shorter than 100 ms can be missed"), "{json}");
    }
}
