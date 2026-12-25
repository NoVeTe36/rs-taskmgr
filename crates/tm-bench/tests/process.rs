#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::net::{TcpListener, UdpSocket};
use std::process::Command;
use std::time::{Duration, Instant};

use tm_bench::process::{BenchError, Process, cycle_clock, sample};

const WINDOW: Duration = Duration::from_millis(200);

#[test]
fn counts_the_sockets_a_process_holds() {
    let before = sample(std::process::id(), WINDOW).unwrap().sockets;
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    assert_eq!(
        sample(std::process::id(), WINDOW).unwrap().sockets,
        before + 2
    );
    drop((tcp, udp));
}

#[test]
fn counts_the_handles_a_process_holds() {
    // The other tests open and close handles of this process meanwhile. Far fewer than these.
    const FILES: u32 = 500;
    let before = sample(std::process::id(), WINDOW).unwrap().handles;
    let files: Vec<_> = (0..FILES)
        .map(|_| std::fs::File::open("Cargo.toml").unwrap())
        .collect();
    let after = sample(std::process::id(), WINDOW).unwrap().handles;
    assert!(after >= before + FILES * 9 / 10, "{before} then {after}");
    drop(files);
}

#[test]
fn sees_memory_a_process_touches() {
    let before = sample(std::process::id(), WINDOW)
        .unwrap()
        .private_working_set;
    let block = vec![1_u8; 64 << 20];
    let after = sample(std::process::id(), WINDOW)
        .unwrap()
        .private_working_set;
    assert_eq!(std::hint::black_box(&block)[4096], 1);
    assert!(before > 0);
    assert!(after >= before + (60 << 20), "{before} then {after}");
}

#[test]
fn a_busy_thread_is_about_one_core() {
    let busy = std::thread::spawn(|| {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
    });
    let cpu = sample(std::process::id(), Duration::from_millis(500))
        .unwrap()
        .cpu_percent;
    busy.join().unwrap();
    assert!(cpu > 50.0, "{cpu}");
}

#[test]
fn cycles_name_the_busy_thread() {
    let process = Process::open(std::process::id()).unwrap();
    let busy = std::thread::Builder::new().name("busy".into());
    let busy = busy.spawn(|| {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
    });
    std::thread::sleep(Duration::from_millis(200));
    let used = || {
        let threads = process.threads().unwrap();
        threads.into_values().find(|(name, _)| name == "busy")
    };
    let (clock, before) = (cycle_clock(), used().unwrap().1);
    let whole_before = process.cycles().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let share = (used().unwrap().1 - before) as f64 / (cycle_clock() - clock) as f64;
    let whole = process.cycles().unwrap() - whole_before;
    busy.unwrap().join().unwrap();
    assert!((0.5..1.1).contains(&share), "{share}");
    assert!(whole > 0);
}

#[test]
fn an_exited_process_is_an_error() {
    let mut child = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    // `child` still holds a handle, so Windows can still open the process by its id.
    assert!(
        matches!(sample(pid, WINDOW), Err(BenchError::ProcessGone { pid: gone }) if gone == pid)
    );
}
