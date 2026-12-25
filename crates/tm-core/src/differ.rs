use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::folded::Folded;
use crate::sample::{
    ProcessKey, RawAdapter, RawCore, RawDisk, RawGpu, RawProcess, RawSample, SERVICES,
};
use crate::snapshot::{
    Change, DiskRate, DiskRow, GpuLoad, NetworkRate, ProcessRow, Snapshot, SystemRow,
};
use crate::tree::find_parents;

/// Runs the services that come with Windows.
const SERVICE_HOST: &str = "svchost.exe";

/// Samples further apart than this give no rates: the computer was probably asleep between them.
pub const LONGEST_GAP: Duration = Duration::from_secs(10);

/// Compares each sample with the one before it.
#[derive(Debug, Default)]
pub struct Differ {
    previous: RawSample,
    /// The rows made from `previous.processes`, in the same order.
    rows: Vec<ProcessRow>,
    /// Where each key is in `previous.processes` and `rows`.
    index: HashMap<ProcessKey, usize>,
    /// Emptied and refilled on each sample, to reuse its memory.
    next_index: HashMap<ProcessKey, usize>,
    seq: u64,
    /// `previous` can be compared with for rates.
    has_baseline: bool,
}

impl Differ {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes a snapshot of `sample`, and swaps `sample` for the previous one so that its memory
    /// can be used again.
    pub fn advance(&mut self, sample: &mut RawSample) -> Snapshot {
        let elapsed = self.elapsed(sample.at);
        let cores = sample.system.cores.len();
        let parents = find_parents(&sample.processes);

        let mut change = Change::default();
        let mut rows = Vec::with_capacity(sample.processes.len());
        self.next_index.clear();
        for (position, process) in sample.processes.iter().enumerate() {
            let known = self.index.get(&process.key).copied();
            let before = known.and_then(|index| self.previous.processes.get(index));
            let old = known.and_then(|index| self.rows.get(index));
            let same = |old: &&ProcessRow| {
                old.name == process.name && old.image_path == process.image_path
            };
            let folded = match old.filter(same) {
                Some(old) => old.folded.clone(),
                None => Folded::new(&process.name, process.image_path.as_deref()).into(),
            };
            let mut row = process_row(process, folded, before, elapsed, cores);
            row.parent = parents.get(&process.key).copied();
            match old {
                None => change.added.push(row.key),
                Some(old) if *old != row => change.changed.push(row.key),
                Some(_) => {}
            }
            self.next_index.insert(process.key, position);
            rows.push(row);
        }
        let ended = |key: &ProcessKey| !self.next_index.contains_key(key);
        change.removed = self.rows.iter().map(|row| row.key).filter(ended).collect();

        let system = self.system_row(sample, elapsed);
        self.seq += 1;
        self.has_baseline = true;
        self.rows.clone_from(&rows);
        std::mem::swap(&mut self.index, &mut self.next_index);
        std::mem::swap(&mut self.previous, sample);
        Snapshot {
            seq: self.seq,
            at: self.previous.at,
            processes: rows,
            system,
            change,
        }
    }

    /// Makes the next sample a new starting point, without rates. `seq` and the list of changes
    /// carry on.
    pub fn reset(&mut self) {
        self.has_baseline = false;
    }

    /// Time since the previous sample, if rates can be worked out from it.
    fn elapsed(&self, at: Duration) -> Option<Duration> {
        let elapsed = at.saturating_sub(self.previous.at);
        (self.has_baseline && !elapsed.is_zero() && elapsed <= LONGEST_GAP).then_some(elapsed)
    }

