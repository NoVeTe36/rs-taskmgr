#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;

use tm_collector::SystemSource;
use tm_core::{RawSample, RawSystem};
use tm_win::WindowsSource;
use windows::Win32::NetworkManagement::IpHelper::{
    GetIfEntry2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2,
};
use windows::Win32::Storage::FileSystem::FILE_FLAG_WRITE_THROUGH;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};

const MB: u64 = 1 << 20;

fn read(source: &mut WindowsSource) -> RawSystem {
    let mut sample = RawSample::default();
    source.sample(&mut sample).unwrap();
    sample.system
}

#[test]
fn every_logical_processor_is_listed() {
    let cores = read(&mut WindowsSource::new().unwrap()).cores;
    // SAFETY: takes no pointers.
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    assert_eq!(cores.len(), count as usize);
    for core in cores {
        assert!(core.kernel >= core.idle && core.kernel > 0, "{core:?}");
    }
}

#[test]
fn memory_is_consistent() {
    let memory = read(&mut WindowsSource::new().unwrap()).memory.unwrap();
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is live and says how long it is.
    unsafe { GlobalMemoryStatusEx(&mut status) }.unwrap();
    assert_eq!(memory.total, status.ullTotalPhys);
    assert!(memory.available > 0 && memory.available <= memory.total);
    assert!(memory.commit_used > 0 && memory.commit_used <= memory.commit_limit);
}

#[test]
fn disk_counters_grow_after_writes() {
    let mut source = WindowsSource::new().unwrap();
    let mut written = || {
        let disks = read(&mut source).disks.unwrap();
        disks.iter().map(|disk| disk.write_bytes).sum::<u64>()
    };
    let before = written();
    let path = std::env::temp_dir().join(format!("tm-win-disk-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_WRITE_THROUGH.0)
        .open(&path)
        .unwrap();
    file.write_all(&vec![1; 64 * MB as usize]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    std::fs::remove_file(&path).unwrap();
    let grown = written() - before;
    assert!(grown >= 64 * MB, "{grown}");
}

#[test]
fn windows_is_on_a_listed_disk() {
    let system = read(&mut WindowsSource::new().unwrap());
    let drive = std::env::var("SystemDrive").unwrap();
    let mut volumes = system.volumes.iter();
    let volume = volumes
        .find(|volume| drive.starts_with(volume.letter))
        .unwrap();
    let disks = system.disks.unwrap();
    assert!(disks.iter().any(|disk| disk.id == volume.disk));
}

/// A computer without a graphics card, as those of GitHub, has none in the list.
#[test]
fn graphics_adapters_make_sense() {
    let mut source = WindowsSource::new().unwrap();
    let (before, after) = (read(&mut source).gpus, read(&mut source).gpus);
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        assert_eq!((before.luid, &before.name), (after.luid, &after.name));
        assert!(
            !after.name.is_empty() && !after.engines.is_empty(),
            "{after:?}"
        );
        let mut engines = before.engines.iter().zip(&after.engines);
        assert!(engines.all(|(before, after)| before <= after), "{after:?}");
        assert!(after.shared.total > 0, "{after:?}");
        // In tenths of a degree.
        assert!(
            after.temperature.is_none_or(|t| (100..1200).contains(&t)),
            "{after:?}"
        );
    }
}

/// Needs a connected network adapter.
#[test]
fn loopback_is_not_listed() {
    let adapters = read(&mut WindowsSource::new().unwrap()).adapters.unwrap();
    assert!(!adapters.is_empty());
    for adapter in adapters {
        let mut row = MIB_IF_ROW2::default();
        row.InterfaceLuid.Value = adapter.luid;
        // SAFETY: `row` is live and names the adapter by its LUID.
        unsafe { GetIfEntry2(&mut row) }.ok().unwrap();
        assert_ne!(row.Type, IF_TYPE_SOFTWARE_LOOPBACK);
        assert_eq!(row.InterfaceAndOperStatusFlags._bitfield & 0b11, 0b01);
        assert!(row.InOctets >= adapter.received);
    }
}
