//! How strongly a number of the table is coloured, from 0 for not at all.

/// So many different strengths.
pub const LEVELS: usize = 5;

type Limits = [f64; LEVELS - 1];

/// Percent of every processor.
const CPU: Limits = [1.0, 5.0, 10.0, 20.0];
/// Percent of the memory of the machine.
const MEMORY: Limits = [0.3, 1.0, 3.0, 6.0];
/// Bytes per second: 64 KB, 512 KB, 4 MB, 32 MB.
const IO: Limits = [65_536.0, 524_288.0, 4_194_304.0, 33_554_432.0];

fn level(value: f64, limits: Limits) -> usize {
    limits.iter().filter(|&&limit| value >= limit).count()
}

#[must_use]
pub fn cpu(percent: Option<f32>) -> usize {
    percent.map_or(0, |percent| level(percent.into(), CPU))
}

/// 0 while the memory of the machine is unknown.
#[must_use]
pub fn memory(bytes: u64, total: Option<u64>) -> usize {
    total.filter(|&total| total > 0).map_or(0, |total| {
        level(bytes as f64 / total as f64 * 100.0, MEMORY)
    })
}

#[must_use]
pub fn io(per_sec: Option<u64>) -> usize {
    per_sec.map_or(0, |per_sec| level(per_sec as f64, IO))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_is_stronger() {
        let levels = [0.0, 0.9, 1.0, 5.0, 10.0, 19.9, 20.0, 100.0].map(|value| cpu(Some(value)));
        assert_eq!(levels, [0, 0, 1, 2, 3, 3, 4, 4]);
        let levels = [0, 100_000, 600_000, 5_000_000, 1 << 40].map(|value| io(Some(value)));
        assert_eq!(levels, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn memory_is_measured_against_the_machine() {
        let gigabyte = 1 << 30;
        assert_eq!(memory(gigabyte, Some(4 * gigabyte)), 4);
        assert_eq!(memory(gigabyte, Some(64 * gigabyte)), 2);
        assert_eq!(memory(0, Some(gigabyte)), 0);
    }

    #[test]
    fn unknown_numbers_have_no_colour() {
        let levels = [cpu(None), io(None), memory(5, None), memory(5, Some(0))];
        assert_eq!(levels, [0; 4]);
    }
}
