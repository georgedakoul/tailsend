//! Tells the person about folders that close soon: their own, and those of friends that they have
//! not saved yet.

use super::{Share, change, friends, now_ms, saved};
use crate::format;
use crate::platform::Notice;
use crate::words::{t, tf};
use std::collections::BTreeSet;
use std::time::Duration;
use tailsend_core::Link;
use tailsend_core::friends::{Book, Offer};

const HOUR: u64 = 3_600_000;
const LOOK_EVERY: Duration = Duration::from_secs(300);

#[derive(Debug, PartialEq)]
struct Reminder {
    /// Remembered, so that nobody hears of the same folder twice.
    key: String,
    kind: Notice,
    name: String,
    ends: u64,
}

/// A day before the end, or a quarter of the time for something that is only open for a day or two.
fn is_near(opened: u64, ends: u64, now: u64) -> bool {
    let ahead = (ends.saturating_sub(opened) / 4).clamp(HOUR, 24 * HOUR);
    now < ends && ends - now <= ahead
}

/// A folder that opened again is another one to be reminded of.
fn theirs(code: &str, offer: &Offer) -> String {
    format!("theirs-{code}-{}", opened(offer))
}

/// The number of a share is the moment it was made.
fn opened(offer: &Offer) -> u64 {
    offer.opened.unwrap_or(offer.id)
}

/// What is about to close.
fn near(shares: &[Share], book: &Book, now: u64) -> Vec<Reminder> {
    let mine = shares.iter().filter_map(|share| {
        let ends = share
            .ends
            .filter(|ends| is_near(share.opened, *ends, now))?;
        Some(Reminder {
            key: format!("mine-{}", share.opened),
            kind: Notice::MineEnds,
            name: share.name.clone(),
            ends,
        })
    });
    let offered = book.friends.iter().flat_map(|friend| {
        let open = friend.offers.iter().filter(|got| got.answer != Some(false));
        open.filter_map(move |got| {
            let ends = got.offer.ends;
            let ends = ends.filter(|ends| is_near(opened(&got.offer), *ends, now))?;
            Some(Reminder {
                key: theirs(&friend.code, &got.offer),
                kind: Notice::TheirsEnds,
                name: friend.person.name.clone(),
                ends,
            })
        })
    });
    mine.chain(offered).collect()
}

pub async fn watch() {
    loop {
        look();
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Shows what is due. Someone who has the app in front of them sees the time that is left.
pub fn look() {
    if friends::is_watched() {
        return;
    }
    let now = now_ms();
    let due = change(|data| {
        let state = &data.state;
        let mut due = near(&state.shares, &state.book, now);
        let known: BTreeSet<String> = due.iter().map(|due| due.key.clone()).collect();
        due.retain(|due| !data.told.contains(&due.key));
        // Forgets the folders that are gone, and keeps what was saved long before its end.
        let exists = |key: &String| {
            known.contains(key)
                || state.book.friends.iter().any(|friend| {
                    let mut offers = friend.offers.iter();
                    offers.any(|got| theirs(&friend.code, &got.offer) == *key)
                })
        };
        data.told.retain(exists);
        data.told.extend(due.iter().map(|due| due.key.clone()));
        saved::write_told(&data.told);
        due
    });
    for due in due {
        let left = format::time_left(due.ends, now);
        let name = [("name", due.name.as_str())];
        let (title, hint) = match due.kind {
            Notice::MineEnds => (
                tf("{name} closes soon", &name),
                t("People can save it until then."),
            ),
            _ => (
                tf("The folder from {name} closes soon", &name),
                t("Save what you want before then."),
            ),
        };
        super::notify(due.kind, &title, &format!("{left}. {hint}"), None, None);
    }
}

/// The person just heard of this folder. If it is about to close, that was the reminder too.
pub fn announced(code: &str, id: u64) {
    change(|data| {
        let friend = data.state.book.friend(code);
        let mut offers = friend.into_iter().flat_map(|friend| &friend.offers);
        let offer = offers.find(|got| got.offer.id == id).map(|got| &got.offer);
        let is_ending = |offer: &&Offer| {
            let ends = offer.ends;
            ends.is_some_and(|ends| is_near(opened(offer), ends, now_ms()))
        };
        if let Some(offer) = offer.filter(is_ending) {
            data.told.insert(theirs(code, offer));
            saved::write_told(&data.told);
        }
    });
}

/// Everything in this folder was saved, so nobody has to be reminded of it.
pub fn saved_all(link: &Link) {
    change(|data| {
        let same = |url: &str| Link::parse(url).as_ref() == Some(link);
        for friend in &data.state.book.friends {
            for got in friend.offers.iter().filter(|got| same(&got.offer.link)) {
                data.told.insert(theirs(&friend.code, &got.offer));
            }
        }
        saved::write_told(&data.told);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reminder_comes_a_day_before_or_a_quarter() {
        let day = 24 * HOUR;
        assert!(!is_near(0, 7 * day, 6 * day - 1));
        assert!(is_near(0, 7 * day, 6 * day));
        assert!(!is_near(0, day, 17 * HOUR));
        assert!(is_near(0, day, 18 * HOUR));
        assert!(!is_near(0, day, day), "it is over");
        // A friend's clock or a made-up number must not break anything.
        assert!(is_near(u64::MAX, day, day - HOUR));
        assert!(!is_near(0, u64::MAX, 0));
    }

    #[test]
    fn only_what_ends_and_was_not_declined_is_due() {
        let offers = [
            (1, None, Some(100 * HOUR)),
            (2, Some(false), Some(100 * HOUR)),
            (3, Some(true), None),
        ];
        let offers = offers.map(|(id, answer, ends)| {
            let offer = serde_json::json!({"id": id, "name": "", "count": 1, "size": 1, "ends": ends, "link": ""});
            serde_json::json!({"answer": answer, "offer": offer})
        });
        let book = serde_json::json!({
            "code": "", "owner": "", "identity": "", "me": {"name": ""}, "mine": {}, "removed": [],
            "friends": [{
                "code": "k7Fq2xP9mR", "person": {"name": "Ann"}, "bond": "Friends", "token": "",
                "known": [], "delivered": true, "offers": offers,
            }],
        });
        let book: Book = serde_json::from_value(book).unwrap();
        let due = near(&[], &book, 90 * HOUR);
        assert_eq!(due.len(), 1);
        assert_eq!(
            (due[0].key.as_str(), due[0].name.as_str()),
            ("theirs-k7Fq2xP9mR-1", "Ann")
        );
        assert!(near(&[], &book, HOUR).is_empty());
    }
}
