//! What differs between a browser and an installed app: picking files, hosting and remembering.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;
#[cfg(target_arch = "wasm32")]
pub use web::*;

use crate::words::t;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;
use tailsend_core::bridge::Traffic;
use tailsend_core::friends::{Book, Card, Offer};
use tailsend_core::visits::Visits;
use tailsend_core::{Entry, Folder, Person, random, unique_names};

/// A small JPEG as a `data:` address, which both a page and another device can show.
pub type Picture = Arc<str>;
const PICTURE: &str = "data:image/jpeg;base64,";
const DAY_MS: u64 = 86_400_000;

#[derive(Clone, PartialEq)]
pub struct Picked {
    pub key: u64,
    pub entry: Entry,
    /// An image address the page can show.
    pub preview: Option<Arc<str>>,
}

/// A share that is still being put together.
#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    pub name: String,
    pub cover: Option<Picture>,
    /// How long it stays open. `None` is until it is stopped.
    pub days: Option<u64>,
    pub files: Vec<Picked>,
    /// The friends to tell, by code.
    pub friends: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub enum Hosting {
    Opening,
    Open(String),
    Failed(String),
    /// Its time was up. It can be opened again.
    Ended,
}

#[derive(Clone, PartialEq)]
pub struct Share {
    pub id: u64,
    pub name: String,
    pub cover: Option<Picture>,
    pub ends: Option<u64>,
    /// When it was opened, or opened again.
    pub opened: u64,
    pub files: Vec<Picked>,
    pub hosting: Hosting,
    pub traffic: Traffic,
}

#[derive(Clone, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub photo: Option<Picture>,
}

#[derive(Clone, Default, PartialEq)]
pub struct State {
    /// Grows with every change, so that watching for one is cheap.
    pub revision: u64,
    pub draft: Draft,
    /// Newest first.
    pub shares: Vec<Share>,
    pub profile: Profile,
    pub book: Book,
    /// Folders opened with a link.
    pub visits: Visits,
    /// Another tab of the browser already talks with friends.
    pub book_busy: bool,
    /// The answer to the last question who is behind a code.
    pub looked: Option<(String, Option<Card>)>,
    pub nearby: Nearby,
    pub settings: Settings,
}

/// What the person chose for themselves.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The code of a language. `None` follows the system.
    pub language: Option<String>,
    /// What not to notify about.
    pub quiet: BTreeSet<Notice>,
    /// Whether people nearby may find this person, until it is switched off.
    pub nearby: bool,
}

/// The kinds of notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Notice {
    Requests,
    Folders,
    MineEnds,
    TheirsEnds,
    Nearby,
}

/// Finding people over Bluetooth.
#[derive(Clone, Default, PartialEq)]
pub struct Nearby {
    pub found: Vec<Card>,
    /// Why it does not work.
    pub trouble: Option<String>,
}

/// What an opened folder does, for the page that shows it.
#[derive(Debug)]
pub enum Heard {
    Folder(Folder),
    Unreachable,
    /// A preview, as an address the page can show.
    Thumb(usize, String),
    Picture(usize, String),
    Progress {
        id: usize,
        bytes: u64,
    },
    Saved(usize),
    SaveFailed {
        id: usize,
        reason: String,
    },
    SaveEnded,
}

/// Which picture is being picked.
#[derive(Clone, Copy, PartialEq)]
pub enum Slot {
    Cover,
    Photo,
}

impl State {
    fn set_picture(&mut self, slot: Slot, picture: Option<Picture>) {
        match slot {
            Slot::Cover => self.draft.cover = picture,
            Slot::Photo => self.profile.photo = picture,
        }
    }
}

impl Draft {
    /// The name as typed, or one that says what is inside.
    fn title(&self) -> String {
        let typed = tailsend_core::display_name(&self.name);
        if !typed.is_empty() {
            return typed;
        }
        let all = |kind| self.files.iter().all(|f| f.entry.mime.starts_with(kind));
        match () {
            () if all("image/") => t("Photos"),
            () if all("video/") => t("Videos"),
            () => t("Files"),
        }
        .into()
    }

