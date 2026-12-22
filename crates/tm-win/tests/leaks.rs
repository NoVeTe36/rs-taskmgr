//! One test in a program of its own, because other tests allocate memory too.
#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

use tm_collector::SystemSource;
use tm_core::RawSample;
use tm_win::WindowsSource;

#[test]
fn adapter_table_is_freed() {
    let mut source = WindowsSource::new().unwrap();
    let mut sample = RawSample::default();
    let mut private_bytes = || {
        source.sample(&mut sample).unwrap();
        let own = std::process::id();
        let process = sample
            .processes
            .iter()
            .find(|process| process.key.pid == own);
        process.unwrap().private_bytes
    };
    for _ in 0..50 {
        private_bytes();
    }
    let before = private_bytes();
    for _ in 0..1000 {
        private_bytes();
    }
    let after = private_bytes();
    assert!(after <= before + (1 << 20), "{before} became {after}");
}
