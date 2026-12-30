//! The browser objects the worker uses: Tailcat's JavaScript interface and file system handles.

use gloo_timers::future::TimeoutFuture;
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use std::io::{Error, Result};
use tailsend_core::Conn;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

pub const RELAY_MAP: &str = "https://tailcat.dev/derpmap.json";

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_name = tailcatListen)]
    pub async fn tailcat_listen(options: &Object) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = tailcatDial)]
    async fn tailcat_dial(options: &Object) -> std::result::Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = claimFriends)]
    pub async fn claim_friends() -> JsValue;

    pub type RawConn;
    #[wasm_bindgen(method, catch)]
    async fn read(this: &RawConn) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn write(this: &RawConn, data: Uint8Array) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method)]
    fn close(this: &RawConn);
    #[wasm_bindgen(method, getter)]
    pub fn port(this: &RawConn) -> u16;

    pub type Directory;
    #[wasm_bindgen(method, catch, js_name = getDirectoryHandle)]
    pub async fn directory(
        this: &Directory,
        name: &str,
        options: &Object,
    ) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = getFileHandle)]
    pub async fn file(
        this: &Directory,
        name: &str,
        options: &Object,
    ) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = removeEntry)]
    pub async fn remove(
        this: &Directory,
        name: &str,
        options: &Object,
    ) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub fn keys(this: &Directory) -> std::result::Result<js_sys::AsyncIterator, JsValue>;

    pub type FileHandle;
    #[wasm_bindgen(method, catch, js_name = createWritable)]
    pub async fn writable(this: &FileHandle) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = createSyncAccessHandle)]
    pub async fn sync_access(this: &FileHandle) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = getFile)]
    pub async fn get_file(this: &FileHandle) -> std::result::Result<JsValue, JsValue>;

    /// A file in a folder the user picked.
    pub type Writable;
    #[wasm_bindgen(method, catch, js_name = write)]
    pub async fn write(this: &Writable, data: Uint8Array) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch, js_name = close)]
    pub async fn close(this: &Writable) -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub async fn abort(this: &Writable) -> std::result::Result<JsValue, JsValue>;

    /// A file in the browser's private storage.
    pub type SyncAccess;
    #[wasm_bindgen(method, catch, js_name = write)]
    pub fn write(this: &SyncAccess, data: &[u8]) -> std::result::Result<f64, JsValue>;
    #[wasm_bindgen(method, js_name = close)]
    pub fn close(this: &SyncAccess);
}

pub fn options<const N: usize>(pairs: [(&str, JsValue); N]) -> Object {
    let object = Object::new();
    for (name, value) in pairs {
        let _ = Reflect::set(&object, &name.into(), &value);
    }
    object
}

pub fn error(value: JsValue) -> Error {
    let text = value
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| {
            Reflect::get(&value, &"message".into())
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| format!("{value:?}"));
    Error::other(text)
}

/// One Tailcat stream. Dropping it closes the stream.
pub struct TailcatConn(pub RawConn);

impl TailcatConn {
    pub async fn dial(address: &str, port: u16) -> Result<Self> {
        let options = options([
            ("addr", address.into()),
            ("derpMapURL", RELAY_MAP.into()),
            ("port", port.into()),
        ]);
        // Upstream waits a full minute for a host that is gone, which is too long to stare at.
        let dial = std::pin::pin!(tailcat_dial(&options));
        match futures_util::future::select(dial, TimeoutFuture::new(20_000)).await {
            futures_util::future::Either::Left((conn, _)) => {
                Ok(Self(conn.map_err(error)?.unchecked_into()))
            }
            _ => Err(Error::other("the share did not answer")),
        }
    }
}

impl Conn for TailcatConn {
    async fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let data = self.0.read().await.map_err(error)?;
        Ok(data.dyn_ref::<Uint8Array>().map(Uint8Array::to_vec))
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.0.write(Uint8Array::from(data)).await.map_err(error)?;
        Ok(())
    }
}

impl Drop for TailcatConn {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Calls `object.name()` and waits for the promise it returns.
pub async fn call(object: &JsValue, name: &str) -> Result<JsValue> {
    let method: Function = Reflect::get(object, &name.into())
        .and_then(|method| method.dyn_into())
        .map_err(|_| Error::other(format!("this browser has no {name}")))?;
    let promise: Promise = method.call0(object).map_err(error)?.unchecked_into();
    JsFuture::from(promise).await.map_err(error)
}

/// Sends a text to the site.
pub async fn post(path: &str, text: &str) -> Result<()> {
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_body(&text.into());
    let sending = crate::scope().fetch_with_str_and_init(path, &init);
    JsFuture::from(sending).await.map_err(error)?;
    Ok(())
}

pub async fn fetch(url: &str) -> Result<JsValue> {
    let response: web_sys::Response = JsFuture::from(crate::scope().fetch_with_str(url))
        .await
        .map_err(error)?
        .unchecked_into();
    if response.ok() {
        Ok(response.into())
    } else {
        Err(Error::other(format!("{url}: HTTP {}", response.status())))
    }
}
