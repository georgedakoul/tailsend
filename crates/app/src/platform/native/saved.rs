//! What survives the process: one folder per share, and the profile. The keys of the shares are in
//! it, so it lies where only this app, or on a PC only this user, can read it.

use super::{
    Hosting, Offered, PICTURE, Picked, Profile, Settings, Share, folder, now_ms, picture_of, reopen,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use tailcat::PrivateKey;
use tailsend_core::bridge::Traffic;
use tailsend_core::friends::Book;
use tailsend_core::visits::Visits;
use tailsend_core::{Code, Folder, owner_token, random};

#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    pub id: u64,
    pub folder: Folder,
    /// In step with the files of the folder.
    uris: Vec<String>,
    /// The Tailcat identity. Keeping it keeps the link.
    pub key: [u8; 32],
    pub preshared_key: [u8; 32],
    pub code: String,
    pub owner: String,
    /// When it was opened again. Missing until then.
    #[serde(default)]
    pub opened: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct SavedProfile {
    name: String,
    photo: Option<String>,
}

impl Saved {
    pub fn new(id: u64, folder: Folder, files: &[Offered]) -> Self {
        Self {
            id,
            folder,
            uris: files.iter().map(|file| file.uri.clone()).collect(),
            key: PrivateKey::new().0,
            preshared_key: random(),
            code: Code::random().as_str().to_owned(),
            owner: owner_token(),
            opened: None,
        }
    }

    pub fn write(&self, files: &[Offered]) {
        let write = || {
            let home = home(self.id)?;
            std::fs::create_dir_all(&home)?;
            for (n, file) in files.iter().enumerate() {
                if let Some(thumb) = &file.thumb {
                    std::fs::write(home.join(format!("{n}.jpg")), thumb)?;
                }
            }
            write_whole(home.join("share.json"), &serde_json::to_vec(self)?)
        };
        // The share still runs, it only will not come back after a restart.
        if let Err(error) = write() {
            eprintln!("saving a share: {error}");
        }
    }

    pub fn is_over(&self) -> bool {
        self.folder.ends.is_some_and(|ends| ends <= now_ms())
    }

    /// Opens the files again, and leaves out the ones that were deleted meanwhile.
    pub fn reopen_files(&mut self) -> Vec<Offered> {
        let entries = std::mem::take(&mut self.folder.files);
        let uris = std::mem::take(&mut self.uris);
        let mut files = Vec::new();
        for (n, (entry, uri)) in entries.into_iter().zip(uris).enumerate() {
            let Some(file) = reopen(&uri) else { continue };
            // An edited file would break off every download at the old size.
            if file.metadata().map(|file| file.len()).ok() != Some(entry.size) {
                continue;
            }
            let thumb = home(self.id).and_then(|home| std::fs::read(home.join(format!("{n}.jpg"))));
            self.folder.files.push(entry);
            self.uris.push(uri.clone());
            files.push(Offered {
                uri,
                file,
                thumb: thumb.ok(),
            });
        }
        files
    }

    pub fn share(&self) -> Share {
        let files = self.folder.files.iter().enumerate();
        Share {
            id: self.id,
            name: self.folder.name.clone(),
            cover: self.folder.cover.as_ref().map(as_picture),
            ends: self.folder.ends,
            opened: self.opened.unwrap_or(self.id),
            files: files
                .map(|(n, entry)| Picked {
                    key: n as u64,
                    entry: entry.clone(),
                    preview: None,
                })
                .collect(),
            hosting: if self.is_over() {
                Hosting::Ended
            } else {
                Hosting::Opening
            },
            traffic: Traffic::default(),
        }
    }

    /// The share as [`Self::share`] shows it, with the pictures of its files.
    pub fn share_with_previews(&self, files: &[Offered]) -> Share {
        let mut share = self.share();
        for (shown, file) in share.files.iter_mut().zip(files) {
            shown.preview = file.thumb.as_deref().map(picture_of);
        }
        share
    }
}

fn as_picture(base64: &String) -> super::Picture {
    format!("{PICTURE}{base64}").into()
}

fn shares() -> std::io::Result<PathBuf> {
    let folder = folder().ok_or(std::io::ErrorKind::NotFound)?;
    Ok(folder.join("shares"))
}

fn home(id: u64) -> std::io::Result<PathBuf> {
    Ok(shares()?.join(id.to_string()))
}

/// A crash in the middle leaves the old file or the new one, never half of one.
fn write_whole(path: PathBuf, data: &[u8]) -> std::io::Result<()> {
    let unfinished = path.with_extension("tmp");
    std::fs::write(&unfinished, data)?;
    std::fs::rename(unfinished, path)
}

pub fn read_all() -> Vec<Saved> {
    let Ok(homes) = shares().and_then(std::fs::read_dir) else {
        return Vec::new();
    };
    let read = |home: std::fs::DirEntry| {
        let json = std::fs::read(home.path().join("share.json")).ok()?;
        serde_json::from_slice(&json).ok()
    };
    homes.flatten().filter_map(read).collect()
}

pub fn forget(id: u64) {
    if let Ok(home) = home(id) {
        let _ = std::fs::remove_dir_all(home);
    }
}

pub fn read_book() -> Book {
    let read = || {
        let json = std::fs::read(folder()?.join("friends.json")).ok()?;
        serde_json::from_slice(&json).ok()
    };
    read().unwrap_or_default()
}

pub fn write_book(book: &Book) {
    let Some(folder) = folder() else { return };
    let json = serde_json::to_vec(&book.for_storage()).expect("a book always serializes");
    if let Err(error) = write_whole(folder.join("friends.json"), &json) {
        eprintln!("saving friends: {error}");
    }
}

pub fn read_profile() -> Option<Profile> {
    let json = std::fs::read(folder()?.join("profile.json")).ok()?;
    let saved: SavedProfile = serde_json::from_slice(&json).ok()?;
    Some(Profile {
        name: saved.name,
        photo: saved.photo.map(Into::into),
    })
}

pub fn write_profile(profile: &Profile) {
    let Some(folder) = folder() else { return };
    let saved = SavedProfile {
        name: profile.name.clone(),
        photo: profile.photo.as_deref().map(str::to_owned),
    };
    let json = serde_json::to_vec(&saved).expect("text always serializes");
    if let Err(error) = write_whole(folder.join("profile.json"), &json) {
        eprintln!("saving the profile: {error}");
    }
}

fn read<T: DeserializeOwned + Default>(name: &str) -> T {
    let read = || serde_json::from_slice(&std::fs::read(folder()?.join(name)).ok()?).ok();
    read().unwrap_or_default()
}

fn write(name: &str, what: &impl Serialize) {
    let Some(folder) = folder() else { return };
    let json = serde_json::to_vec(what).expect("plain data always serializes");
    if let Err(error) = write_whole(folder.join(name), &json) {
        eprintln!("saving {name}: {error}");
    }
}

pub fn read_settings() -> Settings {
    read("settings.json")
}

pub fn write_settings(settings: &Settings) {
    write("settings.json", settings);
}

pub fn read_visits() -> Visits {
    read("visits.json")
}

pub fn write_visits(visits: &Visits) {
    write("visits.json", visits);
}

pub fn read_told() -> BTreeSet<String> {
    read("told.json")
}

pub fn write_told(told: &BTreeSet<String>) {
    write("told.json", told);
}

pub fn read_suggested() -> BTreeSet<String> {
    read("suggested.json")
}

pub fn write_suggested(suggested: &BTreeSet<String>) {
    write("suggested.json", suggested);
}
