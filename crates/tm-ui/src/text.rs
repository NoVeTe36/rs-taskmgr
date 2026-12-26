//! Every word the window shows.

use tm_collector::{ControlError, DetailsError, ElevateError, Priority, SourceError, StartupError};
use tm_core::{Column, StartupSource, Switch};

use crate::actions::{Action, Restart, State, Verb};
use crate::machine::Tile;
use crate::startup::Refusal;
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
pub const READ: &str = "Đọc";
pub const WRITTEN: &str = "Ghi";
/// The largest value of a chart.
pub const PEAK: &str = "Đỉnh 60 giây";
pub const USAGE: &str = "Sử dụng";
pub const IN_USE: &str = "Đang dùng";
pub const FREE: &str = "Còn trống";
pub const SHARE: &str = "Tỷ lệ";
pub const COMMITTED: &str = "Đã cấp phát";
pub const BUSY: &str = "Bận";
pub const RECEIVED: &str = "Nhận";
pub const SENT: &str = "Gửi";
pub const DEDICATED: &str = "Bộ nhớ riêng";
pub const SHARED: &str = "Bộ nhớ dùng chung";
pub const TEMPERATURE: &str = "Nhiệt độ";
pub const EACH_PROCESSOR: &str = "Từng luồng xử lý";
pub const USAGE_AXIS: &str = "% sử dụng";
pub const MEMORY_AXIS: &str = "% bộ nhớ đang dùng";
pub const DISK_AXIS: &str = "% thời gian bận";
pub const NETWORK_AXIS: &str = "Nhận và gửi";
/// The left and the right edge of a chart.
pub const MINUTE_AGO: &str = "60 giây trước";
pub const NOW: &str = "bây giờ";
pub const NETWORK: &str = "Mạng";
pub const NO_NUMBERS: &str = "Windows không cho số liệu nào.";

pub const GPU: &str = "GPU";

#[must_use]
pub fn tile(tile: Tile) -> &'static str {
    match tile {
        Tile::Cpu => CPU,
        Tile::Memory => MEMORY,
        Tile::Disks => DISK,
        Tile::Network => NETWORK,
        Tile::Gpus => GPU,
    }
}

#[must_use]
pub fn gpu(position: usize) -> String {
    format!("{GPU} {position}")
}

#[must_use]
pub fn processors(count: usize) -> String {
    format!("{count} luồng xử lý")
}

/// [`processors`], where there is little room.
#[must_use]
pub fn threads(count: usize) -> String {
    format!("{count} luồng")
}

pub const RHYTHM: &str = "Cập nhật mỗi";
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

/// Why a button does nothing.
pub const NO_PATH: &str = "Không biết đường dẫn";
pub const PATH: &str = "Đường dẫn";
pub const COMMAND_LINE: &str = "Command line";
pub const READING: &str = "Đang đọc…";
pub const KIND: &str = "Loại";
pub const IS_32_BIT: &str = "32-bit";

#[must_use]
pub fn no_details(error: &DetailsError) -> String {
    match error {
        DetailsError::NeedsAdministrator => "Cần quyền Administrator".into(),
        DetailsError::Protected => "Được Windows bảo vệ".into(),
        DetailsError::Gone => "Tiến trình đã thoát".into(),
        DetailsError::Windows { call, code } => {
            format!("Không đọc được ({call}, mã 0x{code:08X})")
        }
    }
}

#[must_use]
pub fn processes(count: usize) -> String {
    format!("{count} tiến trình")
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

pub const FORCE: &str = "Buộc dừng";
pub const RESTART_ELEVATED: &str = "Mở lại với quyền Administrator";
/// [`RESTART_ELEVATED`], where there is little room.
pub const RIGHTS: &str = "Lấy quyền Administrator";
pub const IS_ELEVATED: &str = "Có quyền Administrator";
pub const DISMISS: &str = "Đóng thông báo";
pub const CANCEL: &str = "Hủy";
pub const LOCATE: &str = "Mở vị trí file";

#[must_use]
pub fn verb(verb: Verb) -> &'static str {
    match verb {
        Verb::Close => "Kết thúc",
        Verb::End => FORCE,
        Verb::EndTree => "Dừng cả cây",
        Verb::Suspend => "Tạm dừng",
        Verb::Resume => "Chạy tiếp",
        Verb::Prioritise(_) => "Đổi mức ưu tiên",
        Verb::Locate => LOCATE,
    }
}

pub const PRIORITIES: &str = "Mức ưu tiên ▸";
/// The button that opens the same menu.
pub const PRIORITY: &str = "Mức ưu tiên";

