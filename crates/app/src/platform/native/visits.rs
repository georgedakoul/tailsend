//! Remembers the folders that were opened with a link, and asks the site which of them still exist.

use super::{RUNTIME, change, data, now_ms, road, saved};
use tailsend_core::visits::{Found, Visits};
use tailsend_core::{Folder, Link};

fn update(action: impl FnOnce(&mut Visits)) {
    let mut data = data();
    let before = data.state.visits.clone();
    action(&mut data.state.visits);
    if data.state.visits != before {
        data.state.revision += 1;
        saved::write_visits(&data.state.visits);
    }
}

pub fn restore() {
    change(|data| data.state.visits = saved::read_visits());
}

pub fn opened(link: &Link, folder: &Folder) {
    // What a friend offers is listed already, for as long as they offer it.
    if !data().state.book.has_folder(&link.url()) {
        update(|visits| visits.opened(link, folder, now_ms()));
    }
}

pub fn cover(link: &Link, picture: &str) {
    update(|visits| visits.cover(link, picture));
}

pub fn forget_visit(link: &str) {
    update(|visits| visits.remove(link));
}

/// Takes the folders off the list whose sender stopped sharing or whose time is up.
pub fn check_visits() {
    update(|visits| visits.expire(now_ms()));
    let links = data().state.visits.links();
    for link in links {
        RUNTIME.spawn(async move {
            let found = match Link::parse(&link) {
                Some(Link::Code(code)) => road::find(&code).await,
                // A long link has no record.
                _ => Some(Found::Missing),
            };
            if let Some(found) = found {
                update(|visits| visits.found(&link, found, now_ms()));
            }
        });
    }
}
