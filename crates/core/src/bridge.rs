//! Messages between the page and its networking worker. Objects that JSON cannot carry (files,
//! folder handles, blobs) travel beside the message, in the order the variant documents.

use crate::Folder;
use crate::friends::{Book, Card, Change};
use crate::visits::Found;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToWorker {
    /// Beside it: one `File` per entry.
    Host {
        id: u64,
        folder: Folder,
    },
    StopHosting(u64),
    /// The link of a share.
    Open(String),
    Thumb(usize),
    /// Fetch a whole picture to look at.
    View(usize),
    /// Beside it: the destination folder handle, if the browser has one.
    Save(Vec<usize>),
    CancelSave,
    /// The recipient closed the folder.
    Leave,
    /// Starts talking with friends.
    Meet(Book),
    Change(Change),
    /// Asks who is behind a code.
    Look(String),
    /// Asks whether a share still exists, by its link.
    Check(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromWorker {
    Hosting {
        id: u64,
        link: String,
    },
    HostFailed {
        id: u64,
        reason: String,
    },
    /// The time of the share is up.
    HostEnded(u64),
    Traffic {
        id: u64,
        traffic: Traffic,
    },
    Files(Folder),
    /// The share could not be reached.
    Unreachable,
    /// Beside it: a `Blob`, or nothing when there is no preview.
    Thumb(usize),
    /// Beside it: a `Blob`, or nothing when it could not be fetched.
    View(usize),
    Progress {
        id: usize,
        bytes: u64,
    },
    /// Beside it: the `File`, unless it went straight into the chosen folder.
    Saved(usize),
    SaveFailed {
        id: usize,
        reason: String,
    },
    /// No more files of the last `Save` will follow.
    SaveEnded,
    /// The book after every change, to store and show.
    Book(Book),
    /// Another tab already talks with friends, and two with one identity would confuse them.
    BookBusy,
    Looked {
        code: String,
        card: Option<Card>,
    },
    Checked {
        link: String,
        found: Found,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Traffic {
    pub guests: usize,
    pub sent: u64,
}
