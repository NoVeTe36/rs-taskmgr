//! What the page about the whole machine says, as text.

use std::ffi::OsStr;
use std::time::Duration;

use tm_core::{GpuLoad, GpuMemory, History, Series, SystemRow};

use crate::format::{NOTHING, bytes, percent, rate, shown_text, temperature};
use crate::text;

const NAME_LIMIT: usize = 100;

/// A part of the machine in the list at the left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub series: Series,
    pub name: String,
    pub lines: Vec<String>,
}

/// Everything about one part of the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub kind: String,
    /// What the chart shows.
    pub axis: &'static str,
    /// The value at the upper edge of the chart.
    pub top: String,
    pub facts: Vec<(&'static str, String)>,
}

/// The parts of the machine, from the first to the last.
#[must_use]
pub fn cards(system: &SystemRow) -> Vec<Card> {
    let card = |series, name: String, lines| Card {
        series,
        name,
        lines,
    };
    let used = memory_used(system);
    let mut cards = vec![
        card(
            Series::Cpu,
            text::CPU.into(),
            vec![with_sign(system.cpu_percent)],
        ),
        card(
            Series::Memory,
            text::MEMORY.into(),
            vec![used_of(used), with_sign(used.map(share))],
        ),
    ];
    cards.extend(system.disks.iter().flatten().map(|disk| {
        let moved = disk
            .rate
            .map(|rate| rate.read_per_sec.saturating_add(rate.write_per_sec));
        let busy = disk.rate.map(|rate| rate.busy_percent);
        let lines = vec![with_sign(busy), rate(moved)];
        card(Series::Disk(disk.id), disk_name(system, disk.id), lines)
    }));
    let (received, sent) = network(system);
    let lines = vec![format!("↓ {received}"), format!("↑ {sent}")];
    cards.push(card(Series::Network, text::NETWORK.into(), lines));
    cards.extend(system.gpus.iter().enumerate().map(|(position, gpu)| {
        let heat = gpu.temperature.map(|tenths| temperature(Some(tenths)));
        let load = with_sign(gpu.busy_percent);
        let lines = match heat {
            Some(heat) => vec![adapter_name(gpu), format!("{load} ({heat})")],
            None => vec![adapter_name(gpu), load],
        };
        card(Series::Gpu(gpu.luid), text::gpu(position), lines)
    }));
    cards
}

/// `count` is the number of processes. `None` if the machine has no such part any more.
#[must_use]
pub fn part(
    series: Series,
    system: &SystemRow,
    history: &History,
    now: Duration,
    count: usize,
) -> Option<Part> {
    let peak = history
        .points(series, now)
        .filter_map(|(_, value)| value)
        .reduce(f32::max);
    let full = || "100%".to_owned();
    Some(match series {
        Series::Cpu => Part {
            name: text::CPU.into(),
            kind: match system.core_percent.len() {
                0 => String::new(),
                cores => text::processors(cores),
            },
            axis: text::USAGE_AXIS,
            top: full(),
            facts: vec![
                (text::USAGE, with_sign(system.cpu_percent)),
                (text::PROCESSES, count.to_string()),
                (text::PEAK, with_sign(peak)),
            ],
        },
        Series::Memory => {
            let used = memory_used(system);
            let memory = system.memory;
            let amount = |bytes_of: Option<u64>| bytes_of.map_or(NOTHING.into(), bytes);
            let commit = memory.map(|memory| GpuMemory {
                used: memory.commit_used,
                total: memory.commit_limit,
            });
            Part {
                name: text::MEMORY.into(),
                kind: amount(used.map(|used| used.total)),
                axis: text::MEMORY_AXIS,
                top: full(),
                facts: vec![
                    (text::IN_USE, amount(used.map(|used| used.used))),
                    (text::FREE, amount(memory.map(|memory| memory.available))),
                    (text::SHARE, with_sign(used.map(share))),
                    (text::COMMITTED, used_of(commit)),
                ],
            }
        }
        Series::Disk(id) => {
            let disk = system.disks.iter().flatten().find(|disk| disk.id == id)?;
            Part {
                name: disk_name(system, id),
                kind: String::new(),
                axis: text::DISK_AXIS,
                top: full(),
                facts: vec![
                    (
                        text::BUSY,
                        with_sign(disk.rate.map(|rate| rate.busy_percent)),
                    ),
                    (text::READ, rate(disk.rate.map(|rate| rate.read_per_sec))),
                    (
                        text::WRITTEN,
                        rate(disk.rate.map(|rate| rate.write_per_sec)),
                    ),
                ],
            }
        }
        Series::Network => {
            let (received, sent) = network(system);
            let peak = rate(peak.map(|peak| peak as u64));
            Part {
                name: text::NETWORK.into(),
                kind: text::WHOLE_MACHINE.into(),
                axis: text::NETWORK_AXIS,
                top: peak.clone(),
                facts: vec![
                    (text::RECEIVED, received),
                    (text::SENT, sent),
                    (text::PEAK, peak),
                ],
            }
        }
        Series::Gpu(luid) => {
            let position = system.gpus.iter().position(|gpu| gpu.luid == luid)?;
            let gpu = system.gpus.get(position)?;
            // An adapter without memory of its own takes it from the machine.
            let memory = |memory: GpuMemory| used_of(Some(memory).filter(|all| all.total > 0));
            Part {
                name: text::gpu(position),
                kind: adapter_name(gpu),
                axis: text::USAGE_AXIS,
                top: full(),
                facts: vec![
                    (text::USAGE, with_sign(gpu.busy_percent)),
                    (text::DEDICATED, memory(gpu.dedicated)),
                    (text::SHARED, memory(gpu.shared)),
                    (text::TEMPERATURE, temperature(gpu.temperature)),
                ],
            }
        }
    })
}