#[must_use]
pub fn priority(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "Cao",
        Priority::AboveNormal => "Trên bình thường",
        Priority::Normal => "Bình thường",
        Priority::BelowNormal => "Dưới bình thường",
        Priority::Low => "Thấp",
    }
}

/// The question before an action, and what it costs.
#[must_use]
pub fn question(action: &Action) -> (String, &'static str) {
    let (verb_asked, name, count) = (action.verb, &action.name, action.keys.len());
    let question = format!("{} {name}, {}?", verb(verb_asked), processes(count));
    let cost = match verb_asked {
        _ if action.services > 0 => {
            "Trong đó có dịch vụ chạy nền của Windows hoặc của app khác. Dừng nó có thể làm mất mạng, mất tiếng hoặc buộc bạn khởi động lại máy."
        }
        Verb::Suspend => "App sẽ đứng im cho đến khi bạn chọn Chạy tiếp.",
        Verb::EndTree => {
            "Mọi tiến trình do nó mở ra cũng bị dừng. Dữ liệu chưa lưu sẽ mất, không lấy lại được."
        }
        _ => "Dữ liệu chưa lưu sẽ mất, không lấy lại được.",
    };
    (question, cost)
}

/// Where an action stands. `None` while its question is on the screen.
#[must_use]
pub fn action(action: &Action) -> Option<String> {
    let (name, count) = (&action.name, action.keys.len());
    let verb_name = verb(action.verb);
    Some(match &action.state {
        State::Asking => return None,
        // Explorer shows the result.
        State::Running | State::Done if action.verb == Verb::Locate => return None,
        State::NotFound(error) => {
            format!("Không mở được vị trí file của {name} ({}).", refusal(error))
        }
        State::Running if action.verb == Verb::Close => format!("Đang chờ {name} đóng…"),
        State::Running => format!("{verb_name} {name}: đang làm…"),
        State::StillOpen => format!("{name} chưa thoát, còn {}.", processes(count)),
        State::Done if action.verb == Verb::Close => format!("{name} đã đóng."),
        State::Done => format!("{verb_name} {name}: xong."),
        State::Refused => {
            format!(
                "Không {} được chính app này hoặc nhân Windows.",
                verb_name.to_lowercase()
            )
        }
        State::ManyServices => format!(
            "Chưa làm gì. {name} có {} dịch vụ chạy nền, dừng cùng lúc có thể làm Windows ngừng hoạt động. Nếu thật sự cần, hãy chọn từng tiến trình.",
            action.services
        ),
        State::Broken => format!("{verb_name} {name}: không làm được vì app gặp lỗi."),
        State::Failed(left) => {
            let shown = left
                .iter()
                .take(LEFT_SHOWN)
                .map(|left| format!("{}: {}", action.name_of(left.key), refusal(&left.error)));
            let mut message = format!(
                "{verb_name} {name}: còn {} trên {} chưa được. {}",
                left.len(),
                processes(count.max(left.len())),
                shown.collect::<Vec<_>>().join("; "),
            );
            if left.len() > LEFT_SHOWN {
                message.push_str("; …");
            }
            message
        }
    })
}

/// More names than this say nothing new.
const LEFT_SHOWN: usize = 3;

#[must_use]
pub fn refusal(error: &ControlError) -> String {
    match error {
        ControlError::NeedsAdministrator => "cần quyền Administrator".into(),
        ControlError::Protected => "được Windows bảo vệ".into(),
        ControlError::Critical => "Windows không chạy được nếu thiếu nó".into(),
        ControlError::Gone => "đã thoát".into(),
        ControlError::StillRunning => "chưa thoát hẳn".into(),
        ControlError::Windows { call, code } => format!("{call}, mã 0x{code:08X}"),
    }
}

#[must_use]
pub fn restart(restart: &Restart) -> String {
    match restart {
        Restart::Asking => {
            "Đang chờ bạn trả lời Windows. Đồng ý thì app mở lại với đúng phần đang xem.".into()
        }
        Restart::Cancelled => "Đã hủy, app vẫn chạy như cũ.".into(),
        Restart::Failed(error) => {
            let reason = match error {
                ElevateError::Cancelled => String::new(),
                ElevateError::Windows { call, code } => format!(" ({call}, mã 0x{code:08X})"),
            };
            format!("Không xin được quyền Administrator{reason}.")
        }
        Restart::Broken => "Không mở lại được vì app gặp lỗi.".into(),
    }
}

