//! Every word the window shows.

use tm_collector::{ControlError, DetailsError, ElevateError, Priority, SourceError};
use tm_core::Column;

use crate::actions::{Action, State, Verb};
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
pub const READ: &str = "đọc";
pub const WRITTEN: &str = "ghi";
/// Before the largest value of a chart.
pub const PEAK: &str = "đỉnh";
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

pub const NOTHING_SELECTED: &str = "Chọn một dòng để xem đường dẫn và command line.";
pub const PATH: &str = "Đường dẫn";
pub const COMMAND_LINE: &str = "Command line";
pub const READING: &str = "Đang đọc…";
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
pub const ELEVATE: &str = "Làm với quyền Administrator";
pub const RESTART_ELEVATED: &str = "Mở lại với quyền Administrator";
pub const DISMISS: &str = "Đóng thông báo";
pub const CANCEL: &str = "Hủy";

#[must_use]
pub fn verb(verb: Verb) -> &'static str {
    match verb {
        Verb::Close => "Kết thúc",
        Verb::End => FORCE,
        Verb::EndTree => "Dừng cả cây",
        Verb::Suspend => "Tạm dừng",
        Verb::Resume => "Chạy tiếp",
        Verb::Prioritise(_) => "Đổi mức ưu tiên",
        Verb::Locate => "Mở vị trí file",
    }
}

pub const PRIORITIES: &str = "Mức ưu tiên ▸";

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
pub fn question(verb_asked: Verb, name: &str, count: usize) -> (String, &'static str) {
    let question = format!("{} {name}, {}?", verb(verb_asked), processes(count));
    let cost = match verb_asked {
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
        State::Elevating => format!("{verb_name} {name}: đang chờ bạn trả lời Windows…"),
        State::Cancelled => "Đã hủy.".into(),
        State::NotElevated(error) => match error {
            ElevateError::Cancelled => "Đã hủy.".into(),
            ElevateError::Windows { call, code } => {
                format!("Không xin được quyền Administrator ({call}, mã 0x{code:08X}).")
            }
        },
        State::StillRefused => {
            format!("{verb_name} {name}: có quyền Administrator vẫn chưa xong với mọi tiến trình.")
        }
        State::Refused => {
            format!(
                "Không {} được chính app này hoặc nhân Windows.",
                verb_name.to_lowercase()
            )
        }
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
