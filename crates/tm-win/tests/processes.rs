#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::ffi::OsString;
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

use tm_collector::{DetailsError, ProcessDetails, SystemSource};
use tm_core::{ProcessKey, RawProcess, RawSample};
use tm_win::{WindowsDetails, WindowsSource};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, GetCurrentProcess, GetProcessHandleCount, GetProcessIoCounters,
    GetProcessTimes, IO_COUNTERS,
};

mod running;

use running::{READY, ROLE, Running};

const MB: u64 = 1 << 20;
/// Not a test of its own: the other tests start this program again to run it.
#[test]
fn child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let ready = || println!("\n{READY}");
    let mut line = String::new();
    match role.as_str() {
        "idle" => {
            ready();
            std::io::stdin().read_line(&mut line).unwrap();
        }
        "busy" => {
            ready();
            loop {
                std::hint::spin_loop();
            }
        }
        "grow" => {
            ready();
            std::io::stdin().read_line(&mut line).unwrap();
            let memory = vec![1u8; 200 * MB as usize];
            let path = std::env::temp_dir().join(format!("tm-win-{}", std::process::id()));
            std::fs::write(&path, &memory[..100 * MB as usize]).unwrap();
            std::fs::remove_file(&path).unwrap();

            std::io::stdin().read_line(&mut line).unwrap();
            std::hint::black_box(memory);
        }
        "count handles" => {
            let handles = || {
                let mut count = 0;
                // SAFETY: the pseudo handle is always valid and `count` is live.
                unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.unwrap();
                count
            };
            let mut source = WindowsSource::new().unwrap();
            let mut sample = RawSample::default();
            source.sample(&mut sample).unwrap();
            let before = handles();
            for _ in 0..1000 {
                source.sample(&mut sample).unwrap();
            }
            let after = handles();
            assert!(after <= before + 5, "{before} handles became {after}");
            ready();
        }
        "allocate" => {
            std::thread::spawn(|| {
                loop {
                    let memory = std::hint::black_box(vec![1u8; 8 * MB as usize]);
                    std::thread::sleep(Duration::from_millis(5));
                    drop(memory);
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            for attempt in 0..100 {
                if let Err(error) = WindowsSource::new() {
                    panic!("attempt {attempt}: {error}");
                }
            }
            ready();
        }
        _ => panic!("unknown role {role}"),
    }
}

fn sample(source: &mut WindowsSource) -> RawSample {
    let mut sample = RawSample::default();
    source.sample(&mut sample).unwrap();
    sample
}

fn find(sample: &RawSample, key: ProcessKey) -> Option<&RawProcess> {
    sample.processes.iter().find(|process| process.key == key)
}

#[test]
fn child_matches_documented_apis() {
    let child = Running::start("idle");
    // Whatever the C runtime and the console do at the start is over by then.
    std::thread::sleep(Duration::from_millis(200));
    let sample = sample(&mut WindowsSource::new().unwrap());
    let process = find(&sample, child.key()).unwrap();

    let program = std::env::current_exe().unwrap();
    assert_eq!(*process.name, *program.file_name().unwrap());
    let path = process.image_path.as_ref().unwrap();
    assert!(path.eq_ignore_ascii_case(program), "{path:?}");
    assert_eq!(process.parent_pid, std::process::id());
    let mut session = u32::MAX;
    // SAFETY: `session` is live.
    unsafe { ProcessIdToSessionId(process.key.pid, &mut session) }.unwrap();
    assert_eq!(process.session, session);

    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&memory) as u32;
    // SAFETY: the child's handle is open and `memory` is writable for `size` bytes.
    unsafe { GetProcessMemoryInfo(child.handle(), (&raw mut memory).cast(), size) }.unwrap();
    let private_usage = memory.PrivateUsage as u64;
    assert!(
        process.private_bytes.abs_diff(private_usage) <= MB,
        "{process:?}, {private_usage}"
    );
    assert!(
        process.working_set.abs_diff(memory.WorkingSetSize as u64) <= MB,
        "{process:?}"
    );

    let mut io = IO_COUNTERS::default();
    // SAFETY: the child's handle is open and `io` is live.
    unsafe { GetProcessIoCounters(child.handle(), &mut io) }.unwrap();
    assert_eq!(process.read_bytes, io.ReadTransferCount);
    assert_eq!(process.write_bytes, io.WriteTransferCount);
}

/// CPU time as the documented API has it, in units of 100 ns.
fn documented_cpu_time(child: &Running) -> u64 {
    let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the child's handle is open and the four times are live.
    unsafe {
        GetProcessTimes(
            child.handle(),
            &mut created,
            &mut ended,
            &mut kernel,
            &mut user,
        )
    }
    .unwrap();
    let units =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    units(kernel) + units(user)
}

/// Compares with what Windows says, not with a whole core: on a busy machine the child gets less.
#[test]
fn cpu_time_of_a_busy_child_matches_the_documented_api() {
    /// Two ticks of the Windows clock, in units of 100 ns.
    const TICKS: u64 = 320_000;
    let child = Running::start("busy");
    let mut source = WindowsSource::new().unwrap();
    let mut read = || {
        let before = documented_cpu_time(&child);
        let shown = find(&sample(&mut source), child.key()).unwrap().cpu_time;
        let after = documented_cpu_time(&child);
        assert!(
            (before.saturating_sub(TICKS)..=after + TICKS).contains(&shown),
            "{before} {shown} {after}"
        );
        shown
    };
    let first = read();
    let deadline = Instant::now() + Duration::from_secs(20);
    // Half a second of work.
    while read() < first + 5_000_000 {
        assert!(Instant::now() < deadline, "the child does not work");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn memory_and_writes_show_up() {
    let mut child = Running::start("grow");
    let mut source = WindowsSource::new().unwrap();
    let raw = sample(&mut source);
    let before = find(&raw, child.key()).unwrap().clone();
    child.0.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let raw = sample(&mut source);
        let after = find(&raw, child.key()).unwrap();
        let written = after.write_bytes - before.write_bytes;
        let added = after.private_bytes.saturating_sub(before.private_bytes);
        if written >= 100 * MB && added >= 200 * MB {
            break;
        }
        assert!(Instant::now() < deadline, "added {added}, wrote {written}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn exited_child_disappears() {
    let child = Running::start("idle");
    let key = child.key();
    let mut source = WindowsSource::new().unwrap();
    assert!(find(&sample(&mut source), key).is_some());
    drop(child);
    // A virus scanner can hold the process open a little longer.
    let deadline = Instant::now() + Duration::from_secs(10);
    while find(&sample(&mut source), key).is_some() {
        assert!(Instant::now() < deadline, "still listed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(WindowsDetails.details(key), Err(DetailsError::Gone));
}

#[test]
fn command_line_round_trips() {
    let program = std::env::current_exe().unwrap();
    let mut arguments = OsString::from("\"a b\" đồ họa ");
    arguments.push(OsString::from_wide(&[0xD800]));
    arguments.push(" ");
    arguments.push("x".repeat(30_000));
    // It never runs, so it does not matter that the test program knows no such arguments.
    let child = Command::new(&program)
        .raw_arg(&arguments)
        .creation_flags(CREATE_SUSPENDED.0)
        .spawn()
        .unwrap();
    let child = Running(child);
    let details = WindowsDetails.details(child.key()).unwrap();
    let mut expected = OsString::from("\"");
    expected.push(&program);
    expected.push("\" ");
    expected.push(&arguments);
    assert!(
        details.command_line == expected,
        "{} units",
        details.command_line.len()
    );
    assert!(!details.is_32_bit);
}

#[test]
fn wrong_creation_time_is_gone() {
    let child = Running::start("idle");
    let mut key = child.key();
    assert!(WindowsDetails.details(key).is_ok());
    key.created += 1;
    assert_eq!(WindowsDetails.details(key), Err(DetailsError::Gone));
}

#[test]
fn idle_process_has_a_name_and_no_details() {
    let raw = sample(&mut WindowsSource::new().unwrap());
    let idle = raw
        .processes
        .iter()
        .find(|process| process.key.pid == 0)
        .unwrap();
    assert_eq!(*idle.name, *"System Idle Process");
    assert_eq!(
        WindowsDetails.details(idle.key),
        Err(DetailsError::Protected)
    );
}

/// A UI allocates a lot while it starts, on other threads.
#[test]
fn source_starts_while_another_thread_allocates() {
    drop(Running::start("allocate"));
}

/// In a process of its own, because the other tests open handles too.
#[test]
fn repeated_sampling_leaks_no_handles() {
    drop(Running::start("count handles"));
}
