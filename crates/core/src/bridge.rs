//! Messages between the page and its networking worker. Objects that JSON cannot carry (files,
//! folder handles, blobs) travel beside the message, in the order the variant documents.

use crate::Entry;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToWorker {
    /// Beside it: one `File` per entry.
    Host(Vec<Entry>),
    StopHosting,
    Open(String),
    Thumb(usize),
    /// Fetch a whole picture to look at.
    View(usize),
    /// Beside it: the destination folder handle, if the browser has one.
    Save(Vec<usize>),
    CancelSave,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromWorker {
    Hosting(String),
    HostFailed(String),
    Traffic(Traffic),
    Files(Vec<Entry>),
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Traffic {
    pub guests: usize,
    pub sent: u64,
}
