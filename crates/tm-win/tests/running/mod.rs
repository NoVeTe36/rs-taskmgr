//! A process that a test starts, and that ends with the test.

use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command, Stdio};

use tm_core::ProcessKey;
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::Threading::GetProcessTimes;

/// Tells `child` what to do. Not set in a normal test run.
pub const ROLE: &str = "TM_WIN_TEST_CHILD";
pub const READY: &str = "child is ready";

/// A process started by a test, ended with it.
pub struct Running(pub Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Running {
    /// Runs this same program as `child` in the given role, and waits until it is ready.
    pub fn start(role: &str) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child", "--exact", "--nocapture"])
            .env(ROLE, role)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut running = Self(child);
        running.wait_until_ready(output);
        running
    }

    pub fn wait_until_ready(&mut self, output: impl BufRead) {
        let mut lines = output.lines().map_while(Result::ok);
        assert!(lines.any(|line| line.contains(READY)), "child ended early");
    }

    pub fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    pub fn key(&self) -> ProcessKey {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the child's handle is open and the pointers are distinct, live FILETIMEs.
        unsafe { GetProcessTimes(self.handle(), created, exited, kernel, user) }.unwrap();
        ProcessKey {
            pid: self.0.id(),
            created: u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime),
        }
    }
}
