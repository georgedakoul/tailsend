//! What differs between a phone and a browser: picking files, hosting them and sharing a link.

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
use tailsend_core::Entry;
use tailsend_core::bridge::Traffic;

#[derive(Clone, PartialEq)]
pub struct Picked {
    pub key: u64,
    pub entry: Entry,
    /// An image address the page can show.
    pub preview: Option<Arc<str>>,
}

#[derive(Clone, Default, PartialEq)]
#[cfg_attr(not(any(target_os = "android", target_arch = "wasm32")), allow(dead_code))]
pub enum Hosting {
    #[default]
    Closed,
    Opening,
    Open(String),
    Failed(String),
}

#[derive(Clone, Default, PartialEq)]
pub struct Share {
    /// Grows with every change, so that watching for one is cheap.
    pub revision: u64,
    pub files: Vec<Picked>,
    pub hosting: Hosting,
    pub traffic: Traffic,
}
