//! Percentiles of a repeated call.

use std::time::{Duration, Instant};

/// How long a call took, over many rounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub p50: Duration,
    pub p99: Duration,
    pub max: Duration,
}

impl Timing {
    /// Times `rounds` calls. `None` for no rounds.
    pub fn of<T>(rounds: usize, mut call: impl FnMut() -> T) -> Option<Self> {
        let times = (0..rounds).map(|_| {
            let start = Instant::now();
            std::hint::black_box(call());
            start.elapsed()
        });
        Self::from_times(times.collect())
    }

    /// Nearest-rank percentiles. `None` for no times.
    pub fn from_times(mut times: Vec<Duration>) -> Option<Self> {
        times.sort_unstable();
        let rank =
            |percent: usize| times.get((times.len() * percent).div_ceil(100).checked_sub(1)?);
        Some(Self {
            p50: *rank(50)?,
            p99: *rank(99)?,
            max: *times.last()?,
        })
    }

    pub fn to_json(self) -> String {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        format!(
            r#"{{ "p50_ms": {:.3}, "p99_ms": {:.3}, "max_ms": {:.3} }}"#,
            ms(self.p50),
            ms(self.p99),
            ms(self.max)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_are_nearest_rank() {
        let times = (1..=200).rev().map(Duration::from_millis).collect();
        let timing = Timing::from_times(times).unwrap();
        assert_eq!(
            timing.to_json(),
            r#"{ "p50_ms": 100.000, "p99_ms": 198.000, "max_ms": 200.000 }"#
        );
        assert_eq!(Timing::from_times(vec![]), None);
    }
}
