#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

//! The run that Windows would start with administrator rights, here without them. It acts only on
//! a process that the test itself started.

use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::Threading::GetProcessTimes;

const ROLE: &str = "TM_APP_TEST_CHILD";

/// Not a test of its own: the other test starts this program again to run it.
#[test]
fn child() {
    if std::env::var_os(ROLE).is_some() {
        std::io::stdin().read_line(&mut String::new()).unwrap();
    }
}

fn created(child: &Child) -> u64 {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    let process = HANDLE(child.as_raw_handle());
    // SAFETY: the child's handle is open and the pointers are distinct, live FILETIMEs.
    unsafe { GetProcessTimes(process, created, exited, kernel, user) }.unwrap();
    u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)
}

/// The exit code of `rs-taskmgr.exe --act end --process <process>`.
fn end(process: &str) -> Option<i32> {
    let mut program = Command::new(env!("CARGO_BIN_EXE_rs-taskmgr"));
    program.args(["--act", "end", "--process", process]);
    program.status().unwrap().code()
}

#[test]
fn acts_on_a_real_process() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["child", "--exact"])
        .env(ROLE, "")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let (pid, created) = (child.id(), created(&child));

    assert_eq!(end("nonsense"), Some(2));
    assert_eq!(end(&format!("{pid}:{}", created + 1)), Some(0));
    assert!(child.try_wait().unwrap().is_none(), "another process");
    assert_eq!(end(&format!("{pid}:{created}")), Some(0));
    let ended = child.try_wait().unwrap();
    let _ = child.kill();
    assert!(ended.is_some());
}

/// Only an entry that is not there: this run would change the computer that the test runs on.
#[test]
fn startup_run_leaves_what_it_does_not_find() {
    let name: String = format!("rs-taskmgr test {}", std::process::id())
        .encode_utf16()
        .map(|unit| format!("{unit:04x}"))
        .collect();
    let run = |entry: &str| {
        let mut program = Command::new(env!("CARGO_BIN_EXE_rs-taskmgr"));
        program.args(["--startup", "off", entry]);
        program.status().unwrap().code()
    };
    for source in ["machine", "machine-32", "machine-folder"] {
        assert_eq!(run(&format!("{source}:{name}")), Some(12), "{source}");
    }
    assert_eq!(run(&format!("user:{name}")), Some(2));
    assert_eq!(run("machine"), Some(2));
}