/// The parts of the window.
pub const WHOLE_MACHINE: &str = "Cả máy";
pub const STATUS: &str = "Thanh trạng thái";
pub const CLOSE_PANEL: &str = "Đóng khung";
pub const MINIMIZE: &str = "Thu nhỏ";
pub const MAXIMIZE: &str = "Phóng to";
pub const RESTORE: &str = "Khôi phục kích thước";
pub const CLOSE_WINDOW: &str = "Đóng cửa sổ";
/// [`STARTUP`], where there is little room.
pub const STARTUP_BUTTON: &str = "Khởi động";
pub const STARTUP: &str = "Khởi động cùng Windows";
pub const STARTUP_FILTER: &str = "Lọc theo tên (Ctrl+F)";
pub const STARTUP_READING: &str = "Đang đọc danh sách…";
pub const STARTUP_NOT_READ: &str = "Không đọc được danh sách vì app gặp lỗi. Bấm F5 để thử lại.";
pub const NO_STARTUP: &str = "Danh sách trống.";
pub const NO_STARTUP_MATCH: &str = "Không có app nào khớp";
pub const STARTUP_NOTE: &str = "Chưa gồm app từ Microsoft Store và tác vụ của Task Scheduler. Bật, tắt có hiệu lực từ lần đăng nhập sau; app đang chạy không bị đóng.";
pub const STARTUP_SETTINGS: &str = "Mở trong Cài đặt Windows";
/// [`STARTUP_SETTINGS`], where there is little room.
pub const SETTINGS: &str = "Cài đặt";
pub const SETTINGS_NOT_OPENED: &str = "Không mở được Cài đặt Windows";
pub const NO_ENTRY_SELECTED: &str = "Chọn một mục để xem file chạy và mở vị trí của nó.";
/// The entry in the unnamed value of its registry key.
pub const UNNAMED: &str = "(Mặc định)";

#[must_use]
pub fn switch(switch: Option<Switch>) -> &'static str {
    match switch {
        Some(Switch::On) => "Bật",
        Some(Switch::Off) => "Tắt",
        None => "Không rõ",
    }
}

#[must_use]
pub fn startup_source(source: StartupSource) -> &'static str {
    match source {
        StartupSource::User => "Của bạn",
        StartupSource::UserFolder => "Thư mục Startup của bạn",
        StartupSource::Machine => "🛡 Mọi người dùng",
        StartupSource::Machine32 => "🛡 Mọi người dùng (32-bit)",
        StartupSource::MachineFolder => "🛡 Thư mục Startup chung",
    }
}

#[must_use]
pub fn missing(path: &str) -> String {
    format!("Không tìm thấy file: {path}")
}

#[must_use]
pub fn remote(path: &str) -> String {
    format!("{path} (không ở ổ đĩa của máy này, chưa kiểm tra)")
}

#[must_use]
pub fn switching(name: &str, to: Switch) -> String {
    format!("{} {name}: đang làm…", switch(Some(to)))
}

#[must_use]
pub fn switched(name: &str, to: Switch) -> String {
    match to {
        Switch::On => format!("Đã bật mục {name}, có hiệu lực từ lần đăng nhập sau."),
        Switch::Off => format!("Đã tắt mục {name}, có hiệu lực từ lần đăng nhập sau."),
    }
}

/// Why an entry is still as it was.
#[must_use]
pub fn not_switched(name: &str, refusal: &Refusal) -> String {
    match refusal {
        Refusal::Broken => format!("Không đổi được {name} vì app gặp lỗi."),
        Refusal::Startup(error) => match error {
            StartupError::Already => {
                format!("{name} vừa được đổi ở nơi khác, nên app này không ghi gì.")
            }
            StartupError::Gone => format!("{name} không còn trong danh sách khởi động."),
            StartupError::Unknown => format!(
                "Trạng thái của {name} không đọc được hoặc app này chưa hiểu, nên app không đổi."
            ),
            error => format!("Không đổi được {name} ({}).", startup_error(error)),
        },
    }
}

#[must_use]
pub fn not_located(name: &str) -> String {
    format!("Không mở được vị trí file của {name}")
}

fn startup_error(error: &StartupError) -> String {
    match error {
        StartupError::NeedsAdministrator => "cần quyền Administrator".into(),
        StartupError::Already => "đã như vậy từ trước".into(),
        StartupError::Gone => "không còn nữa".into(),
        StartupError::Unknown => "trạng thái lạ".into(),
        StartupError::NotKept => "Windows không giữ trạng thái mới".into(),
        StartupError::Windows { call, code } => format!("{call}, mã 0x{code:08X}"),
    }
}

/// The sources that are missing in the list, and why.
#[must_use]
pub fn unread(unread: &[(StartupSource, StartupError)]) -> String {
    let sources = unread
        .iter()
        .map(|(source, error)| format!("{} ({})", startup_source(*source), startup_error(error)));
    format!(
        "Danh sách còn thiếu, chưa đọc được: {}.",
        sources.collect::<Vec<_>>().join("; ")
    )
}
