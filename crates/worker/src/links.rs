//! The records behind short links.

use crate::js;
use js_sys::Uint8Array;
use std::io::{Error, Result};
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

impl ShortLink {
    pub fn new() -> Self {
        Self::existing(Code::random(), owner_token())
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
