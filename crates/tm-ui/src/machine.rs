//! What the window says about the whole machine, as text.

use std::ffi::OsStr;
use std::time::Duration;

use tm_core::{GpuLoad, GpuMemory, History, Series, SystemRow};

use crate::format::{NOTHING, bytes, percent, rate, shown_text, temperature};
use crate::text;

const NAME_LIMIT: usize = 100;

/// A part of the machine that has a tile at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Cpu,
    Memory,
    Disks,
    Network,
    Gpus,
}

impl Tile {
    /// What its chart shows. Of several disks or adapters, the busiest one.
    #[must_use]
    pub fn series(self) -> Series {
        match self {
            Self::Cpu => Series::Cpu,
            Self::Memory => Series::Memory,
            Self::Disks => Series::BusiestDisk,
            Self::Network => Series::Network,
            Self::Gpus => Series::BusiestGpu,
        }
    }

    /// What it stands for, one by one.
    #[must_use]
    pub fn all(self, system: &SystemRow) -> Vec<Series> {
        match self {
            Self::Cpu | Self::Memory | Self::Network => vec![self.series()],
            Self::Disks => {
                let disks = system.disks.iter().flatten();
                disks.map(|disk| Series::Disk(disk.id)).collect()
            }
            Self::Gpus => {
                let gpus = system.gpus.iter();
                gpus.map(|gpu| Series::Gpu(gpu.luid)).collect()
            }
        }
    }
}

/// The numbers of a tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub tile: Tile,
    pub value: String,
    /// Empty if there is nothing more to say.
    pub note: String,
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

/// The tiles, from the first to the last. A machine without a graphics adapter has none for it.
#[must_use]
pub fn tiles(system: &SystemRow) -> Vec<Summary> {
    let summary = |tile, value, note| Summary { tile, value, note };
    let used = memory_used(system);
    let cores = match system.core_percent.len() {
        0 => String::new(),
        count => text::threads(count),
    };
    let moved = system.disks.iter().flatten().filter_map(|disk| {
        let rate = disk.rate?;
        Some(rate.read_per_sec.saturating_add(rate.write_per_sec))
    });
    let disks = system.disks.iter().flatten().map(|disk| {
        let busy = with_sign(disk.rate.map(|rate| rate.busy_percent));
        match letters(system, disk.id) {
            Some(letters) => format!("{letters} {busy}"),
            None => format!("{} {}: {busy}", text::DISK, disk.id),
        }
    });
    let (received, sent) = network(system);
    let mut tiles = vec![
        summary(Tile::Cpu, with_sign(system.cpu_percent), cores),
        summary(
            Tile::Memory,
            used.map_or(NOTHING.into(), |used| bytes(used.used)),
            used.map_or(String::new(), |used| with_sign(Some(share(used)))),
        ),
        summary(
            Tile::Disks,
            rate(moved.reduce(u64::saturating_add)),
            disks.collect::<Vec<_>>().join("  "),
        ),
        summary(Tile::Network, format!("↓ {received}"), format!("↑ {sent}")),
    ];
    if !system.gpus.is_empty() {
        let busiest = system.gpus.iter().filter_map(|gpu| gpu.busy_percent);
        let hottest = system.gpus.iter().filter_map(|gpu| gpu.temperature).max();
        tiles.push(summary(
            Tile::Gpus,
            with_sign(busiest.reduce(f32::max)),
            hottest.map_or(String::new(), |heat| temperature(Some(heat))),
        ));
    }
    tiles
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
        // Only a tile shows these.
        Series::BusiestDisk | Series::BusiestGpu => return None,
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

/// The drives on a disk, as `C: D:`.
fn letters(system: &SystemRow, id: u32) -> Option<String> {
    let volumes = system.volumes.iter().filter(|volume| volume.disk == id);
    let letters: Vec<_> = volumes
        .map(|volume| format!("{}:", volume.letter))
        .collect();
    (!letters.is_empty()).then(|| letters.join(" "))
}

/// With the drives on it, as `Đĩa 0 (C: D:)`.
fn disk_name(system: &SystemRow, id: u32) -> String {
    match letters(system, id) {
        Some(letters) => format!("{} {id} ({letters})", text::DISK),
        None => format!("{} {id}", text::DISK),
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
    fn every_part_has_a_tile() {
        let system = machine();
        let tiles = tiles(&system);
        let shown: Vec<_> = tiles
            .iter()
            .map(|summary| (summary.tile, &*summary.value, &*summary.note))
            .collect();
        let expected = [
            (Tile::Cpu, "12,5%", "16 luồng"),
            (Tile::Memory, "24,00 GB", "75,0%"),
            (Tile::Disks, "8,0 MB/s", "C: D: 12,0%  Đĩa 2: 12,0%"),
            (Tile::Network, "↓ 1,0 MB/s", "↑ 20 KB/s"),
            (Tile::Gpus, "3,0%", "46 °C"),
        ];
        assert_eq!(shown, expected);
        let disks = [Series::Disk(0), Series::Disk(2)];
        assert_eq!(Tile::Disks.all(&system), disks);
        assert_eq!(Tile::Gpus.all(&system), [Series::Gpu(7)]);
    }

    #[test]
    fn tile_of_the_adapters_is_about_the_busiest() {
        let mut system = machine();
        let mut other = system.gpus[0].clone();
        (other.luid, other.busy_percent, other.temperature) = (8, Some(40.0), Some(400));
        system.gpus.push(other);
        let tiles = tiles(&system);
        let gpus = tiles.last().unwrap();
        assert_eq!((&*gpus.value, &*gpus.note), ("40,0%", "46 °C"));
    }

    #[test]
    fn unknown_numbers_show_a_dash() {
        let system = SystemRow::default();
        let tiles = tiles(&system);
        let shown = tiles
            .iter()
            .map(|summary| (summary.tile, &*summary.value, &*summary.note));
        let expected = [
            (Tile::Cpu, "–", ""),
            (Tile::Memory, "–", ""),
            (Tile::Disks, "–", ""),
            (Tile::Network, "↓ –", "↑ –"),
        ];
        assert!(shown.eq(expected), "{tiles:?}");
        assert_eq!(Tile::Disks.all(&system), []);
        let history = History::default();
        for series in [Series::Cpu, Series::Memory, Series::Network] {
            let part = part(series, &system, &history, Duration::ZERO, 0).unwrap();
            let facts = part.facts.iter().map(|(_, value)| &**value);
            let known = facts.filter(|value| !value.contains(NOTHING));
            // The number of processes is known: there are none.
            assert!(known.eq((series == Series::Cpu).then_some("0")));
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
