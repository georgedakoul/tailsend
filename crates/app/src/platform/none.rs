use super::{Draft, Slot, State};
use std::time::Duration;

pub const KEEP_OPEN: &str = "";

pub fn state() -> State {
    State::default()
}
pub fn revision() -> u64 {
    0
}
pub async fn sleep(_: Duration) {
    std::future::pending().await
}
pub fn now_ms() -> u64 {
    0
}
pub fn introduced() -> bool {
    true
}
pub fn set_introduced() {}
pub fn can_install() -> bool {
    false
}
pub fn can_share() -> bool {
    false
}
pub fn went_forward() {}
pub fn go_back() {}
pub fn take_back() -> bool {
    false
}
pub fn pick() {}
pub fn pick_picture(_: Slot) {}
pub fn clear_picture(_: Slot) {}
pub fn edit_draft(_: impl FnOnce(&mut Draft)) {}
pub fn remove(_: u64) {}
pub fn set_name(_: &str) {}
pub fn start() -> u64 {
    0
}
pub fn retry(_: u64) {}
pub fn stop(_: u64) {}
pub fn copy(_: &str) {}
pub fn share_link(_: &str) {}
pub fn open_page(_: &str) {}
