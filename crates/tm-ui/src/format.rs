//! Numbers as text, the Vietnamese way: a comma before the decimals.

/// Shown where there is no number.
pub const NOTHING: &str = "–";

const KB: f64 = 1024.0;
const MB: f64 = KB * 1024.0;
const GB: f64 = MB * 1024.0;

#[must_use]
pub fn percent(value: Option<f32>) -> String {
    match value {
        None => NOTHING.into(),
        Some(value) if value < 0.05 => "0".into(),
        Some(value) if value >= 99.95 => "100".into(),
        Some(value) => decimals(value.into(), 1),
    }
}

/// 1 KB is 1,024 bytes, as everywhere in Windows.
#[must_use]
pub fn bytes(value: u64) -> String {
    let value = value as f64;
    // Each limit is where rounding would reach the next unit or one digit more.
    if value < 1023.5 * KB {
        // Something is never shown as nothing.
        format!(
            "{} KB",
            decimals((value / KB).max(f64::from(value > 0.0)), 0)
        )
    } else if value < 99.95 * MB {
        format!("{} MB", decimals(value / MB, 1))
    } else if value < 1023.5 * MB {
        format!("{} MB", decimals(value / MB, 0))
    } else {
        format!("{} GB", decimals(value / GB, 2))
    }
}

/// Bytes per second.
#[must_use]
pub fn rate(value: Option<u64>) -> String {
    match value {
        None => NOTHING.into(),
        Some(0) => "0".into(),
        Some(value) => bytes(value) + "/s",
    }
}

fn decimals(value: f64, count: usize) -> String {
    format!("{value:.count$}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_has_one_decimal() {
        for (value, text) in [
            (None, "–"),
            (Some(0.0), "0"),
            (Some(0.04), "0"),
            (Some(3.12), "3,1"),
            (Some(99.97), "100"),
            (Some(100.0), "100"),
        ] {
            assert_eq!(percent(value), text, "{value:?}");
        }
    }

    #[test]
    fn bytes_pick_a_unit() {
        for (value, text) in [
            (0, "0 KB"),
            (1, "1 KB"),
            (1024 * 1024 - 1, "1,0 MB"),
            (3_250_586, "3,1 MB"),
            (100 * 1024 * 1024 - 1, "100 MB"),
            (327_155_712, "312 MB"),
            (1024 * 1024 * 1024 - 1, "1,00 GB"),
            (1_524_713_390, "1,42 GB"),
        ] {
            assert_eq!(bytes(value), text, "{value}");
        }
    }

    #[test]
    fn rate_is_per_second() {
        for (value, text) in [
            (None, "–"),
            (Some(0), "0"),
            (Some(20_480), "20 KB/s"),
            (Some(3_250_586), "3,1 MB/s"),
        ] {
            assert_eq!(rate(value), text, "{value:?}");
        }
    }
}
