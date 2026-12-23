//! Numbers as text, the Vietnamese way: a comma before the decimals. And text from other programs,
//! made safe to show.

use std::ffi::OsStr;

use tm_core::{DiskRate, SystemRow};

/// Shown where there is no number.
pub const NOTHING: &str = "–";

const KB: f64 = 1024.0;
const MB: f64 = KB * 1024.0;
const GB: f64 = MB * 1024.0;

/// The first `limit` characters of a text that another program chose.
///
/// Characters that break the line or change the direction of the text become `\u{fffd}`, so that a
/// name cannot pass for another one.
#[must_use]
pub fn shown_text(text: &OsStr, limit: usize) -> String {
    let text = text.to_string_lossy();
    let mut characters = text.chars();
    let mut shown: String = characters
        .by_ref()
        .take(limit)
        .map(|character| {
            if is_unsafe(character) {
                '\u{fffd}'
            } else {
                character
            }
        })
        .collect();
    if characters.next().is_some() {
        shown.push('…');
    }
    shown
}

fn is_unsafe(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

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

/// The whole machine as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    pub cpu: String,
    pub memory: String,
    pub disk_read: String,
    pub disk_write: String,
    pub received: String,
    pub sent: String,
}

impl Overview {
    #[must_use]
    pub fn of(system: &SystemRow) -> Self {
        let disks = system.disks.as_deref();
        let total = |part: fn(&DiskRate) -> u64| rate(disks.map(|all| all.iter().map(part).sum()));
        Self {
            cpu: match system.cpu_percent {
                Some(_) => percent(system.cpu_percent) + "%",
                None => NOTHING.into(),
            },
            memory: match system.memory {
                Some(memory) => {
                    let used = memory.total.saturating_sub(memory.available);
                    format!("{} / {}", bytes(used), bytes(memory.total))
                }
                None => NOTHING.into(),
            },
            disk_read: total(|disk| disk.read_per_sec),
            disk_write: total(|disk| disk.write_per_sec),
            received: rate(system.network.map(|network| network.received_per_sec)),
            sent: rate(system.network.map(|network| network.sent_per_sec)),
        }
    }
}

fn decimals(value: f64, count: usize) -> String {
    format!("{value:.count$}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use tm_core::{Memory, NetworkRate};

    use super::*;

    #[test]
    fn shown_text_replaces_control_characters() {
        let text = "a\nb\0c\td\u{202e}gpj.exe\u{2066}\u{200f}\u{2028}\u{7f}\u{85}";
        assert_eq!(
            shown_text(OsStr::new(text), 100),
            "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}gpj.exe".to_owned() + &"\u{fffd}".repeat(5)
        );
        let harmless = "Tiến trình 日本 👩‍💻 \"C:\\Program Files\\a.exe\" --x";
        assert_eq!(shown_text(OsStr::new(harmless), 100), harmless);
    }

    #[test]
    fn shown_text_stops_at_the_limit() {
        let long = "ế".repeat(32_000);
        let shown = shown_text(OsStr::new(&long), 4096);
        assert_eq!(shown, "ế".repeat(4096) + "…");
        assert_eq!(shown_text(OsStr::new("abc"), 3), "abc");
    }

    #[test]
    fn missing_numbers_show_a_dash() {
        let nothing = Overview::of(&SystemRow::default());
        for text in [
            nothing.cpu,
            nothing.memory,
            nothing.disk_read,
            nothing.disk_write,
            nothing.received,
            nothing.sent,
        ] {
            assert_eq!(text, "–");
        }
    }

    #[test]
    fn overview_adds_up_the_disks() {
        let disk = |id, read_per_sec| DiskRate {
            id,
            read_per_sec,
            write_per_sec: 0,
            busy_percent: 0.0,
        };
        let system = SystemRow {
            cpu_percent: Some(12.5),
            core_percent: vec![],
            memory: Some(Memory {
                total: 32 << 30,
                available: 16 << 30,
                commit_used: 0,
                commit_limit: 0,
            }),
            disks: Some(vec![disk(0, 1 << 20), disk(1, 2 << 20)]),
            network: Some(NetworkRate {
                received_per_sec: 1 << 20,
                sent_per_sec: 20_480,
            }),
        };
        assert_eq!(
            Overview::of(&system),
            Overview {
                cpu: "12,5%".into(),
                memory: "16,00 GB / 32,00 GB".into(),
                disk_read: "3,0 MB/s".into(),
                disk_write: "0".into(),
                received: "1,0 MB/s".into(),
                sent: "20 KB/s".into(),
            }
        );
    }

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
