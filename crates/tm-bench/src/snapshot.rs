//! Prints a snapshot as text.

use std::fmt::Write;

use anyhow::{Context, Result, bail};
use tm_core::{Column, Snapshot, Sort, arrange};

const MB: f64 = 1_048_576.0;

/// What `tm-bench snapshot` was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub sort: Sort,
    pub top: usize,
}

impl Options {
    /// Reads the words after `snapshot`.
    pub fn parse(words: &[&str]) -> Result<Self> {
        let mut options = Self {
            sort: Sort {
                column: Column::Cpu,
                descending: true,
            },
            top: 10,
        };
        for pair in words.chunks(2) {
            match *pair {
                ["--sort", "cpu"] => options.sort.column = Column::Cpu,
                ["--sort", "memory"] => options.sort.column = Column::WorkingSet,
                ["--sort", "io"] => options.sort.column = Column::Io,
                ["--top", top] => options.top = top.parse().context("--top is not a number")?,
                _ => bail!("unknown arguments: {}", pair.join(" ")),
            }
        }
        Ok(options)
    }
}

/// An overview, an empty line, a header, then one line for each of the first processes.
pub fn render(snapshot: &Snapshot, options: Options) -> String {
    let mut text = String::new();
    // Writing to a string cannot fail.
    let _ = write_overview(&mut text, snapshot);
    let _ = write_processes(&mut text, snapshot, options);
    text
}

fn write_overview(text: &mut String, snapshot: &Snapshot) -> std::fmt::Result {
    let system = &snapshot.system;
    let cores: Vec<_> = system
        .core_percent
        .iter()
        .map(|core| format!("{core:.0}"))
        .collect();
    writeln!(
        text,
        "CPU      {} %, cores: {}",
        or_dash(system.cpu_percent.map(|cpu| format!("{cpu:.1}"))),
        cores.join(" ")
    )?;
    let memory = system.memory.map(|memory| {
        let gb = |bytes: u64| bytes as f64 / MB / 1024.0;
        format!(
            "{:.1} of {:.1} GB, commit {:.1} of {:.1} GB",
            gb(memory.total.saturating_sub(memory.available)),
            gb(memory.total),
            gb(memory.commit_used),
            gb(memory.commit_limit)
        )
    });
    writeln!(text, "Memory   {}", or_dash(memory))?;
    match &system.disks {
        None => writeln!(text, "Disk     -")?,
        Some(disks) => {
            for disk in disks {
                let volumes = system
                    .volumes
                    .iter()
                    .filter(|volume| volume.disk == disk.id);
                let letters: String = volumes
                    .map(|volume| format!(" {}:", volume.letter))
                    .collect();
                let rate = disk.rate.map(|rate| {
                    format!(
                        "{:.0} % busy, read {} MB/s, write {} MB/s",
                        rate.busy_percent,
                        megabytes(rate.read_per_sec),
                        megabytes(rate.write_per_sec),
                    )
                });
                let rate = rate.as_deref().unwrap_or("no rate yet");
                writeln!(text, "Disk {}   {rate}{letters}", disk.id)?;
            }
        }
    }
    let network = system.network.map(|network| {
        format!(
            "received {} MB/s, sent {} MB/s",
            megabytes(network.received_per_sec),
            megabytes(network.sent_per_sec)
        )
    });
    writeln!(text, "Network  {}", or_dash(network))?;
    for gpu in &system.gpus {
        writeln!(
            text,
            "GPU      {} % busy, own memory {} of {} MB, shared {} of {} MB, {} °C, {}",
            or_dash(gpu.busy_percent.map(|busy| format!("{busy:.0}"))),
            megabytes(gpu.dedicated.used),
            megabytes(gpu.dedicated.total),
            megabytes(gpu.shared.used),
            megabytes(gpu.shared.total),
            or_dash(
                gpu.temperature
                    .map(|tenths| format!("{:.1}", f64::from(tenths) / 10.0))
            ),
            gpu.name
        )?;
    }
    Ok(())
}

fn write_processes(text: &mut String, snapshot: &Snapshot, options: Options) -> std::fmt::Result {
    writeln!(
        text,
        "\n{:>7} {:>6} {:>10} {:>10} {:>9}  Name",
        "PID", "CPU %", "Memory MB", "Private MB", "I/O MB/s"
    )?;
    let order = arrange(&snapshot.processes, "", options.sort);
    // Process 0 is the time that processors were idle.
    let rows = order.iter().map(|&index| &snapshot.processes[index]);
    for row in rows.filter(|row| row.key.pid != 0).take(options.top) {
        writeln!(
            text,
            "{:>7} {:>6} {:>10} {:>10} {:>9}  {}",
            row.key.pid,
            or_dash(row.cpu_percent.map(|cpu| format!("{cpu:.1}"))),
            megabytes(row.working_set),
            megabytes(row.private_bytes),
            or_dash(row.io_per_sec.map(megabytes)),
            row.name.display()
        )?;
    }
    Ok(())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / MB)
}

