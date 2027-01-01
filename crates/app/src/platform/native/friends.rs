//! Talks with friends while the app runs.

use super::road::{self, Stream, publish};
use super::{Notice, RUNTIME, change, data, notify, reminders, saved, system};
use crate::words::{t, tf};
use std::collections::BTreeSet;
use std::io::{Error, Result};
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tailcat::PrivateKey;
use tailsend_core::friends::{self, Bond, Book, Change, Circle};
use tailsend_core::{Code, FRIENDS_PORT, Link, random};
use tokio::sync::Notify;

/// Friends tell each other of news at once, so this only catches what got lost.
const VISIT_EVERY: Duration = Duration::from_secs(600);
const PATIENCE: Duration = Duration::from_secs(45);
const RENEW_LINK: Duration = Duration::from_secs(12 * 3600);

static STARTED: AtomicBool = AtomicBool::new(false);
/// Whether the person can see the app. Nobody is visited for a screen that is off.
static VISIBLE: AtomicBool = AtomicBool::new(true);
/// Whether the person would notice something new in the window by themselves.
static WATCHED: AtomicBool = AtomicBool::new(true);
static WAKE: Notify = Notify::const_new();
static ADDRESS: Mutex<Option<String>> = Mutex::new(None);

struct Here;

impl Circle for Here {
    type Conn = Stream;

    async fn reach(&self, code: &str) -> Result<Stream> {
        let code = Code::parse(code).ok_or_else(|| Error::other("not a code"))?;
        road::dial(&Link::Person(code), FRIENDS_PORT).await
    }

    fn with<T>(&self, action: impl FnOnce(&mut Book) -> T) -> T {
        let mut data = data();
        let before = data.state.book.clone();
        let result = action(&mut data.state.book);
        let after = data.state.book.clone();
        if after != before {
            data.state.revision += 1;
            drop(data);
            saved::write_book(&after);
            announce(&before, &after);
            if before.has_friends() != after.has_friends() {
                system::met_friends();
            }
        }
        result
    }
}

/// Tells someone who is not looking at the app that a friend wants something.
fn announce(before: &Book, after: &Book) {
    if WATCHED.load(Ordering::Relaxed) {
        return;
    }
    let waiting = |book: &Book| {
        let mut all = BTreeSet::new();
        for friend in &book.friends {
            if friend.bond == Bond::Asking {
                all.insert((friend.code.clone(), 0, friend.person.name.clone()));
            }
            let open = friend.offers.iter().filter(|offer| offer.answer.is_none());
            all.extend(open.map(|o| (friend.code.clone(), o.offer.id, friend.person.name.clone())));
        }
        all
    };
    for (code, id, name) in waiting(after).difference(&waiting(before)) {
        reminders::announced(code, *id);
        let parts = [("name", name.as_str())];
        let (kind, title) = match id {
            0 => (
                Notice::Requests,
                tf("{name} wants to be your friend", &parts),
            ),
            _ => (
                Notice::Folders,
                tf("{name} wants to share files with you", &parts),
            ),
        };
        let friend = after.friend(code);
        let photo = friend.and_then(|friend| friend.person.photo.as_deref());
        let hint = t("Open TailSend to accept or decline.");
        notify(kind, &title, hint, None, photo);
    }
}

/// How long a friend's phone may take to answer before it is woken.
const ASLEEP_AFTER: Duration = Duration::from_secs(6);

/// Continues with the friends of an earlier run.
pub fn restore() {
    let book = saved::read_book();
    change(|data| {
        let open: BTreeSet<u64> = data.state.shares.iter().map(|share| share.id).collect();
        data.state.book = book;
        data.state.book.me = data.state.profile.person();
        data.state.book.mine.retain(|id, _| open.contains(id));
        let ended = data.state.shares.iter().filter(|share| !share.is_live());
        for share in ended {
            data.state.book.apply(Change::Pause(share.id));
        }
    });
}

/// Starts talking with friends if there may be any.
pub fn meet_known() {
    let used = !data().state.book.code.is_empty();
    if used {
        meet();
    }
}

/// Asks each friend once what is new, without being reachable for them. Returns early when `first`
/// news is enough.
#[cfg(target_os = "android")]
pub async fn look_for_news(first: bool) {
    let codes = data().state.book.to_visit();
    let before = super::SHOWN.load(Ordering::Relaxed);
    let mut visits = tokio::task::JoinSet::new();
    for code in codes {
        visits.spawn_on(
            async move {
                let _ = tokio::time::timeout(PATIENCE, friends::sync(&Here, &code, false)).await;
            },
            RUNTIME.handle(),
        );
    }
    while visits.join_next().await.is_some() {
        if first && super::SHOWN.load(Ordering::Relaxed) != before {
            // The others go on by themselves for as long as the process may run.
            return visits.detach_all();
        }
    }
}

/// Starts talking with friends, and gives the person a code the first time.
pub fn meet() {
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    Here.with(|book| {
        book.open();
        if book.identity.is_empty() {
            let keys = [PrivateKey::new().0, random()].concat();
            book.identity = keys.iter().map(|byte| format!("{byte:02x}")).collect();
        }
    });
    system::met_friends();
    RUNTIME.spawn(run());
}

