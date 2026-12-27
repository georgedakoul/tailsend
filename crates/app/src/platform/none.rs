use super::Share;
use std::time::Duration;

pub const KEEP_OPEN: &str = "";

pub fn share() -> Share {
    Share::default()
}
pub fn revision() -> u64 {
    0
}
pub async fn sleep(_: Duration) {
    std::future::pending().await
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
pub fn pick() {}
pub fn remove(_: u64) {}
pub fn start() {}
pub fn stop() {}
pub fn copy(_: &str) {}
pub fn share_link(_: &str) {}