/// The totals above the table: processors and memory in percent.
#[must_use]
pub fn totals(system: &SystemRow) -> (String, String) {
    (
        with_sign(system.cpu_percent),
        with_sign(memory_used(system).map(share)),
    )
}

fn with_sign(value: Option<f32>) -> String {
    match value {
        Some(_) => percent(value) + "%",
        None => NOTHING.into(),
    }
}

fn memory_used(system: &SystemRow) -> Option<GpuMemory> {
    let memory = system.memory.filter(|memory| memory.total > 0)?;
    Some(GpuMemory {
        used: memory.total.saturating_sub(memory.available),
        total: memory.total,
    })
}

fn share(memory: GpuMemory) -> f32 {
    (memory.used as f64 / memory.total as f64 * 100.0) as f32
}

fn used_of(memory: Option<GpuMemory>) -> String {
    memory.map_or(NOTHING.into(), |GpuMemory { used, total }| {
        format!("{} / {}", bytes(used), bytes(total))
    })
}

fn network(system: &SystemRow) -> (String, String) {
    (
        rate(system.network.map(|network| network.received_per_sec)),
        rate(system.network.map(|network| network.sent_per_sec)),
    )
}

/// With the drives on it, as `Đĩa 0 (C: D:)`.
fn disk_name(system: &SystemRow, id: u32) -> String {
    let volumes = system.volumes.iter().filter(|volume| volume.disk == id);
    let letters: Vec<_> = volumes
        .map(|volume| format!("{}:", volume.letter))
        .collect();
    if letters.is_empty() {
        format!("{} {id}", text::DISK)
    } else {
        format!("{} {id} ({})", text::DISK, letters.join(" "))
    }
}

fn adapter_name(gpu: &GpuLoad) -> String {
    shown_text(OsStr::new(&*gpu.name), NAME_LIMIT)
}

#[cfg(test)]
mod tests {
    use tm_core::{DiskRate, DiskRow, Memory, NetworkRate, Volume};

    use super::*;

