#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::net::{TcpListener, UdpSocket};
use std::process::Command;
use std::time::{Duration, Instant};

use tm_bench::process::{BenchError, sample};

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
    let before = sample(std::process::id(), WINDOW).unwrap().handles;
    let files: Vec<_> = (0..50)
        .map(|_| std::fs::File::open("Cargo.toml").unwrap())
        .collect();
    let after = sample(std::process::id(), WINDOW).unwrap().handles;
    assert!(
        after >= before + files.len() as u32,
        "{before} then {after}"
    );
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
fn an_exited_process_is_an_error() {
    let mut child = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    // `child` still holds a handle, so Windows can still open the process by its id.
    assert!(
        matches!(sample(pid, WINDOW), Err(BenchError::ProcessGone { pid: gone }) if gone == pid)
    );
}