    fn system_row(&self, sample: &RawSample, elapsed: Option<Duration>) -> SystemRow {
        let (before, now) = (&self.previous.system, &sample.system);
        let mut row = SystemRow {
            memory: now.memory,
            disks: now.disks.as_ref().map(|now| {
                let before = before.disks.as_deref().unwrap_or_default();
                disk_rows(before, now, elapsed)
            }),
            volumes: now.volumes.clone(),
            gpus: gpu_loads(&before.gpus, &now.gpus, elapsed),
            ..SystemRow::default()
        };
        let Some(elapsed) = elapsed else {
            return row;
        };
        if !now.cores.is_empty() && before.cores.len() == now.cores.len() {
            let loads = || before.cores.iter().zip(&now.cores).map(core_load);
            row.core_percent = loads().map(|(busy, total)| percent(busy, total)).collect();
            let (busy, total) = loads().fold((0, 0), |sum, load| (sum.0 + load.0, sum.1 + load.1));
            row.cpu_percent = Some(percent(busy, total));
        }
        if let (Some(before), Some(now)) = (&before.adapters, &now.adapters) {
            row.network = Some(network_rate(before, now, elapsed));
        }
        row
    }
}

fn process_row(
    now: &RawProcess,
    folded: Arc<Folded>,
    before: Option<&RawProcess>,
    elapsed: Option<Duration>,
    cores: usize,
) -> ProcessRow {
    let compared = before.zip(elapsed);
    let has_load = cores > 0 && now.key.pid != 0;
    ProcessRow {
        key: now.key,
        parent: None,
        name: now.name.clone(),
        image_path: now.image_path.clone(),
        // Some services of Windows run once for each user, in the session of that user.
        is_service: now.session == SERVICES || now.name.eq_ignore_ascii_case(SERVICE_HOST),
        folded,
        cpu_percent: compared.filter(|_| has_load).map(|(before, elapsed)| {
            let available = elapsed.as_nanos() as u64 / 100 * cores as u64;
            percent(now.cpu_time.saturating_sub(before.cpu_time), available)
        }),
        working_set: now.working_set,
        private_bytes: now.private_bytes,
        io_per_sec: compared.map(|(before, elapsed)| {
            let read = now.read_bytes.saturating_sub(before.read_bytes);
            let written = now.write_bytes.saturating_sub(before.write_bytes);
            per_second(read.saturating_add(written), elapsed)
        }),
    }
}

/// Busy time and total time of one core between two samples.
fn core_load((before, now): (&RawCore, &RawCore)) -> (u64, u64) {
    let idle = now.idle.saturating_sub(before.idle);
    let total = now.kernel.saturating_sub(before.kernel) + now.user.saturating_sub(before.user);
    (total.saturating_sub(idle), total)
}

/// All disks of `now`. One that is not in `before` has no rate yet.
fn disk_rows(before: &[RawDisk], now: &[RawDisk], elapsed: Option<Duration>) -> Vec<DiskRow> {
    let rate = |now: &RawDisk| {
        let elapsed = elapsed?;
        let before = before.iter().find(|before| before.id == now.id)?;
        let clock = now.clock.saturating_sub(before.clock);
        let idle = now.idle.saturating_sub(before.idle);
        Some(DiskRate {
            read_per_sec: per_second(now.read_bytes.saturating_sub(before.read_bytes), elapsed),
            write_per_sec: per_second(now.write_bytes.saturating_sub(before.write_bytes), elapsed),
            busy_percent: percent(clock.saturating_sub(idle), clock),
        })
    };
    now.iter()
        .map(|now| DiskRow {
            id: now.id,
            rate: rate(now),
        })
        .collect()
}

/// Total of the adapters that are in both samples.
fn network_rate(before: &[RawAdapter], now: &[RawAdapter], elapsed: Duration) -> NetworkRate {
    let (mut received, mut sent) = (0u64, 0u64);
    for now in now {
        if let Some(before) = before.iter().find(|before| before.luid == now.luid) {
            received = received.saturating_add(now.received.saturating_sub(before.received));
            sent = sent.saturating_add(now.sent.saturating_sub(before.sent));
        }
    }
    NetworkRate {
        received_per_sec: per_second(received, elapsed),
        sent_per_sec: per_second(sent, elapsed),
    }
}