    fn machine() -> SystemRow {
        let disk = |id| DiskRow {
            id,
            rate: Some(DiskRate {
                read_per_sec: 3 << 20,
                write_per_sec: 1 << 20,
                busy_percent: 12.0,
            }),
        };
        let volume = |letter, disk| Volume { letter, disk };
        SystemRow {
            cpu_percent: Some(12.5),
            core_percent: vec![12.5; 16],
            memory: Some(Memory {
                total: 32 << 30,
                available: 8 << 30,
                commit_used: 30 << 30,
                commit_limit: 40 << 30,
            }),
            disks: Some(vec![disk(0), disk(2)]),
            volumes: vec![volume('C', 0), volume('D', 0)],
            network: Some(NetworkRate {
                received_per_sec: 1 << 20,
                sent_per_sec: 20_480,
            }),
            gpus: vec![GpuLoad {
                luid: 7,
                name: "Card\u{202e} X".into(),
                busy_percent: Some(3.0),
                dedicated: GpuMemory {
                    used: 1 << 30,
                    total: 4 << 30,
                },
                shared: GpuMemory { used: 0, total: 0 },
                temperature: Some(455),
            }],
        }
    }

    #[test]
    fn every_part_has_a_card() {
        let cards = cards(&machine());
        let shown: Vec<_> = cards
            .iter()
            .map(|card| (card.series, &*card.name, card.lines.join("|")))
            .collect();
        let expected = [
            (Series::Cpu, "CPU", "12,5%"),
            (Series::Memory, "RAM", "24,00 GB / 32,00 GB|75,0%"),
            (Series::Disk(0), "Đĩa 0 (C: D:)", "12,0%|4,0 MB/s"),
            (Series::Disk(2), "Đĩa 2", "12,0%|4,0 MB/s"),
            (Series::Network, "Mạng", "↓ 1,0 MB/s|↑ 20 KB/s"),
            (Series::Gpu(7), "GPU 0", "Card\u{fffd} X|3,0% (46 °C)"),
        ];
        let expected = expected.map(|(series, name, lines)| (series, name, lines.to_owned()));
        assert_eq!(shown, expected);
    }

    #[test]
    fn unknown_numbers_show_a_dash() {
        let system = SystemRow::default();
        let cards = cards(&system);
        let lines: Vec<_> = cards.iter().map(|card| card.lines.join("|")).collect();
        assert_eq!(lines, ["–", "–|–", "↓ –|↑ –"]);
        for card in cards {
            let history = History::default();
            let part = part(card.series, &system, &history, Duration::ZERO, 0).unwrap();
            let facts = part
                .facts
                .iter()
                .filter(|(name, _)| *name != text::PROCESSES);
            for (name, value) in facts {
                assert_eq!(value, "–", "{name}");
            }
        }
    }

    #[test]
    fn facts_are_about_the_chosen_part() {
        let system = machine();
        let mut history = History::default();
        let mut busier = system.clone();
        busier.cpu_percent = Some(80.0);
        busier.network = Some(NetworkRate {
            received_per_sec: 5 << 20,
            sent_per_sec: 0,
        });
        history.push(Duration::from_secs(1), &busier);
        history.push(Duration::from_secs(2), &system);
        let facts = |series| {
            let part = part(series, &system, &history, Duration::from_secs(2), 300).unwrap();
            let facts: Vec<_> = part.facts.into_iter().map(|(_, value)| value).collect();
            (part.kind, part.top, facts.join("|"))
        };
        let expected = |kind: &str, top: &str, facts: &str| (kind.into(), top.into(), facts.into());
        assert_eq!(
            facts(Series::Cpu),
            expected("16 luồng xử lý", "100%", "12,5%|300|80,0%")
        );
        assert_eq!(
            facts(Series::Memory),
            expected(
                "32,00 GB",
                "100%",
                "24,00 GB|8,00 GB|75,0%|30,00 GB / 40,00 GB"
            )
        );
        assert_eq!(
            facts(Series::Disk(2)),
            expected("", "100%", "12,0%|3,0 MB/s|1,0 MB/s")
        );
        assert_eq!(
            facts(Series::Network),
            expected("Cả máy", "5,0 MB/s", "1,0 MB/s|20 KB/s|5,0 MB/s")
        );
        assert_eq!(
            facts(Series::Gpu(7)),
            expected("Card\u{fffd} X", "100%", "3,0%|1,00 GB / 4,00 GB|–|46 °C")
        );
    }

    #[test]
    fn part_that_is_gone_has_nothing_to_say() {
        let history = History::default();
        for series in [Series::Disk(1), Series::Gpu(1)] {
            assert_eq!(part(series, &machine(), &history, Duration::ZERO, 0), None);
        }
    }
}
