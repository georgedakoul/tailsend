//! Finds people nearby over Bluetooth, and is found by them.
//!
//! The signal is a service number of 16 bytes: six that say TailSend, and the ten letters of a code
//! made for the occasion. That is the one form that phones, Windows, Macs and Linux can all send. The
//! code leads to a name for as long as the person stays visible, and to nothing afterwards.

use super::friends::{self, meet};
use super::road::{publish, withdraw};
use super::{Notice, RUNTIME, change, data, notify, now_ms, saved, system};
use crate::words::{t, tf};
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tailsend_core::friends::Card;
use tailsend_core::{Code, Link, owner_token};

const MARK: [u8; 6] = *b"TSend1";
/// A code that stayed the same could be used to follow someone around.
/// shortcut: each code is a write to the site's storage, which has 1000 a day for free. With more
/// than about 30 people visible all day, move the records elsewhere before changing this.
const NEW_CODE_EVERY: Duration = Duration::from_secs(60 * 60);
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(5 * 60);
/// Anyone can make up people. More than this in a day is not a lucky evening.
const MOST_SUGGESTED: usize = 5;

/// Counts switches, so that an old search ends when a new one starts.
static TURN: AtomicU64 = AtomicU64::new(0);
static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static SUGGESTED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

pub const CAN_FIND_NEARBY: bool = true;

/// The switch on the Friends page. It stays as the person left it, also after a restart.
pub fn set_nearby(on: bool) {
    super::change_settings(|settings| settings.nearby = on);
    be_nearby(on);
}

pub(super) fn be_nearby(on: bool) {
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    change(|data| data.state.nearby = Default::default());
    forget_seen();
    system::stop_signal();
    if on {
        meet();
        RUNTIME.spawn(be_visible(turn));
    }
    system::shares_changed();
}

fn forget_seen() {
    if let Ok(mut seen) = SEEN.lock() {
        *seen = Some(HashSet::new());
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
            trouble(turn, Some(t("TailSend could not reach the internet.")));
            wait(turn, TRY_AGAIN_AFTER).await;
            continue;
        }
        let started = Instant::now();
        while is_current(turn) && started.elapsed() < NEW_CODE_EVERY {
            trouble(turn, None);
            match system::start_signal(service(&code)).await {
                Ok(()) => wait(turn, NEW_CODE_EVERY).await,
                Err(reason) => {
                    trouble(turn, Some(&reason));
                    wait(turn, TRY_AGAIN_AFTER).await;
                }
            }
        }
        withdraw(&code, &owner).await;
        if is_current(turn) {
            // Whoever is still here is heard again, and whoever left is not shown any longer.
            forget_seen();
            change(|data| data.state.nearby.found.clear());
        }
    }
}

async fn wait(turn: u64, time: Duration) {
    let started = Instant::now();
    while is_current(turn) && started.elapsed() < time {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Shown on the page.
fn trouble(turn: u64, reason: Option<&str>) {
    if is_current(turn) {
        change(|data| data.state.nearby.trouble = reason.map(str::to_owned));
    }
}

/// Trouble that shows only after the signal was asked for, or its end. `off` when trying again is no
/// use, because the person said no.
#[cfg(target_os = "android")]
pub(super) fn signal_trouble(reason: &str, off: bool) {
    if off {
        set_nearby(false);
    }
    let reason = Some(reason).filter(|reason| !reason.is_empty());
    trouble(TURN.load(Ordering::Relaxed), reason);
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
    if !new || !data().state.settings.nearby {
        return;
    }
    let turn = TURN.load(Ordering::Relaxed);
    RUNTIME.spawn(async move {
        let Some(card) = friends::card(&code).await else {
            // Their phone may have been asleep. They are asked again when they are heard again.
            tokio::time::sleep(Duration::from_secs(60)).await;
            if let Ok(mut seen) = SEEN.lock() {
                seen.get_or_insert_default().remove(code.as_str());
            }
            return;
        };
        let stranger = change(|data| {
            if card.code == data.state.book.code || !is_current(turn) {
                return false;
            }
            let found = &mut data.state.nearby.found;
            // The same person returns under a new code from time to time.
            found.retain(|other| other.code != card.code);
            found.push(card.clone());
            !data.state.book.knows(&card.code)
        });
        if stranger {
            suggest(&card);
        }
    });
}

/// Tells the person once about someone who could become a friend.
fn suggest(card: &Card) {
    let today = now_ms().saturating_sub(24 * 3_600_000);
    let mut recent = SUGGESTED
        .lock()
        .unwrap_or_else(|broken| broken.into_inner());
    recent.retain(|at| *at > today);
    let new = change(|data| data.suggested.insert(card.code.clone()));
    if !new || recent.len() >= MOST_SUGGESTED {
        return;
    }
    recent.push(now_ms());
    drop(recent);
    saved::write_suggested(&data().suggested);
    let title = tf("{name} is nearby", &[("name", &card.person.name)]);
    let hint = t("Do you know them? You can become friends in TailSend.");
    let link = Code::parse(&card.code).map(Link::Person);
    notify(Notice::Nearby, &title, hint, link.as_ref(), None);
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
