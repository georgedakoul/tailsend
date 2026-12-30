//! Hosting on a phone or a PC. A share outlives the process that made it: the app may be closed at
//! any time, and the share picks up again, with the same link, from what `saved` wrote down.

mod friends;
mod guest;
mod host;
mod nearby;
mod reminders;
mod road;
mod saved;

#[cfg(target_os = "android")]
#[path = "android.rs"]
mod system;
#[cfg(not(target_os = "android"))]
#[path = "desktop.rs"]
mod system;

pub use friends::{change_book, look, meet, meet_again};
pub use guest::*;
pub use nearby::*;
pub use system::*;

use super::{
    Draft, Hosting, Notice, PICTURE, Picked, Picture, Profile, Settings, Share, Slot, State,
};
use base64::Engine;
use host::{Counters, Offered};
use saved::Saved;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use system::{folder, keep_running, release, reopen, shares_changed};
use tailcat::Server;
use tailsend_core::bridge::Traffic;
use tailsend_core::friends::Change;
use tailsend_core::{Entry, Link};
use tokio::runtime::Runtime;

static DATA: LazyLock<Mutex<Data>> = LazyLock::new(Mutex::default);
static RUNTIME: LazyLock<Runtime> =
    LazyLock::new(|| Runtime::new().expect("threads are available"));

/// Presses of back that the interface has not seen yet.
static BACK: AtomicU32 = AtomicU32::new(0);
/// How many pages back leads through.
static DEPTH: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Data {
    state: State,
    /// In step with the files of the draft.
    drafted: Vec<Offered>,
    /// What serves each share.
    live: HashMap<u64, Live>,
    next_key: u64,
    opened: Option<Link>,
    /// The folders nobody has to be reminded of again.
    told: BTreeSet<String>,
}

struct Live {
    saved: Arc<Saved>,
    files: Arc<Vec<Offered>>,
    counters: Arc<Counters>,
    server: Option<Arc<Server>>,
    /// Counts openings, so that one overtaken by a retry or a stop throws its result away.
    turn: u64,
}

fn data() -> MutexGuard<'static, Data> {
    DATA.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn change<T>(update: impl FnOnce(&mut Data) -> T) -> T {
    let mut data = data();
    let result = update(&mut data);
    data.state.revision += 1;
    result
}

pub fn state() -> State {
    data().state.clone()
}

pub fn revision() -> u64 {
    let mut data = data();
    let Data { state, live, .. } = &mut *data;
    let mut changed = false;
    for share in &mut state.shares {
        let traffic = live
            .get(&share.id)
            .map_or(Traffic::default(), |live| live.counters.read());
        changed |= traffic != share.traffic;
        share.traffic = traffic;
    }
    state.revision += u64::from(changed);
    state.revision
}

pub fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as u64)
}

pub async fn sleep(time: Duration) {
    tokio::time::sleep(time).await
}

pub fn introduced() -> bool {
    folder().is_some_and(|folder| folder.join("introduced").exists())
}

pub fn set_introduced() {
    if let Some(folder) = folder() {
        // Losing this only shows the introduction once more.
        let _ = std::fs::write(folder.join("introduced"), "");
    }
}

pub fn went_forward() {
    DEPTH.fetch_add(1, Ordering::Relaxed);
}

pub fn go_back() {
    BACK.fetch_add(1, Ordering::Relaxed);
}

/// Whether back was pressed since the last question.
pub fn take_back() -> bool {
    let one_less = |n: u32| n.checked_sub(1);
    let pressed = BACK
        .try_update(Ordering::Relaxed, Ordering::Relaxed, one_less)
        .is_ok();
    if pressed {
        let _ = DEPTH.try_update(Ordering::Relaxed, Ordering::Relaxed, one_less);
    }
    pressed
}

pub fn clear_picture(slot: Slot) {
    set_picture(slot, None);
}

fn set_picture(slot: Slot, picture: Option<Picture>) {
    let profile = change(|data| {
        data.state.set_picture(slot, picture);
        data.state.profile.clone()
    });
    if slot == Slot::Photo {
        profile_changed(&profile);
    }
}

pub fn set_name(name: &str) {
    let profile = change(|data| {
        data.state.profile.name = name.to_owned();
        data.state.profile.clone()
    });
    profile_changed(&profile);
}

fn profile_changed(profile: &Profile) {
    saved::write_profile(profile);
    change_book(Change::Me(profile.person()));
}

pub fn change_settings(update: impl FnOnce(&mut Settings)) {
    let settings = change(|data| {
        update(&mut data.state.settings);
        data.state.settings.clone()
    });
    saved::write_settings(&settings);
    speak(&settings);
    system::settings_changed();
}

/// The process may never have a window, and still has something to say.
fn speak(settings: &Settings) {
    crate::words::speak(settings.language.as_deref(), &languages());
}

pub fn set_page_language(code: &str) {
    dioxus::prelude::document::eval(&format!("document.documentElement.lang = '{code}'"));
}

