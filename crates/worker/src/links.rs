//! The records behind short links.

use crate::{js, post};
use js_sys::Uint8Array;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Error, Result};
use tailsend_core::bridge::FromWorker;
use tailsend_core::visits::Found;
use tailsend_core::{Code, Link, Locker, owner_token};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestInit, Response};

/// A code whose record this page owns.
pub struct ShortLink {
    code: Code,
    locker: Locker,
    owner: String,
}

thread_local! {
    /// The links of this page's shares, by the number of the share.
    static LINKS: RefCell<HashMap<u64, (Code, String)>> = RefCell::default();
    /// Where the site keeps the shares that were asked about. Finding out is slow on purpose.
    static PATHS: RefCell<HashMap<String, String>> = RefCell::default();
}

/// The share is gone, and will not open again.
pub fn forget(id: u64) {
    LINKS.with_borrow_mut(|links| links.remove(&id));
}

/// Tells the page whether a share still exists, unless the site cannot be asked.
pub async fn check(link: String) {
    let found = match Link::parse(&link) {
        Some(Link::Code(code)) => {
            let path = PATHS.with_borrow_mut(|paths| {
                let path = paths.entry(link.clone());
                path.or_insert_with(|| code.locker().path()).clone()
            });
            let answer = JsFuture::from(crate::scope().fetch_with_str(&path)).await;
            answer.ok().and_then(|answer| {
                let answer: Response = answer.unchecked_into();
                Found::of_status(answer.status())
            })
        }
        // A long link has no record.
        _ => Some(Found::Missing),
    };
    if let Some(found) = found {
        post(&FromWorker::Checked { link, found }, None);
    }
}

impl ShortLink {
    /// The link of a share, the same one whenever it opens again.
    pub fn of_share(id: u64) -> Self {
        let (code, owner) = LINKS.with_borrow_mut(|links| {
            let link = links.entry(id);
            link.or_insert_with(|| (Code::random(), owner_token()))
                .clone()
        });
        Self::existing(code, owner)
    }

    pub fn existing(code: Code, owner: String) -> Self {
        Self {
            locker: code.locker(),
            owner,
            code,
        }
    }

    pub fn link(&self) -> Link {
        Link::Code(self.code.clone())
    }

    /// Stores the address, or renews it before the server forgets it.
    pub async fn publish(&self, address: &str) -> Result<()> {
        let record = self.locker.seal(address);
        self.send("PUT", Some(&record)).await
    }

    pub async fn remove(&self) -> Result<()> {
        self.send("DELETE", None).await
    }

    async fn send(&self, method: &str, body: Option<&[u8]>) -> Result<()> {
        let init = RequestInit::new();
        init.set_method(method);
        if let Some(body) = body {
            init.set_body(&Uint8Array::from(body));
        }
        let request =
            Request::new_with_str_and_init(&self.locker.path(), &init).map_err(js::error)?;
        let headers = request.headers();
        headers.set("X-Owner", &self.owner).map_err(js::error)?;
        let response = JsFuture::from(crate::scope().fetch_with_request(&request)).await;
        let response: Response = response.map_err(js::error)?.unchecked_into();
        match response.ok() {
            true => Ok(()),
            false => Err(Error::other(format!("HTTP {}", response.status()))),
        }
    }
}

/// Finds a share. Asked again for every connection, because the sender may have moved to another
/// relay since the last one.
pub enum Finder {
    Address(String),
    Code(Locker),
}

impl Finder {
    pub fn new(link: &Link) -> Self {
        match link {
            Link::Address(address) => Self::Address(address.clone()),
            Link::Code(code) | Link::Person(code) => Self::Code(code.locker()),
        }
    }

    pub async fn address(&self) -> Result<String> {
        let locker = match self {
            Self::Address(address) => return Ok(address.clone()),
            Self::Code(locker) => locker,
        };
        let record = js::call(&js::fetch(&locker.path()).await?, "arrayBuffer").await?;
        locker
            .open(&Uint8Array::new(&record).to_vec())
            .ok_or_else(|| Error::other("the link is damaged"))
    }
}