fn or_dash(text: Option<String>) -> String {
    text.unwrap_or_else(|| "-".into())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use tm_core::{
        DiskRate, DiskRow, Folded, GpuLoad, GpuMemory, Memory, NetworkRate, ProcessKey, ProcessRow,
        SystemRow, Volume,
    };

    use super::*;

    fn row(pid: u32, cpu: Option<f32>, name: &str) -> ProcessRow {
        ProcessRow {
            key: ProcessKey { pid, created: 1 },
            parent: None,
            name: OsStr::new(name).into(),
            image_path: None,
            is_service: false,
            folded: Folded::new(OsStr::new(name), None).into(),
            cpu_percent: cpu,
            working_set: 3 << 20,
            private_bytes: 1 << 20,
            io_per_sec: cpu.map(|_| 1 << 19),
        }
    }

    #[test]
    fn options_have_defaults_and_reject_the_rest() {
        let defaults = Options::parse(&[]).unwrap();
        assert_eq!((defaults.sort.column, defaults.top), (Column::Cpu, 10));
        let chosen = Options::parse(&["--top", "5", "--sort", "io"]).unwrap();
        assert_eq!((chosen.sort.column, chosen.top), (Column::Io, 5));
        for wrong in [&["--top"][..], &["--top", "x"], &["--sort", "name"], &["5"]] {
            assert!(Options::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn busiest_processes_come_first_without_the_idle_one() {
        let snapshot = Snapshot {
            processes: vec![
                row(0, Some(90.0), "System Idle Process"),
                row(4, None, "new.exe"),
                row(8, Some(1.0), "đồ họa.exe"),
                row(12, Some(7.25), "busy.exe"),
            ],
            system: SystemRow {
                cpu_percent: Some(12.5),
                core_percent: vec![25.0, 0.0],
                memory: Some(Memory {
                    total: 16 << 30,
                    available: 4 << 30,
                    commit_used: 10 << 30,
                    commit_limit: 20 << 30,
                }),
                disks: Some(vec![DiskRow {
                    id: 1,
                    rate: Some(DiskRate {
                        read_per_sec: 2 << 20,
                        write_per_sec: 0,
                        busy_percent: 3.0,
                    }),
                }]),
                network: Some(NetworkRate::default()),
                volumes: vec![
                    Volume {
                        letter: 'C',
                        disk: 1,
                    },
                    Volume {
                        letter: 'D',
                        disk: 0,
                    },
                    Volume {
                        letter: 'E',
                        disk: 1,
                    },
                ],
                gpus: vec![GpuLoad {
                    luid: 1,
                    name: "Card".into(),
                    busy_percent: Some(7.0),
                    dedicated: GpuMemory {
                        used: 1 << 20,
                        total: 4 << 20,
                    },
                    shared: GpuMemory {
                        used: 0,
                        total: 8 << 20,
                    },
                    temperature: Some(455),
                }],
            },
            ..Snapshot::default()
        };
        let expected = "\
CPU      12.5 %, cores: 25 0
Memory   12.0 of 16.0 GB, commit 10.0 of 20.0 GB
Disk 1   3 % busy, read 2.0 MB/s, write 0.0 MB/s C: E:
Network  received 0.0 MB/s, sent 0.0 MB/s
GPU      7 % busy, own memory 1.0 of 4.0 MB, shared 0.0 of 8.0 MB, 45.5 °C, Card

    PID  CPU %  Memory MB Private MB  I/O MB/s  Name
     12    7.2        3.0        1.0       0.5  busy.exe
      8    1.0        3.0        1.0       0.5  đồ họa.exe
      4      -        3.0        1.0         -  new.exe
";
        let options = Options::parse(&["--top", "3"]).unwrap();
        assert_eq!(render(&snapshot, options), expected);
        assert_eq!(
            render(&snapshot, Options { top: 1, ..options })
                .lines()
                .count(),
            8
        );
    }

    #[test]
    fn unreadable_parts_show_a_dash() {
        let text = render(&Snapshot::default(), Options::parse(&[]).unwrap());
        assert!(text.starts_with("CPU      - %, cores: \nMemory   -\nDisk     -\nNetwork  -\n"));
    }
}
