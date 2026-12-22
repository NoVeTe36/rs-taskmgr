//! What `watch` measured, summed up.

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
}

impl WatchReport {
    /// `None` when there is nothing to sum up.
    pub fn new(samples: &[Sample]) -> Option<Self> {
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
            handles_first: samples.first()?.handles,
            handles_last: samples.last()?.handles,
        })
    }

    pub fn to_json(&self) -> String {
        format!(
            r#"{{
  "samples": {},
  "private_working_set_median_bytes": {},
  "private_working_set_max_bytes": {},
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(private_working_set: u64, cpu_percent: f64, sockets: u32) -> Sample {
        Sample {
            private_working_set,
            cpu_percent,
            sockets,
            handles: 7,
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
