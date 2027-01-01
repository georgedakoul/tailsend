//! The TailSend wire protocol, shared by the Android host, the browser host and the recipient.
//!
//! One connection carries a sequence of exchanges. A request is a length-prefixed JSON [`Request`].
//! The answer is a length-prefixed JSON [`Reply`], followed by raw bytes when it is `Data`.
#![allow(async_fn_in_trait)]

pub mod bridge;
mod fetch;
pub mod friends;
mod kept;
mod link;
mod names;
pub mod visits;
mod wire;

pub use fetch::{Road, Sink, Unfinished, fetch};
pub use kept::Kept;
pub use link::{APP_SCHEME, Code, Link, Locker, SITE, WAKE_PATH, owner_token, random};
pub use names::{display_name, numbered, picture_url, safe_name, unique_names};
pub use wire::{Client, Conn, Entry, Folder, Person, Reply, Request, Source, serve};

/// The Tailcat port a share listens on.
pub const PORT: u16 = 1;
/// The Tailcat port on which a person hears from friends.
pub const FRIENDS_PORT: u16 = 2;
