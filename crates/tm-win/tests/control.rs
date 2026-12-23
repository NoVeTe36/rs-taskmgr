#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

//! Acts only on processes that the test itself started.

mod running;

use std::time::{Duration, Instant};

use running::{READY, ROLE, Running};
use tm_collector::{Closing, ControlError, Priority, ProcessControl};
use tm_core::ProcessKey;
use tm_win::WindowsControl;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetProcessTimes;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, IsWindow, MSG, WINDOW_EX_STYLE,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::w;

/// Not a test of its own: the other tests start this program again to run it.
#[test]
fn child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let ready = || println!("\n{READY}");
    match role.as_str() {
        "idle" => {
            ready();
            std::io::stdin().read_line(&mut String::new()).unwrap();
        }
        "busy" => {
            ready();
            loop {
                std::hint::spin_loop();
            }
        }
        "window" => show_window(ready),
        _ => panic!("unknown role {role}"),
    }
}

/// Shows a window until somebody closes it.
fn show_window(ready: impl FnOnce()) {
    let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
    let (class, title, ex) = (w!("STATIC"), w!("tm-win test"), WINDOW_EX_STYLE::default());
    // SAFETY: the class is built in, the texts are static and nothing else is passed.
    let window = unsafe {
        CreateWindowExW(
            ex, class, title, style, 0, 0, 200, 100, None, None, None, None,
        )
    }
    .unwrap();
    ready();
    let mut message = MSG::default();
    // SAFETY: the window belongs to this thread and `message` is live.
    unsafe {
        while IsWindow(Some(window)).as_bool() && GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn has_ended(running: &mut Running) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if running.0.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn cpu_time(running: &Running) -> u64 {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the child's handle is open and the pointers are distinct, live FILETIMEs.
    unsafe { GetProcessTimes(running.handle(), created, exited, kernel, user) }.unwrap();
    [kernel, user]
        .iter()
        .map(|time| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime))
        .sum()
}

/// Processor time that the child uses in half a second.
fn work(running: &Running) -> u64 {
    let before = cpu_time(running);
    std::thread::sleep(Duration::from_millis(500));
    cpu_time(running) - before
}

#[test]
fn terminate_ends_the_child() {
    let mut idle = Running::start("idle");
    let key = idle.key();
    WindowsControl.terminate(key).unwrap();
    assert!(idle.0.try_wait().unwrap().is_some(), "waits for the end");
    // `idle` still holds a handle, so Windows still knows the id.
    assert_eq!(WindowsControl.terminate(key), Err(ControlError::Gone));
    assert_eq!(WindowsControl.close(key), Err(ControlError::Gone));
}

#[test]
fn wrong_creation_time_touches_nothing() {
    let mut window = Running::start("window");
    let key = ProcessKey {
        created: window.key().created + 1,
        ..window.key()
    };
    let gone = ControlError::Gone;
    assert_eq!(WindowsControl.close(key), Err(gone.clone()));
    assert_eq!(WindowsControl.terminate(key), Err(gone.clone()));
    assert_eq!(WindowsControl.suspend(key), Err(gone.clone()));
    assert_eq!(WindowsControl.resume(key), Err(gone.clone()));
    assert_eq!(WindowsControl.priority(key), Err(gone.clone()));
    let result = WindowsControl.set_priority(key, Priority::Low);
    assert_eq!(result, Err(gone));

    std::thread::sleep(Duration::from_millis(300));
    assert!(window.0.try_wait().unwrap().is_none(), "still running");
    let priority = WindowsControl.priority(window.key());
    assert_eq!(priority, Ok(Some(Priority::Normal)));
}

#[test]
fn close_asks_the_window() {
    let mut window = Running::start("window");
    let result = WindowsControl.close(window.key());
    assert_eq!(result, Ok(Closing::Asked));
    assert!(has_ended(&mut window), "closing its window ends the child");
    // Not the code that `terminate` gives.
    assert_eq!(window.0.wait().unwrap().code(), Some(0));
}

#[test]
fn process_without_a_window_is_left_running() {
    let mut idle = Running::start("idle");
    let result = WindowsControl.close(idle.key());
    assert_eq!(result, Ok(Closing::NoWindow));
    assert!(idle.0.try_wait().unwrap().is_none());
}

#[test]
fn suspended_child_stops_working() {
    assert!(WindowsControl.can_suspend());
    let busy = Running::start("busy");
    assert!(work(&busy) > 0);
    WindowsControl.suspend(busy.key()).unwrap();
    // The threads stop a moment after the call.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(work(&busy), 0);
    WindowsControl.resume(busy.key()).unwrap();
    assert!(work(&busy) > 0);
}

#[test]
fn suspended_child_can_be_ended() {
    let mut busy = Running::start("busy");
    WindowsControl.suspend(busy.key()).unwrap();
    WindowsControl.terminate(busy.key()).unwrap();
    assert!(busy.0.try_wait().unwrap().is_some());
}

#[test]
fn priority_is_read_back() {
    let idle = Running::start("idle");
    for priority in [
        Priority::Low,
        Priority::BelowNormal,
        Priority::AboveNormal,
        Priority::High,
        Priority::Normal,
    ] {
        WindowsControl.set_priority(idle.key(), priority).unwrap();
        let now = WindowsControl.priority(idle.key());
        assert_eq!(now, Ok(Some(priority)));
    }
}
