//! Folders that someone opened with a link or a QR code. Their app lists them until the sender stops
//! sharing, the time is up, or the person takes them off.

use crate::friends::Offer;
use crate::names::{display_name, picture_url};
use crate::{Folder, Link};
use serde::{Deserialize, Serialize};

const MOST: usize = 30;
/// A record also goes missing while its sender's computer is off for two days, so that alone does not
/// end a folder at once. The site knows for as long that a share was stopped.
const GIVEN_UP_AFTER: u64 = 30 * 86_400_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub offer: Offer,
    /// The name of the sender.
    pub from: String,
    /// When its link last worked.
    seen: u64,
}

/// Newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Visits(Vec<Visit>);

/// What the site says about a link.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Found {
    Open,
    Stopped,
    Missing,
}

impl Found {
    /// Any other status is trouble on the way and says nothing about the share.
    pub fn of_status(status: u16) -> Option<Self> {
        match status {
            200 => Some(Self::Open),
            410 => Some(Self::Stopped),
            404 => Some(Self::Missing),
            _ => None,
        }
    }
}

impl Visits {
    pub fn iter(&self) -> impl Iterator<Item = &Visit> {
        self.0.iter()
    }

    pub fn links(&self) -> Vec<String> {
        self.iter().map(|visit| visit.offer.link.clone()).collect()
    }

    fn find(&mut self, link: &str) -> Option<&mut Visit> {
        self.0.iter_mut().find(|visit| visit.offer.link == link)
    }

    /// Takes in a folder that was just opened.
    pub fn opened(&mut self, link: &Link, folder: &Folder, now: u64) {
        let link = link.url();
        let cover = folder.cover.clone().filter(|cover| is_small(cover));
        let known = self.find(&link);
        let visit = Visit {
            offer: Offer {
                id: known.as_ref().map_or(now, |known| known.offer.id),
                name: display_name(&folder.name),
                cover: cover.or_else(|| known.as_ref()?.offer.cover.clone()),
                count: folder.files.len(),
                size: folder.files.iter().map(|file| file.size).sum(),
                ends: folder.ends,
                opened: None,
                link,
            },
            from: folder
                .sender
                .as_ref()
                .map(|sender| display_name(&sender.name))
                .unwrap_or_default(),
            seen: now,
        };
        match known {
            Some(known) => *known = visit,
            None => self.0.insert(0, visit),
        }
        self.0.truncate(MOST);
    }

    pub fn lacks_cover(&self, link: &Link) -> bool {
        let link = link.url();
        self.iter()
            .any(|visit| visit.offer.link == link && visit.offer.cover.is_none())
    }

    /// Gives a folder without a picture that of a file in it.
    pub fn cover(&mut self, link: &Link, picture: &str) {
        if let Some(visit) = self.find(&link.url())
            && visit.offer.cover.is_none()
            && is_small(picture)
        {
            visit.offer.cover = Some(picture.to_owned());
        }
    }

    pub fn found(&mut self, link: &str, found: Found, now: u64) {
        match found {
            Found::Open => {
                if let Some(visit) = self.find(link) {
                    visit.seen = now;
                }
            }
            Found::Stopped => self.remove(link),
            Found::Missing => self
                .0
                .retain(|visit| visit.offer.link != link || visit.seen + GIVEN_UP_AFTER > now),
        }
    }

    pub fn remove(&mut self, link: &str) {
        self.0.retain(|visit| visit.offer.link != link);
    }

    /// Drops the folders whose time is up.
    pub fn expire(&mut self, now: u64) {
        self.0
            .retain(|visit| visit.offer.ends.is_none_or(|ends| ends > now));
    }
}

/// A browser has 5 MB for everything TailSend remembers.
fn is_small(picture: &str) -> bool {
    picture.len() < 200_000 && picture_url(picture).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Code, Entry, Person};

    fn folder(ends: Option<u64>) -> Folder {
        Folder {
            files: vec![Entry {
                name: "a.jpg".into(),
                size: 5,
                mime: "image/jpeg".into(),
            }],
            name: "Naxos".into(),
            sender: Some(Person {
                name: "Ann\u{202e}".into(),
                photo: None,
            }),
            ends,
            ..Default::default()
        }
    }

    #[test]
    fn a_folder_is_listed_once_and_keeps_its_picture() {
        let (mut visits, link) = (Visits::default(), Link::Code(Code::random()));
        visits.opened(&link, &folder(None), 1);
        assert!(visits.lacks_cover(&link));
        visits.cover(&link, "\" onerror=");
        assert!(visits.lacks_cover(&link));
        visits.cover(&link, "AAAA");
        visits.cover(&link, "BBBB");
        visits.opened(&link, &folder(Some(9)), 2);
        let all: Vec<_> = visits.iter().collect();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].from.as_str(), all[0].offer.size), ("Ann", 5));
        assert_eq!(all[0].offer.cover.as_deref(), Some("AAAA"));
        assert_eq!((all[0].offer.id, all[0].offer.ends), (1, Some(9)));
    }

    #[test]
    fn it_stays_until_it_is_stopped_over_or_taken_off() {
        let links: Vec<_> = (0..4).map(|_| Link::Code(Code::random())).collect();
        let mut visits = Visits::default();
        for link in &links {
            visits.opened(link, &folder(None), 0);
        }
        visits.opened(&links[3], &folder(Some(100)), 0);
        // The sender's computer was off for some days, and then came back.
        visits.found(&links[0].url(), Found::Missing, GIVEN_UP_AFTER - 1);
        visits.found(&links[0].url(), Found::Open, GIVEN_UP_AFTER - 1);
        visits.found(&links[0].url(), Found::Missing, GIVEN_UP_AFTER + 1);
        visits.found(&links[1].url(), Found::Missing, GIVEN_UP_AFTER);
        visits.found(&links[2].url(), Found::Stopped, 1);
        visits.expire(99);
        assert_eq!(visits.links(), [links[3].url(), links[0].url()]);
        visits.expire(100);
        visits.remove(&links[0].url());
        assert_eq!(visits, Visits::default());
    }
}