/// The native app met its friends when it started.
pub fn meet_again() {}

pub fn set_watched(watched: bool) {
    WATCHED.store(watched, Ordering::Relaxed);
}

pub fn is_watched() -> bool {
    WATCHED.load(Ordering::Relaxed)
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_visible(visible: bool) {
    set_watched(visible);
    let before = VISIBLE.swap(visible, Ordering::Relaxed);
    if visible {
        meet_known();
        super::check_visits();
    }
    if visible && !before {
        WAKE.notify_one();
    }
}

pub fn change_book(change: Change) {
    // From here on there is someone who may send something, so the question makes sense.
    if matches!(change, Change::Ask(_) | Change::Accept(_)) {
        system::ask_to_notify();
    }
    let offers = matches!(
        change,
        Change::Offer(_) | Change::Invite { invited: true, .. }
    );
    let parted = matches!(change, Change::Remove(_));
    let codes = Here.with(|book| book.apply(change));
    visit(codes, true, offers);
    if parted {
        // Someone who is no longer a friend must not go on waking this phone.
        system::change_wake();
    }
}

/// Tells the invited friends about a share that now has a link.
pub fn offer(id: u64) {
    let offer = {
        let data = data();
        let share = data.state.shares.iter().find(|share| share.id == id);
        share.and_then(super::Share::offer)
    };
    if let Some(offer) = offer {
        change_book(Change::Offer(offer));
    }
}

/// Asks who is behind a code. The answer appears in the state.
pub fn look(code: String) {
    meet();
    change(|data| data.state.looked = None);
    RUNTIME.spawn(async move {
        let card = ask(&code).await;
        change(|data| data.state.looked = Some((code, card)));
    });
}

pub async fn card(code: &Code) -> Option<friends::Card> {
    ask(code.as_str()).await
}

async fn ask(code: &str) -> Option<friends::Card> {
    let looking = friends::look(&Here, code);
    tokio::time::timeout(PATIENCE, looking).await.ok()?.ok()
}

/// My own address, once I can be reached.
pub fn address() -> Option<String> {
    ADDRESS.lock().ok()?.clone()
}

fn visit(codes: Vec<String>, news: bool, wake: bool) {
    for code in codes {
        RUNTIME.spawn(async move {
            let mut visiting = pin!(keep_visiting(&code, news));
            if wake {
                if tokio::time::timeout(ASLEEP_AFTER, &mut visiting)
                    .await
                    .is_ok()
                {
                    return;
                }
                wake_phone(&code).await;
            }
            visiting.await;
        });
    }
}

async fn keep_visiting(code: &str, news: bool) {
    for pause in friends::RETRIES {
        let visit = friends::sync(&Here, code, news);
        if matches!(tokio::time::timeout(PATIENCE, visit).await, Ok(Ok(()))) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(pause.into())).await;
    }
}

/// Has a friend's phone start TailSend, which then asks this device what is new.
async fn wake_phone(code: &str) {
    let wake = data()
        .state
        .book
        .friend(code)
        .and_then(|friend| friend.wake.clone());
    if let Some(wake) = wake {
        road::knock(wake).await;
    }
}

async fn run() {
    let (key, preshared_key) = keys(&data().state.book.identity);
    let server = loop {
        let welcome = async |stream| {
            let welcome = friends::welcome(&Here, stream);
            if let Ok(Ok(news)) = tokio::time::timeout(PATIENCE, welcome).await {
                visit(news, false, false);
            }
        };
        match road::listen(key, preshared_key, FRIENDS_PORT, welcome).await {
            Ok(server) => break server,
            Err(_) => tokio::time::sleep(Duration::from_secs(15)).await,
        }
    };
    let address = server.tailcat_addr();
    if let Ok(mut mine) = ADDRESS.lock() {
        *mine = Some(address.clone());
    }
    let mut renewed: Option<Instant> = None;
    loop {
        if renewed.is_none_or(|at| at.elapsed() > RENEW_LINK) {
            let (code, owner) = {
                let book = &data().state.book;
                (Code::parse(&book.code), book.owner.clone())
            };
            if let Some(code) = code
                && publish(&code, &owner, &address).await
            {
                renewed = Some(Instant::now());
            }
        }
        if VISIBLE.load(Ordering::Relaxed) {
            let codes = data().state.book.to_visit();
            // "I am back" is news, and makes them visit too.
            visit(codes, true, false);
        }
        let _ = tokio::time::timeout(VISIT_EVERY, WAKE.notified()).await;
    }
}

fn keys(identity: &str) -> ([u8; 32], [u8; 32]) {
    let byte = |n: usize| {
        let hex = identity.get(2 * n..2 * n + 2)?;
        u8::from_str_radix(hex, 16).ok()
    };
    // A damaged file gives a new identity, which friends then do not find.
    let half = |start| std::array::from_fn(|n| byte(start + n).unwrap_or_else(|| random::<1>()[0]));
    (half(0), half(32))
}
