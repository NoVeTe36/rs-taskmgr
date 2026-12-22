#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use std::path::PathBuf;
use std::process::{Command, Output};

fn tm_bench(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tm-bench"))
        .args(args)
        .output()
        .unwrap()
}

/// A file in the test binary's own scratch directory, removed at the end of the test.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("tm-bench-{}-{name}", std::process::id())))
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn watching_a_process_that_is_gone_writes_no_result() {
    let mut child = Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
    child.wait().unwrap();
    let pid = child.id().to_string();
    let file = TempFile::new("gone.json");
    let run = tm_bench(&[
        "watch",
        "--pid",
        &pid,
        "--seconds",
        "1",
        "--out",
        file.path(),
    ]);
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("is not running"));
    assert!(!file.0.exists());
}

#[test]
fn unknown_arguments_show_the_usage() {
    for args in [&["watch"][..], &["snapshot", "--top"], &["collect"], &[]] {
        let run = tm_bench(args);
        assert_eq!(run.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&run.stderr).contains("usage:"),
            "{args:?}"
        );
    }
}

#[test]
fn snapshot_prints_as_many_processes_as_asked() {
    let run = tm_bench(&["snapshot", "--top", "5"]);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let text = String::from_utf8(run.stdout).unwrap();
    let (_, processes) = text.split_once("  Name").unwrap();
    assert_eq!(processes.trim().lines().count(), 5, "{text}");
}

#[test]
fn collect_prints_its_pid_and_its_times() {
    let run = tm_bench(&["collect", "--interval-ms", "100", "--seconds", "1"]);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    let text = String::from_utf8(run.stdout).unwrap();
    assert!(text.starts_with("pid "), "{text}");
    assert!(text.contains("\"p99_ms\""), "{text}");
}