/// Shows a notification, unless the person does not want this kind.
fn notify(kind: Notice, title: &str, hint: &str) {
    if !data().state.settings.quiet.contains(&kind) {
        system::show_notice(kind, title, hint);
    }
}

pub fn edit_draft(update: impl FnOnce(&mut Draft)) {
    change(|data| update(&mut data.state.draft));
}

pub fn remove(key: u64) {
    change(|data| {
        let files = &mut data.state.draft.files;
        if let Some(n) = files.iter().position(|file| file.key == key) {
            files.remove(n);
            data.drafted.remove(n);
        }
    });
}

/// Opens the draft as a share and returns its id.
pub fn start() -> u64 {
    let id = now_ms();
    let share = change(|data| {
        let draft = std::mem::take(&mut data.state.draft);
        let invited = draft.friends.clone();
        let share = draft.into_share(id);
        let files = std::mem::take(&mut data.drafted);
        let folder = share.folder(&data.state.profile);
        let saved = Saved::new(id, folder, &files);
        saved.write(&files);
        data.state.shares.insert(0, share);
        data.live.insert(id, Live::new(saved, files));
        (id, invited)
    });
    let (share, invited) = share;
    for code in invited {
        change_book(Change::Invite {
            id,
            code,
            invited: true,
        });
    }
    // Before the link exists, because Android only allows it while the app is in front.
    keep_running();
    host::open(share, false);
    id
}

pub fn retry(id: u64) {
    host::open(id, false);
}

pub fn stop(id: u64) {
    let (live, unused) = change(|data| {
        data.state.shares.retain(|share| share.id != id);
        let live = data.live.remove(&id);
        let used = data.live.values().flat_map(|live| live.files.iter());
        let used: HashSet<&str> = used
            .chain(&data.drafted)
            .map(|file| file.uri.as_str())
            .collect();
        let files = live.iter().flat_map(|live| live.files.iter());
        let unused: Vec<String> = files
            .filter(|file| !used.contains(file.uri.as_str()))
            .map(|file| file.uri.clone())
            .collect();
        (live, unused)
    });
    saved::forget(id);
    change_book(Change::Close(id));
    unused.iter().for_each(|uri| release(uri));
    shares_changed();
    if let Some(live) = live {
        RUNTIME.spawn(async move {
            if let Some(server) = live.server {
                server.close().await;
            }
            host::remove_link(&live.saved).await;
        });
    }
}

impl Live {
    fn new(saved: Saved, files: Vec<Offered>) -> Self {
        Self {
            saved: Arc::new(saved),
            files: Arc::new(files),
            counters: Arc::default(),
            server: None,
            turn: 0,
        }
    }
}

/// Brings back what an earlier run of the app knew. Its shares open again only if `serve` says so.
fn restore(serve: bool) {
    let settings = saved::read_settings();
    speak(&settings);
    let profile = saved::read_profile().unwrap_or_else(|| {
        let profile = Profile::invent();
        saved::write_profile(&profile);
        profile
    });
    let mut all = saved::read_all();
    all.retain(|saved| {
        let over = saved.folder.ends.is_some_and(|ends| ends <= now_ms());
        if over {
            saved::forget(saved.id);
        }
        !over
    });
    all.sort_by_key(|saved| std::cmp::Reverse(saved.id));
    change(|data| {
        data.state.profile = profile;
        data.state.settings = settings;
        data.told = saved::read_told();
        // Listed at once, so that the service knows it has work, and served once the files open.
        data.state.shares = all.iter().map(Saved::share).collect();
    });
    friends::restore();
    if system::MEETS_AT_ONCE || !all.is_empty() {
        friends::meet_known();
    }
    RUNTIME.spawn(reminders::watch());
    if all.is_empty() || !serve {
        return;
    }
    RUNTIME.spawn_blocking(move || {
        // When the window came first, the service still has to start.
        keep_running();
        for mut saved in all {
            let id = saved.id;
            let files = saved.reopen_files();
            let share = saved.share();
            change(|data| {
                // It may have been stopped in the meantime.
                if let Some(shown) = data.state.shares.iter_mut().find(|share| share.id == id) {
                    *shown = share;
                    data.live.insert(id, Live::new(saved, files));
                }
            });
            host::open(id, true);
        }
    });
}

fn picture_of(jpeg: &[u8]) -> Picture {
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    format!("{PICTURE}{data}").into()
}

/// Adds a chosen file to the draft.
fn add(offered: Offered, name: String, size: u64, mime: String) {
    let preview = offered.thumb.as_deref().map(picture_of);
    change(|data| {
        data.next_key += 1;
        data.state.draft.files.push(Picked {
            key: data.next_key,
            entry: Entry { name, size, mime },
            preview,
        });
        data.drafted.push(offered);
        data.state.draft.number_repeats();
    });
}

/// The link of the web address that opened the app, once.
pub fn take_opened() -> Option<Link> {
    data().opened.take()
}

/// Called when something outside opens the app with a link.
fn open_link(url: &str) {
    if let Some(link) = Link::parse(url) {
        change(|data| data.opened = Some(link));
    }
}
