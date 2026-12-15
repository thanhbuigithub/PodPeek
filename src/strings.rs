//! UI text. To add a language: add a constant here, a variant to `Language` in `settings.rs`, and a segment
//! to the language row in `ui/card.rs`.

pub struct Strings {
    pub not_paired: &'static str,
    pub disconnected: &'static str,
    pub connecting: &'static str,
    pub connected: &'static str,
    pub disconnecting: &'static str,

    pub button_pair: &'static str,
    pub button_connect: &'static str,
    pub button_connecting: &'static str,
    pub button_disconnect: &'static str,
    pub button_disconnecting: &'static str,

    pub hint_pair: &'static str,
    pub hint_open_case: &'static str,
    /// Shown with the age of the battery values when the headset has been quiet for a while.
    pub hint_last_seen: fn(Age) -> String,

    pub notice_no_endpoint: &'static str,
    pub notice_no_response: &'static str,

    pub battery_left: &'static str,
    pub battery_right: &'static str,
    pub battery_case: &'static str,
    pub battery_single: &'static str,

    pub tip_options: &'static str,
    pub tip_close: &'static str,
    pub tip_back: &'static str,

    pub options_title: &'static str,
    pub options_popup: &'static str,
    pub options_auto_connect: &'static str,
    pub options_auto_switch: &'static str,
    pub options_pause: &'static str,
    pub options_startup: &'static str,
    pub options_language: &'static str,
    pub options_paired_header: &'static str,
    pub options_no_paired: &'static str,
    pub options_bluetooth: &'static str,
    pub options_folder: &'static str,
    pub options_quit: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Age {
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

impl Age {
    pub fn from_seconds(seconds: u64) -> Age {
        match seconds / 60 {
            minutes @ 0..60 => Age::Minutes(minutes),
            minutes @ 60..1440 => Age::Hours(minutes / 60),
            minutes => Age::Days(minutes / 1440),
        }
    }
}

pub static ENGLISH: Strings = Strings {
    not_paired: "Not paired with this PC",
    disconnected: "Not connected",
    connecting: "Connecting…",
    connected: "Connected",
    disconnecting: "Disconnecting…",

    button_pair: "Pair",
    button_connect: "Connect",
    button_connecting: "Connecting…",
    button_disconnect: "Disconnect",
    button_disconnecting: "Disconnecting…",

    hint_pair:
        "Put your AirPods in pairing mode (case light flashing white), then click Pair to open Bluetooth settings.",
    hint_open_case: "Open the case near your PC to see the battery.",
    hint_last_seen: |age| {
        let (n, unit) = match age {
            Age::Minutes(n) => (n, "min"),
            Age::Hours(n) => (n, "h"),
            Age::Days(1) => (1, "day"),
            Age::Days(n) => (n, "days"),
        };
        format!("Battery from {n} {unit} ago. Open the case near your PC to update.")
    },

    notice_no_endpoint: "Couldn't find the headset's audio device. Try Bluetooth settings.",
    notice_no_response: "The headset didn't respond. Open the case near your PC and try again.",

    battery_left: "Left",
    battery_right: "Right",
    battery_case: "Case",
    battery_single: "Battery",

    tip_options: "Options",
    tip_close: "Close",
    tip_back: "Back",

    options_title: "Options",
    options_popup: "Show card when the case opens",
    options_auto_connect: "Connect when the case opens",
    options_auto_switch: "Switch audio to the headset",
    options_pause: "Pause on earbud removal (beta)",
    options_startup: "Start with Windows",
    options_language: "Language",
    options_paired_header: "PAIRED HEADSETS",
    options_no_paired: "No headsets paired yet",
    options_bluetooth: "Open Bluetooth settings",
    options_folder: "Open settings folder",
    options_quit: "Quit PodPeek",
};

pub static VIETNAMESE: Strings = Strings {
    not_paired: "Chưa ghép với máy này",
    disconnected: "Chưa kết nối",
    connecting: "Đang kết nối…",
    connected: "Đã kết nối",
    disconnecting: "Đang ngắt kết nối…",

    button_pair: "Ghép đôi",
    button_connect: "Kết nối",
    button_connecting: "Đang kết nối…",
    button_disconnect: "Ngắt kết nối",
    button_disconnecting: "Đang ngắt…",

    hint_pair: "Đưa AirPods vào chế độ ghép đôi (đèn hộp nháy trắng), rồi bấm Ghép đôi để mở Cài đặt Bluetooth.",
    hint_open_case: "Mở nắp hộp gần máy để xem pin.",
    hint_last_seen: |age| {
        let (n, unit) = match age {
            Age::Minutes(n) => (n, "phút"),
            Age::Hours(n) => (n, "giờ"),
            Age::Days(n) => (n, "ngày"),
        };
        format!("Pin ghi nhận {n} {unit} trước. Mở nắp hộp gần máy để cập nhật.")
    },

    notice_no_endpoint: "Không tìm thấy thiết bị âm thanh của tai nghe. Thử mở Cài đặt Bluetooth.",
    notice_no_response: "Tai nghe chưa phản hồi. Mở nắp hộp, để gần máy rồi thử lại.",

    battery_left: "Trái",
    battery_right: "Phải",
    battery_case: "Hộp sạc",
    battery_single: "Pin",

    tip_options: "Tuỳ chọn",
    tip_close: "Đóng",
    tip_back: "Quay lại",

    options_title: "Tuỳ chọn",
    options_popup: "Hiện bảng khi mở nắp hộp",
    options_auto_connect: "Mở nắp là tự kết nối",
    options_auto_switch: "Tự chuyển âm thanh sang tai nghe",
    options_pause: "Tháo tai thì dừng nhạc (thử nghiệm)",
    options_startup: "Khởi động cùng Windows",
    options_language: "Ngôn ngữ",
    options_paired_header: "TAI NGHE ĐÃ GHÉP",
    options_no_paired: "Chưa có tai nghe nào được ghép",
    options_bluetooth: "Mở Cài đặt Bluetooth",
    options_folder: "Mở thư mục cấu hình",
    options_quit: "Thoát PodPeek",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_is_rounded_down_to_the_largest_unit() {
        let text = |seconds| (ENGLISH.hint_last_seen)(Age::from_seconds(seconds));
        assert!(text(59 * 60).starts_with("Battery from 59 min ago."));
        assert!(text(3 * 3600 + 1800).starts_with("Battery from 3 h ago."));
        assert!(text(24 * 3600).starts_with("Battery from 1 day ago."));
        assert!((VIETNAMESE.hint_last_seen)(Age::from_seconds(3 * 86_400)).starts_with("Pin ghi nhận 3 ngày trước."));
    }
}
