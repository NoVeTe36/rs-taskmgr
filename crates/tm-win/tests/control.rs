#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

//! Acts only on processes that the test itself started.

mod running;

use std::time::{Duration, Instant};

use running::{READY, ROLE, Running};
use tm_collector::{Closing, ControlError, Left, Priority, ProcessControl, SystemSource};
use tm_core::{ProcessKey, RawSample};
use tm_win::{WindowsControl, WindowsSource};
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
        "parent" => {
            ready();
            // Starts children as fast as it can, each of which ends by itself if the test forgets it.
            // Without a limit, a slow machine drowns in them.
            let mut children = Vec::new();
            for _ in 0..40 {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child.args(["child", "--exact"]).env(ROLE, "short");
                // Fails for a child that the test ends while Windows is still starting it.
                children.extend(child.stdout(std::process::Stdio::null()).spawn());
            }
            std::thread::sleep(Duration::from_secs(20));
        }
        "short" => std::thread::sleep(Duration::from_secs(20)),
        "window" => {
            show_window(ready);
            // Nobody reads the output any more, so the test harness could not end well.
            std::process::exit(0);
        }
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
    WindowsControl::new().terminate(key).unwrap();
    assert!(idle.0.try_wait().unwrap().is_some(), "waits for the end");
    // `idle` still holds a handle, so Windows still knows the id.
    assert_eq!(
        WindowsControl::new().terminate(key),
        Err(ControlError::Gone)
    );
    assert_eq!(WindowsControl::new().close(key), Err(ControlError::Gone));
}

/// The processes that `parent` started and that are still running.
fn children(parent: ProcessKey) -> Vec<ProcessKey> {
    let mut sample = RawSample::default();
    WindowsSource::new().unwrap().sample(&mut sample).unwrap();
    let children = sample
        .processes
        .iter()
        .filter(|process| process.parent_pid == parent.pid && process.key.created > parent.created)
        .map(|process| process.key);
    children
        .filter(|&key| WindowsControl::new().is_running(key))
        .collect()
}

#[test]
fn tree_is_scanned_again() {
    let mut parent = Running::start("parent");
    let key = parent.key();
    let deadline = Instant::now() + Duration::from_secs(20);
    while children(key).len() < 3 {
        assert!(Instant::now() < deadline, "no children");
    }
    assert_eq!(WindowsControl::new().terminate_tree(key, &[]), []);
    assert!(parent.0.try_wait().unwrap().is_some());
    assert_eq!(children(key), []);
}

#[test]
fn tree_leaves_out_the_spared() {
    let mut parent = Running::start("parent");
    let key = parent.key();
    // It may still be starting children, so there can be one more.
    let left = WindowsControl::new().terminate_tree(key, &[key.pid]);
    let is_late = |left: &Left| left.key != key && left.error == ControlError::StillRunning;
    assert!(left.iter().all(is_late), "{left:?}");
    assert!(parent.0.try_wait().unwrap().is_none());
    assert_eq!(WindowsControl::new().terminate_tree(key, &[]), []);
}

#[test]
fn wrong_creation_time_touches_nothing() {
    let mut window = Running::start("window");
    let key = ProcessKey {
        created: window.key().created + 1,
        ..window.key()
    };
    // Comes from whoever started the test, so it is not always normal.
    let priority = WindowsControl::new().priority(window.key()).unwrap();
    let other = match priority {
        Some(Priority::Low) => Priority::BelowNormal,
        _ => Priority::Low,
    };
    let gone = ControlError::Gone;
    assert_eq!(WindowsControl::new().close(key), Err(gone.clone()));
    assert_eq!(WindowsControl::new().terminate(key), Err(gone.clone()));
    let left = Left {
        key,
        error: gone.clone(),
    };
    assert_eq!(WindowsControl::new().terminate_tree(key, &[]), [left]);
    assert!(!WindowsControl::new().is_running(key));
    assert_eq!(WindowsControl::new().suspend(key), Err(gone.clone()));
    assert_eq!(WindowsControl::new().resume(key), Err(gone.clone()));
    assert_eq!(WindowsControl::new().priority(key), Err(gone.clone()));
    let result = WindowsControl::new().set_priority(key, other);
    assert_eq!(result, Err(gone));

    std::thread::sleep(Duration::from_millis(300));
    assert!(window.0.try_wait().unwrap().is_none(), "still running");
    let now = WindowsControl::new().priority(window.key());
    assert_eq!(now, Ok(priority));
}

#[test]
fn close_asks_the_window() {
    let mut window = Running::start("window");
    let mut other = Running::start("window");
    let result = WindowsControl::new().close(window.key());
    assert_eq!(result, Ok(Closing::Asked));
    assert!(has_ended(&mut window), "closing its window ends the child");
    // Not the code that `terminate` gives.
    assert_eq!(window.0.wait().unwrap().code(), Some(0));
    assert!(other.0.try_wait().unwrap().is_none(), "another window");
}

#[test]
fn process_without_a_window_is_left_running() {
    let mut idle = Running::start("idle");
    let result = WindowsControl::new().close(idle.key());
    assert_eq!(result, Ok(Closing::NoWindow));
    assert!(idle.0.try_wait().unwrap().is_none());
}

#[test]
fn suspended_child_stops_working() {
    assert!(WindowsControl::new().can_suspend());
    let busy = Running::start("busy");
    assert!(work(&busy) > 0);
    WindowsControl::new().suspend(busy.key()).unwrap();
    // The threads stop a moment after the call.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(work(&busy), 0);
    WindowsControl::new().resume(busy.key()).unwrap();
    assert!(work(&busy) > 0);
}

/// Windows counts, but nobody at the window does.
#[test]
fn one_resume_undoes_every_suspend() {
    let busy = Running::start("busy");
    for _ in 0..3 {
        WindowsControl::new().suspend(busy.key()).unwrap();
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(work(&busy), 0);
    WindowsControl::new().resume(busy.key()).unwrap();
    assert!(work(&busy) > 0);
}

#[test]
fn suspended_child_can_be_ended() {
    let mut busy = Running::start("busy");
    WindowsControl::new().suspend(busy.key()).unwrap();
    WindowsControl::new().terminate(busy.key()).unwrap();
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
        WindowsControl::new()
            .set_priority(idle.key(), priority)
            .unwrap();
        let now = WindowsControl::new().priority(idle.key());
        assert_eq!(now, Ok(Some(priority)));
    }
}
