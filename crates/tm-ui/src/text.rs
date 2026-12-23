//! Every word the window shows.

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

/// For a screen reader: which line this is, but not the numbers, which change all the time.
#[must_use]
pub fn line_label(name: &str, position: usize, count: usize) -> String {
    format!("{name}, {position} trên {count}")
}
