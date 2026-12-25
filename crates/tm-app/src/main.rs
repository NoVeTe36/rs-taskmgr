//! Hands the window what it needs from Windows.
#![forbid(unsafe_code)]
// A release build has no console window; a debug build keeps one for its messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod first_page;
#[cfg(all(windows, feature = "measure"))]
mod measure;

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    #[cfg(feature = "measure")]
    tm_ui::reached("main");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tm_win::show_error(
                "rs-taskmgr",
                &format!("Không mở được rs-taskmgr.\n\n{error:#}"),
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn run() -> anyhow::Result<()> {
    use std::sync::Arc;

    use tm_ui::{Page, Platform, Services};
    use tm_win::{WindowsControl, WindowsDetails, WindowsIcons, WindowsSource, WindowsStartup};

    let is_elevated = tm_win::is_elevated();
    if is_elevated {
        // Without it, the window still shows why an action was refused.
        let _ = tm_win::reach_system_processes();
    }
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let first_page = first_page::from_arguments(&arguments);
    let services = Services {
        first_page: first_page.unwrap_or(Page::Processes),
        open_source: Box::new(|| Ok(Box::new(WindowsSource::new()?))),
        open_icons: Box::new(|| Some(Box::new(WindowsIcons::new()?))),
        platform: Platform {
            details: Arc::new(WindowsDetails),
            control: Arc::new(WindowsControl::new()),
            locate: Arc::new(tm_win::show_in_folder),
            startup: Arc::new(WindowsStartup::new()),
            open_startup_settings: Arc::new(tm_win::open_startup_settings),
            elevate: (!is_elevated).then(|| {
                Arc::new(|page| tm_win::run_elevated(&first_page::to_arguments(page))) as _
            }),
        },
        has_mica: tm_win::has_mica(),
    };
    #[cfg(feature = "measure")]
    if first_page.is_none()
        && let Some(options) = measure::Options::from_args()?
    {
        return options.run(services);
    }
    tm_ui::run(services)?;
    Ok(())
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("rs-taskmgr: Windows only");
    ExitCode::FAILURE
}
