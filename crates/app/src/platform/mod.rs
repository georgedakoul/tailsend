//! What differs between a phone and a browser: picking files, hosting them and remembering.
#![cfg_attr(
    not(any(target_os = "android", target_arch = "wasm32")),
    allow(dead_code)
)]

#[cfg(target_os = "android")]
mod android;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_os = "android")]
pub use android::*;
#[cfg(target_arch = "wasm32")]
pub use web::*;

// Lets `cargo test` and editors build the interface on a PC, where it has nothing to run on.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
mod none;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub use none::*;

use std::sync::Arc;
use tailsend_core::bridge::Traffic;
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
}

#[derive(Clone, PartialEq)]
pub enum Hosting {
    Opening,
    Open(String),
    Failed(String),
}

#[derive(Clone, PartialEq)]
pub struct Share {
    pub id: u64,
    pub name: String,
    pub cover: Option<Picture>,
    pub ends: Option<u64>,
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
            () if all("image/") => "Photos",
            () if all("video/") => "Videos",
            () => "Files",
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
            ends: self.days.map(|days| now + days * DAY_MS),
            files: self.files,
            hosting: Hosting::Opening,
            traffic: Traffic::default(),
        }
    }
}

impl Share {
    /// What a recipient is told about it.
    fn folder(&self, profile: &Profile) -> Folder {
        let base64 = |picture: &Option<Picture>| {
            let picture = picture.as_ref()?.strip_prefix(PICTURE)?;
            Some(picture.to_owned())
        };
        Folder {
            files: self.files.iter().map(|file| file.entry.clone()).collect(),
            name: self.name.clone(),
            cover: base64(&self.cover),
            sender: Some(Person {
                name: profile.name.clone(),
                photo: base64(&profile.photo),
            }),
            ends: self.ends,
        }
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.entry.size).sum()
    }
}

impl Profile {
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