/// All adapters of `now`. One that is not in `before` has no load yet.
fn gpu_loads(before: &[RawGpu], now: &[RawGpu], elapsed: Option<Duration>) -> Vec<GpuLoad> {
    let busy = |now: &RawGpu| {
        let elapsed = elapsed?.as_nanos() as u64 / 100;
        let before = before.iter().find(|before| before.luid == now.luid)?;
        let engines = before.engines.iter().zip(&now.engines);
        // Each engine can work all the time, so that a sum would pass 100 %.
        let busiest = engines
            .map(|(before, now)| now.saturating_sub(*before))
            .max()?;
        Some(percent(busiest, elapsed))
    };
    now.iter()
        .map(|gpu| GpuLoad {
            luid: gpu.luid,
            name: gpu.name.clone(),
            busy_percent: busy(gpu),
            dedicated: gpu.dedicated,
            shared: gpu.shared,
            temperature: gpu.temperature,
        })
        .collect()
}

/// 0 when `total` is 0, and never more than 100: the counters are not read at the same instant.
fn percent(part: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (100.0 * part as f64 / total as f64).min(100.0) as f32
}

fn per_second(bytes: u64, elapsed: Duration) -> u64 {
    (bytes as f64 / elapsed.as_secs_f64()) as u64
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::sample::{GpuMemory, RawSystem, Volume};

    const SECOND: u64 = 10_000_000;
    const MB: u64 = 1_000_000;

    fn process(pid: u32, created: u64) -> RawProcess {
        RawProcess {
            key: ProcessKey { pid, created },
            parent_pid: 0,
            name: OsStr::new("a.exe").into(),
            image_path: None,
            session: 1,
            cpu_time: 0,
            working_set: 0,
            private_bytes: 0,
            read_bytes: 0,
            write_bytes: 0,
        }
    }

    fn sample(seconds: u64, processes: Vec<RawProcess>) -> RawSample {
        RawSample {
            at: Duration::from_secs(seconds),
            processes,
            system: RawSystem {
                cores: vec![RawCore::default(); 4],
                ..RawSystem::default()
            },
        }
    }

    /// The snapshot of the last sample, after all the others.
    fn last<const N: usize>(samples: [RawSample; N]) -> Snapshot {
        let mut differ = Differ::new();
        let mut last = Snapshot::default();
        for mut sample in samples {
            last = differ.advance(&mut sample);
        }
        last
    }

    #[test]
    fn first_sample_has_no_rates() {
        let snapshot = last([sample(1, vec![process(4, 1), process(8, 2)])]);
        assert_eq!(snapshot.seq, 1);
        let keys: Vec<_> = snapshot.processes.iter().map(|row| row.key).collect();
        assert_eq!(snapshot.change.added, keys);
        assert_eq!(keys.len(), 2);
        assert!(
            snapshot
                .processes
                .iter()
                .all(|row| row.cpu_percent.is_none())
        );
        assert!(
            snapshot
                .processes
                .iter()
                .all(|row| row.io_per_sec.is_none())
        );
        assert_eq!(snapshot.system.cpu_percent, None);
    }

    #[test]
    fn cpu_uses_elapsed_time_and_all_cores() {
        let mut busy = process(4, 1);
        busy.cpu_time = SECOND;
        let snapshot = last([sample(1, vec![process(4, 1)]), sample(3, vec![busy])]);
        assert_eq!(snapshot.processes[0].cpu_percent, Some(12.5));
        assert_eq!(snapshot.change.changed, [snapshot.processes[0].key]);
    }

    #[test]
    fn io_adds_reads_and_writes() {
        let mut after = process(4, 1);
        after.read_bytes = 3 * MB;
        after.write_bytes = MB;
        let snapshot = last([sample(1, vec![process(4, 1)]), sample(3, vec![after])]);
        assert_eq!(snapshot.processes[0].io_per_sec, Some(2 * MB));
    }

    #[test]
    fn reused_pid_is_a_new_process() {
        let mut new = process(4, 9);
        new.cpu_time = SECOND;
        let snapshot = last([sample(1, vec![process(4, 1)]), sample(2, vec![new])]);
        assert_eq!(snapshot.processes[0].cpu_percent, None);
        assert_eq!(snapshot.processes[0].io_per_sec, None);
        assert_eq!(snapshot.change.removed, [ProcessKey { pid: 4, created: 1 }]);
        assert_eq!(snapshot.change.added, [ProcessKey { pid: 4, created: 9 }]);
        assert!(snapshot.change.changed.is_empty());
    }

    fn gpu(luid: u64, engines: &[u64]) -> RawGpu {
        RawGpu {
            luid,
            name: "GPU".into(),
            engines: engines.to_vec(),
            dedicated: GpuMemory { used: 1, total: 4 },
            shared: GpuMemory { used: 2, total: 8 },
            temperature: Some(455),
        }
    }

    fn gpu_busy(before: Vec<RawGpu>, now: Vec<RawGpu>) -> Vec<Option<f32>> {
        let [mut first, mut second] = [sample(1, vec![]), sample(3, vec![])];
        first.system.gpus = before;
        second.system.gpus = now;
        let system = last([first, second]).system;
        system.gpus.iter().map(|gpu| gpu.busy_percent).collect()
    }

    #[test]
    fn gpu_is_as_busy_as_its_busiest_engine() {
        let before = vec![gpu(7, &[SECOND, 0, 5]), gpu(8, &[0])];
        let now = vec![gpu(8, &[0]), gpu(7, &[2 * SECOND, SECOND / 2, 5])];
        assert_eq!(gpu_busy(before, now), [Some(0.0), Some(50.0)]);
    }

    #[test]
    fn gpu_without_a_past_has_memory_but_no_load() {
        let mut only = sample(1, vec![]);
        only.system.gpus = vec![gpu(7, &[1])];
        let system = last([only]).system;
        assert_eq!(system.gpus[0].busy_percent, None);
        assert_eq!(system.gpus[0].dedicated, GpuMemory { used: 1, total: 4 });
        assert_eq!(system.gpus[0].temperature, Some(455));
        // Plugged in, without engines, or started again from 0.
        assert_eq!(gpu_busy(vec![], vec![gpu(7, &[1])]), [None]);
        assert_eq!(gpu_busy(vec![gpu(7, &[])], vec![gpu(7, &[])]), [None]);
        assert_eq!(
            gpu_busy(vec![gpu(7, &[9])], vec![gpu(7, &[1])]),
            [Some(0.0)]
        );
    }

    #[test]
    fn drive_letters_are_passed_on() {
        let mut only = sample(1, vec![]);
        only.system.volumes = vec![Volume {
            letter: 'C',
            disk: 0,
        }];
        assert_eq!(last([only.clone()]).system.volumes, only.system.volumes);
    }

    #[test]
    fn counter_going_backwards_gives_zero() {
        let mut before = sample(1, vec![process(4, 1)]);
        before.processes[0].cpu_time = SECOND;
        before.processes[0].read_bytes = MB;
        before.system.cores = vec![RawCore {
            idle: 5,
            kernel: 9,
            user: 9,
        }];
        before.system.disks = Some(vec![RawDisk {
            id: 0,
            read_bytes: MB,
            write_bytes: MB,
            idle: 9,
            clock: 9,
        }]);
        before.system.adapters = Some(vec![RawAdapter {
            luid: 1,
            received: 9,
            sent: 9,
        }]);
        let mut after = sample(2, vec![process(4, 1)]);
        after.system.cores = vec![RawCore::default()];
        after.system.disks = Some(vec![RawDisk::default()]);
        after.system.adapters = Some(vec![RawAdapter {
            luid: 1,
            received: 0,
            sent: 0,
        }]);

        let snapshot = last([before, after]);
        assert_eq!(snapshot.processes[0].cpu_percent, Some(0.0));
        assert_eq!(snapshot.processes[0].io_per_sec, Some(0));
        assert_eq!(snapshot.system.cpu_percent, Some(0.0));
        assert_eq!(snapshot.system.network, Some(NetworkRate::default()));
        let disk = snapshot.system.disks.unwrap()[0].rate.unwrap();
        assert_eq!(
            (disk.read_per_sec, disk.write_per_sec, disk.busy_percent),
            (0, 0, 0.0)
        );
    }

    #[test]
    fn long_gap_drops_rates() {
        let gap = LONGEST_GAP.as_secs();
        let at_limit = last([
            sample(1, vec![process(4, 1)]),
            sample(1 + gap, vec![process(4, 1)]),
        ]);
        assert_eq!(at_limit.processes[0].cpu_percent, Some(0.0));
        let past = last([
            sample(1, vec![process(4, 1)]),
            sample(2 + gap, vec![process(4, 1)]),
        ]);
        assert_eq!(past.processes[0].cpu_percent, None);
        assert_eq!(past.processes[0].io_per_sec, None);
        assert_eq!(past.system.cpu_percent, None);
        assert!(past.change.added.is_empty());
    }

    #[test]
    fn zero_elapsed_gives_no_rates() {
        let snapshot = last([
            sample(1, vec![process(4, 1)]),
            sample(1, vec![process(4, 1)]),
        ]);
        assert_eq!(snapshot.processes[0].cpu_percent, None);
        assert_eq!(snapshot.processes[0].io_per_sec, None);
    }

    #[test]
    fn disks_are_there_right_after_a_pause() {
        let with_disk = |at| {
            let mut sample = sample(at, vec![]);
            sample.system.disks = Some(vec![RawDisk::default()]);
            sample
        };
        let mut differ = Differ::default();
        differ.advance(&mut with_disk(1));
        differ.reset();
        let disks = differ.advance(&mut with_disk(2)).system.disks;
        assert_eq!(disks, Some(vec![DiskRow { id: 0, rate: None }]));
    }

    #[test]
    fn only_disks_and_adapters_of_both_samples_have_rates() {
        let disk = |id, bytes, clock| RawDisk {
            id,
            read_bytes: bytes,
            write_bytes: 0,
            idle: clock / 4,
            clock,
        };
        let adapter = |luid, received| RawAdapter {
            luid,
            received,
            sent: 0,
        };
        let mut before = sample(1, vec![]);
        before.system.disks = Some(vec![disk(0, 0, 0), disk(1, 7 * MB, 0)]);
        before.system.adapters = Some(vec![adapter(10, 0), adapter(11, 7 * MB)]);
        let mut after = sample(3, vec![]);
        after.system.disks = Some(vec![disk(0, 2 * MB, 100), disk(2, 9 * MB, 100)]);
        after.system.adapters = Some(vec![adapter(12, 9 * MB), adapter(10, 4 * MB)]);

        let system = last([before, after]).system;
        assert_eq!(
            system.disks,
            Some(vec![
                DiskRow {
                    id: 0,
                    rate: Some(DiskRate {
                        read_per_sec: MB,
                        write_per_sec: 0,
                        busy_percent: 75.0,
                    }),
                },
                DiskRow { id: 2, rate: None },
            ])
        );
        assert_eq!(
            system.network,
            Some(NetworkRate {
                received_per_sec: 2 * MB,
                sent_per_sec: 0
            })
        );
    }

    #[test]
    fn missing_system_part_keeps_processes() {
        let mut bare = sample(2, vec![process(4, 1), process(8, 1)]);
        bare.system = RawSystem::default();
        let snapshot = last([sample(1, vec![process(4, 1)]), bare]);
        assert_eq!(snapshot.processes.len(), 2);
        assert_eq!(snapshot.system, SystemRow::default());
        assert_eq!(snapshot.processes[0].cpu_percent, None);
        assert_eq!(snapshot.processes[0].io_per_sec, Some(0));
    }

    #[test]
    fn idle_process_is_not_counted_as_load() {
        let mut idle = process(0, 0);
        idle.cpu_time = 3 * SECOND;
        let mut after = sample(2, vec![idle]);
        after.system.cores = vec![
            RawCore {
                idle: 75,
                kernel: 80,
                user: 20,
            },
            RawCore {
                idle: 100,
                kernel: 100,
                user: 0,
            },
            RawCore {
                idle: 100,
                kernel: 100,
                user: 0,
            },
            RawCore {
                idle: 100,
                kernel: 100,
                user: 0,
            },
        ];
        let system = last([sample(1, vec![process(0, 0)]), after]).system;
        assert_eq!(system.cpu_percent, Some(6.25));
        assert_eq!(system.core_percent, [25.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn idle_process_has_no_cpu() {
        let mut idle = process(0, 0);
        idle.cpu_time = 3 * SECOND;
        let snapshot = last([sample(1, vec![process(0, 0)]), sample(2, vec![idle])]);
        assert_eq!(snapshot.processes[0].cpu_percent, None);
        assert_eq!(snapshot.processes[0].io_per_sec, Some(0));
    }

    #[test]
    fn services_are_known_by_session_or_host() {
        let named = |pid, session, name: &str| RawProcess {
            session,
            name: OsStr::new(name).into(),
            ..process(pid, 1)
        };
        let mut sample = sample(
            1,
            vec![
                named(8, 0, "vendor.exe"),
                named(12, 1, "SvcHost.exe"),
                named(16, 1, "a.exe"),
            ],
        );
        let snapshot = Differ::new().advance(&mut sample);
        let found: Vec<_> = snapshot
            .processes
            .iter()
            .map(|row| row.is_service)
            .collect();
        assert_eq!(found, [true, true, false]);
    }

    #[test]
    fn keeps_folded_text_between_snapshots() {
        let mut differ = Differ::new();
        let first = differ.advance(&mut sample(1, vec![process(4, 1)]));
        let second = differ.advance(&mut sample(2, vec![process(8, 1), process(4, 1)]));
        assert!(Arc::ptr_eq(
            &first.processes[0].folded,
            &second.processes[1].folded
        ));
    }

    #[test]
    fn folds_again_when_path_becomes_known() {
        let mut known = process(4, 1);
        known.image_path = Some(OsStr::new(r"C:\A.exe").into());
        let mut differ = Differ::new();
        let first = differ.advance(&mut sample(1, vec![process(4, 1)]));
        assert_eq!(&*first.processes[0].folded.app, "a.exe");
        let second = differ.advance(&mut sample(2, vec![known]));
        assert_eq!(&*second.processes[0].folded.app, r"c:\a.exe");
    }

    #[test]
    fn skipped_snapshot_does_not_follow() {
        let at = |seq| Snapshot {
            seq,
            ..Snapshot::default()
        };
        assert!(!at(5).follows(3));
        assert!(at(4).follows(3));
        assert!(!at(3).follows(3));
    }

    #[test]
    fn rows_know_their_parent() {
        let mut child = process(8, 2);
        child.parent_pid = 4;
        let snapshot = last([sample(1, vec![process(4, 1), child])]);
        assert_eq!(snapshot.processes[0].parent, None);
        assert_eq!(
            snapshot.processes[1].parent,
            Some(snapshot.processes[0].key)
        );
    }

    #[test]
    fn reset_drops_rates_once_but_keeps_changes_right() {
        let mut differ = Differ::new();
        differ.advance(&mut sample(1, vec![process(4, 1), process(8, 1)]));
        differ.reset();
        let after_reset = differ.advance(&mut sample(2, vec![process(4, 1)]));
        assert_eq!(after_reset.seq, 2);
        assert_eq!(after_reset.processes[0].cpu_percent, None);
        assert!(after_reset.change.added.is_empty());
        assert_eq!(
            after_reset.change.removed,
            [ProcessKey { pid: 8, created: 1 }]
        );
        let next = differ.advance(&mut sample(3, vec![process(4, 1)]));
        assert_eq!(next.processes[0].cpu_percent, Some(0.0));
    }

    #[test]
    fn advance_hands_back_the_old_sample_for_reuse() {
        let mut differ = Differ::new();
        differ.advance(&mut sample(1, vec![process(4, 1)]));
        let mut second = sample(2, vec![process(8, 1)]);
        differ.advance(&mut second);
        assert_eq!(second, sample(1, vec![process(4, 1)]));
    }
}
