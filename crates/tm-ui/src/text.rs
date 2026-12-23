//! Every word the window shows.

use tm_collector::SourceError;
use tm_core::Column;

use crate::table::Layout;

pub const TITLE: &str = "rs-taskmgr";
pub const LOADING: &str = "Đang đọc số liệu…";
pub const PROCESSES: &str = "Tiến trình";
pub const FILTER: &str = "Lọc theo tên hoặc PID (Ctrl+F)";
pub const NO_MATCH: &str = "Không có tiến trình nào khớp";
pub const OPEN: &str = "Mở";
pub const CLOSE: &str = "Thu gọn";

#[must_use]
pub fn column(column: Column) -> &'static str {
    match column {
        Column::Name => "Tên",
        Column::Pid => "PID",
        Column::Cpu => "CPU %",
        Column::WorkingSet => "Working Set",
        Column::PrivateBytes => "Private Bytes",
        Column::Io => "I/O",
    }
}

#[must_use]
pub fn layout(layout: Layout) -> &'static str {
    match layout {
        Layout::Apps => "App",
        Layout::Tree => "Cây",
        Layout::Flat => "Phẳng",
    }
}

pub const CPU: &str = "CPU";
pub const MEMORY: &str = "RAM";
pub const DISK: &str = "Đĩa";
pub const NETWORK: &str = "Mạng";
pub const EVERY_SECOND: &str = "1 giây";
pub const EVERY_TWO_SECONDS: &str = "2 giây";
pub const PAUSED: &str = "Tạm dừng";

#[must_use]
pub fn problem(error: &SourceError) -> String {
    match error {
        SourceError::Unsupported { reason } => {
            format!("Chưa hỗ trợ bản Windows này ({reason}).")
        }
        SourceError::Windows { call, code } => {
            format!("Windows không trả số liệu ({call}, mã 0x{code:08X}).")
        }
        SourceError::Stopped => "Đã ngừng cập nhật vì app gặp lỗi. Hãy mở lại app.".into(),
    }
}

#[must_use]
pub fn stale(seconds: u64) -> String {
    format!("Số liệu cũ {seconds} giây")
}

/// For a screen reader: which line this is, but not the numbers, which change all the time.
#[must_use]
pub fn line_label(name: &str, position: usize, count: usize) -> String {
    format!("{name}, {position} trên {count}")
}