    /// Names repeat when files come from different places, and a folder cannot hold both.
    fn number_repeats(&mut self) {
        let names = unique_names(self.files.iter().map(|file| file.entry.name.clone()));
        for (file, name) in self.files.iter_mut().zip(names) {
            file.entry.name = name;
        }
    }

    fn into_share(self, now: u64) -> Share {
        Share {
            id: now,
            name: self.title(),
            cover: self.cover,
            ends: end_of(self.days, now),
            opened: now,
            files: self.files,
            hosting: Hosting::Opening,
            traffic: Traffic::default(),
        }
    }
}

fn end_of(days: Option<u64>, now: u64) -> Option<u64> {
    days.map(|days| now + days * DAY_MS)
}

impl Share {
    /// What a recipient is told about it.
    fn folder(&self, profile: &Profile) -> Folder {
        Folder {
            files: self.files.iter().map(|file| file.entry.clone()).collect(),
            name: self.name.clone(),
            cover: base64(&self.cover),
            sender: Some(profile.person()),
            ends: self.ends,
        }
    }

    /// What a friend is told about it, once it has a link.
    fn offer(&self) -> Option<Offer> {
        let Hosting::Open(link) = &self.hosting else {
            return None;
        };
        let first = self.files.iter().find_map(|file| file.preview.clone());
        Some(Offer {
            id: self.id,
            name: self.name.clone(),
            cover: base64(&self.cover).or_else(|| base64(&first)),
            count: self.files.len(),
            size: self.size(),
            ends: self.ends,
            opened: Some(self.opened),
            link: link.clone(),
        })
    }

    pub fn is_live(&self) -> bool {
        self.hosting != Hosting::Ended
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.entry.size).sum()
    }
}

fn base64(picture: &Option<Picture>) -> Option<String> {
    let picture = picture.as_ref()?.strip_prefix(PICTURE)?;
    Some(picture.to_owned())
}

impl Profile {
    fn person(&self) -> Person {
        Person {
            name: self.name.clone(),
            photo: base64(&self.photo),
        }
    }

    /// A made-up name, because a real one would be shown to people before its owner chose to.
    fn invent() -> Self {
        const FIRST: [&str; 12] = [
            "Amber", "Blue", "Calm", "Coral", "Golden", "Green", "Ivory", "Olive", "Quiet",
            "Silver", "Sunny", "Swift",
        ];
        const SECOND: [&str; 12] = [
            "Bear", "Crane", "Deer", "Dolphin", "Falcon", "Fox", "Heron", "Lynx", "Otter", "Owl",
            "Seal", "Swan",
        ];
        let [first, second] = random::<2>();
        let first = FIRST[first as usize % FIRST.len()];
        Self {
            name: format!("{first} {}", SECOND[second as usize % SECOND.len()]),
            photo: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str, mimes: &[&str]) -> Draft {
        let files = mimes.iter().map(|mime| Picked {
            key: 0,
            entry: Entry {
                name: "a.jpg".into(),
                size: 5,
                mime: (*mime).into(),
            },
            preview: None,
        });
        Draft {
            name: name.into(),
            files: files.collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_draft_becomes_a_share() {
        let mut draft = draft(" Wedding ", &["image/png", "image/png"]);
        draft.days = Some(3);
        draft.cover = Some(format!("{PICTURE}AAAA").into());
        draft.number_repeats();
        let share = draft.into_share(1000);
        assert_eq!((share.name.as_str(), share.size()), ("Wedding", 10));
        assert_eq!(share.ends, Some(1000 + 3 * DAY_MS));
        let folder = share.folder(&Profile {
            name: "Ann".into(),
            photo: None,
        });
        assert_eq!(folder.files[1].name, "a (2).jpg");
        assert_eq!(folder.cover.as_deref(), Some("AAAA"));
        assert_eq!(folder.sender.unwrap().name, "Ann");
    }

    #[test]
    fn a_share_without_a_name_says_what_is_inside() {
        assert_eq!(draft("", &["image/png"]).title(), "Photos");
        assert_eq!(draft(" \n", &["video/mp4"]).title(), "Videos");
        assert_eq!(draft("", &["video/mp4", "image/png"]).title(), "Files");
        assert!(!Profile::invent().name.is_empty());
    }
}
