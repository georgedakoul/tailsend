//! Finds people nearby over Bluetooth, and is found by them.
//!
//! The signal is a service number of 16 bytes: six that say TailSend, and the ten letters of a code
//! made for the occasion. That is the one form that phones, Windows, Macs and Linux can all send. The
//! code leads to a name for as long as the person stays visible, and to nothing afterwards.

use super::friends::{self, meet};
use super::road::{publish, withdraw};
use super::{RUNTIME, change, data, system};
use crate::words::t;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tailsend_core::{Code, owner_token};

const MARK: [u8; 6] = *b"TSend1";
/// A code that stayed the same could be used to follow someone around.
const NEW_CODE_EVERY: Duration = Duration::from_secs(15 * 60);

/// Counts switches, so that an old search ends when a new one starts.
static TURN: AtomicU64 = AtomicU64::new(0);
static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub const CAN_FIND_NEARBY: bool = true;

pub fn set_nearby(on: bool) {
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    change(|data| {
        data.state.nearby = Default::default();
        data.state.nearby.on = on;
    });
    if let Ok(mut seen) = SEEN.lock() {
        *seen = Some(HashSet::new());
    }
    system::stop_signal();
    if on {
        meet();
        RUNTIME.spawn(be_visible(turn));
    }
}

fn is_current(turn: u64) -> bool {
    TURN.load(Ordering::Relaxed) == turn
}

async fn be_visible(turn: u64) {
    while is_current(turn) {
        let Some(address) = friends::address() else {
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        };
        let (code, owner) = (Code::random(), owner_token());
        if !publish(&code, &owner, &address).await {
            return trouble(turn, t("TailSend could not reach the internet."));
        }
        if is_current(turn)
            && let Err(reason) = system::start_signal(service(&code)).await
        {
            trouble(turn, &reason);
        }
        let until = tokio::time::Instant::now() + NEW_CODE_EVERY;
        while is_current(turn) && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        withdraw(&code, &owner).await;
    }
}

/// Shown on the page, which then offers to try again.
fn trouble(turn: u64, reason: &str) {
    if is_current(turn) {
        change(|data| {
            data.state.nearby.on = false;
            data.state.nearby.trouble = Some(reason.to_owned());
        });
    }
}

/// Trouble that shows only after the signal was asked for.
#[cfg(target_os = "android")]
pub(super) fn signal_trouble(reason: &str) {
    trouble(TURN.fetch_add(1, Ordering::Relaxed) + 1, reason);
}

fn service(code: &Code) -> [u8; 16] {
    let mut service = [0; 16];
    service[..6].copy_from_slice(&MARK);
    service[6..].copy_from_slice(code.as_str().as_bytes());
    service
}

fn code_in(service: [u8; 16]) -> Option<Code> {
    let letters = service.strip_prefix(&MARK)?;
    Code::parse(std::str::from_utf8(letters).ok()?)
}

/// Called for every service number that Bluetooth picks up, again and again.
pub(super) fn noticed(service: [u8; 16]) {
    let Some(code) = code_in(service) else { return };
    let new = SEEN.lock().is_ok_and(|mut seen| {
        let seen = seen.get_or_insert_default();
        // Someone could send thousands of made-up numbers.
        seen.len() < 100 && seen.insert(code.as_str().to_owned())
    });
    if !new || !data().state.nearby.on {
        return;
    }
    let turn = TURN.load(Ordering::Relaxed);
    RUNTIME.spawn(async move {
        let card = friends::card(&code).await;
        change(|data| {
            let known = card.filter(|card| card.code != data.state.book.code);
            let found = &mut data.state.nearby.found;
            if let Some(card) = known
                && is_current(turn)
            {
                // The same person returns under a new code from time to time.
                found.retain(|other| other.code != card.code);
                found.push(card);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_travels_in_a_service_number() {
        let code = Code::random();
        assert_eq!(code_in(service(&code)), Some(code));
        assert_eq!(code_in([0; 16]), None);
        assert_eq!(code_in(*b"TSend1not a code"), None);
    }
}
