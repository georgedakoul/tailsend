use crate::js::{self, RawConn, TailcatConn};
use crate::links::ShortLink;
use crate::post;
use futures_util::future::select_ok;
use gloo_timers::future::TimeoutFuture;
use js_sys::{Function, Reflect, Uint8Array};
use std::cell::{Cell, RefCell};
use std::io::{Error, Result};
use std::rc::Rc;
use tailsend_core::bridge::{FromWorker, Traffic};
use tailsend_core::{Folder, Link, PORT, Source, serve};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, File, ImageBitmap, OffscreenCanvas, OffscreenCanvasRenderingContext2d};

const THUMB_SIDE: f64 = 480.0;

pub const RENEW_LINK_MS: f64 = 12.0 * 3_600_000.0;

struct Share {
    id: u64,
    folder: Folder,
    files: Vec<File>,
    traffic: Cell<Traffic>,
    stopped: Cell<bool>,
    listener: RefCell<Option<JsValue>>,
}

/// An open share. Dropping it closes the share.
pub struct Host(Rc<Share>);

impl Host {
    pub fn start(id: u64, folder: Folder, files: Vec<JsValue>) -> Self {
        let share = Rc::new(Share {
            id,
            folder,
            files: files.into_iter().map(JsCast::unchecked_into).collect(),
            traffic: Cell::default(),
            stopped: Cell::new(false),
            listener: RefCell::default(),
        });
        spawn_local(run(share.clone()));
        Self(share)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.0.stopped.set(true);
        close_share(&self.0);
    }
}

async fn run(share: Rc<Share>) {
    let id = share.id;
    let address = match open(&share).await {
        Ok(address) => address,
        Err(error) => {
            let reason = error.to_string();
            return post(&FromWorker::HostFailed { id, reason }, None);
        }
    };
    let short = ShortLink::of_share(id);
    // The long link carries the address itself, so sharing works even without the site's storage.
    let short = short.publish(&address).await.ok().map(|()| short);
    if !share.stopped.get() {
        let link = short.as_ref().map(ShortLink::link);
        let link = link.unwrap_or(Link::Address(address.clone())).url();
        post(&FromWorker::Hosting { id, link }, None);
        watch(&share, &address, short.as_ref()).await;
    }
    close_share(&share);
    if let Some(short) = short {
        // Left alone, the record expires by itself.
        let _ = short.remove().await;
    }
}

fn close_share(share: &Share) {
    if let Some(listener) = share.listener.take() {
        close(&listener);
    }
}

pub fn close(listener: &JsValue) {
    if let Ok(close) = Reflect::get(listener, &"close".into())
        && let Some(close) = close.dyn_ref::<Function>()
    {
        let _ = close.call0(listener);
    }
}

async fn open(share: &Rc<Share>) -> Result<String> {
    let guests = share.clone();
    let (listener, address, _) = listen("", move |port, conn| {
        if port != PORT {
            return;
        }
        let visit = Visit {
            share: guests.clone(),
            listed: Cell::new(false),
        };
        spawn_local(async move {
            // An error here only means this guest left.
            let _ = serve(conn, &visit).await;
        });
    })
    .await?;
    share.listener.replace(Some(listener));
    Ok(address)
}

/// Opens a Tailcat address, a new one unless `identity` brings its key. Returns the listener, the
/// address and the key.
pub async fn listen(
    identity: &str,
    on_connection: impl Fn(u16, TailcatConn) + 'static,
) -> Result<(JsValue, String, String)> {
    // A known key stays at the relay it began with, so it needs the whole map.
    let map = match identity {
        "" => nearest_relay().await?,
        _ => js::RELAY_MAP.to_owned(),
    };
    let on_connection = Closure::<dyn Fn(RawConn)>::new(move |conn: RawConn| {
        on_connection(conn.port(), TailcatConn(conn));
    });
    let listener = js::tailcat_listen(&js::options([
        ("derpMapURL", map.into()),
        ("privateKey", identity.into()),
        ("onConnection", on_connection.into_js_value()),
    ]))
    .await
    .map_err(js::error)?;
    let text = |name: &str| {
        let value = Reflect::get(&listener, &name.into()).ok();
        let value = value.and_then(|value| value.as_string());
        value.ok_or_else(|| Error::other(format!("no {name}")))
    };
    let (address, key) = (text("addr")?, text("privateKeyJSON")?);
    Ok((listener, address, key))
}

/// Upstream takes the first relay of the map it is given, so it is given only the fastest one.
async fn nearest_relay() -> Result<String> {
    let map = js::fetch(js::RELAY_MAP).await?;
    let map = js::call(&map, "text")
        .await?
        .as_string()
        .unwrap_or_default();
    let map: serde_json::Value = serde_json::from_str(&map)?;
    let regions = map["Regions"].as_object().into_iter().flatten();
    let races = regions.filter_map(|(id, region)| {
        let host = region["Nodes"][0]["HostName"].as_str()?;
        let probe = format!("https://{host}/derp/latency-check");
        let only = serde_json::json!({ "Regions": { id: region } }).to_string();
        Some(Box::pin(
            async move { js::fetch(&probe).await.map(|_| only) },
        ))
    });
    let races: Vec<_> = races.collect();
    if races.is_empty() {
        return Err(Error::other("no relays are available"));
    }
    let (only, _) = select_ok(races).await?;
    let blob = Blob::new_with_str_sequence(&js_sys::Array::of1(&only.into())).map_err(js::error)?;
    web_sys::Url::create_object_url_with_blob(&blob).map_err(js::error)
}

/// Reports traffic and keeps the link alive until the share is stopped or its time is up.
async fn watch(share: &Share, address: &str, short: Option<&ShortLink>) {
    let id = share.id;
    let mut last = Traffic::default();
    let mut renewed = js_sys::Date::now();
    while !share.stopped.get() {
        let now = js_sys::Date::now();
        if share.folder.ends.is_some_and(|ends| now >= ends as f64) {
            return post(&FromWorker::HostEnded(id), None);
        }
        let traffic = share.traffic.get();
        if traffic != last {
            post(&FromWorker::Traffic { id, traffic }, None);
            last = traffic;
        }
        if let Some(short) = short
            && now - renewed > RENEW_LINK_MS
        {
            // A failure is tried again after a minute, long before the record expires.
            let done = short.publish(address).await.is_ok();
            renewed = if done { now } else { renewed + 60_000.0 };
        }
        TimeoutFuture::new(500).await;
    }
}

/// One connection. A guest counts from the moment they list the files, because their downloads
/// use a second connection that never lists.
struct Visit {
    share: Rc<Share>,
    listed: Cell<bool>,
}

impl Visit {
    fn update(&self, change: impl FnOnce(&mut Traffic)) {
        let mut traffic = self.share.traffic.get();
        change(&mut traffic);
        self.share.traffic.set(traffic);
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        if self.listed.get() {
            self.update(|traffic| traffic.guests -= 1);
        }
    }
}

impl Source for Visit {
    fn folder(&self) -> Folder {
        if !self.listed.replace(true) {
            self.update(|traffic| traffic.guests += 1);
        }
        self.share.folder.clone()
    }

    fn size(&self, id: usize) -> Option<u64> {
        self.share.folder.files.get(id).map(|entry| entry.size)
    }

    async fn read_at(&self, id: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
        let end = offset as f64 + len as f64;
        let slice = self.share.files[id]
            .slice_with_f64_and_f64(offset as f64, end)
            .map_err(js::error)?;
        let bytes = JsFuture::from(slice.array_buffer())
            .await
            .map_err(js::error)?;
        Ok(Uint8Array::new(&bytes).to_vec())
    }

    async fn thumb(&self, id: usize) -> Option<Vec<u8>> {
        let entry = self.share.folder.files.get(id)?;
        // shortcut: videos get no preview from a browser host, because a worker cannot decode a
        // frame. Ask the page to draw one when that is missed.
        if !entry.mime.starts_with("image/") {
            return None;
        }
        thumbnail(&self.share.files[id]).await.ok()
    }

    fn sent(&self, bytes: u64) {
        self.update(|traffic| traffic.sent += bytes);
    }
}

async fn thumbnail(file: &File) -> std::result::Result<Vec<u8>, JsValue> {
    let bitmap = crate::scope().create_image_bitmap_with_blob(file)?;
    let bitmap: ImageBitmap = JsFuture::from(bitmap).await?.unchecked_into();
    let (width, height) = (bitmap.width() as f64, bitmap.height() as f64);
    let scale = (THUMB_SIDE / width.min(height)).min(1.0);
    let (width, height) = ((width * scale).max(1.0), (height * scale).max(1.0));
    let canvas = OffscreenCanvas::new(width as u32, height as u32)?;
    let context: OffscreenCanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or("no canvas")?
        .unchecked_into();
    // JPEG has no transparency, and undrawn pixels would come out black.
    context.set_fill_style_str("#fff");
    context.fill_rect(0.0, 0.0, width, height);
    context.draw_image_with_image_bitmap_and_dw_and_dh(&bitmap, 0.0, 0.0, width, height)?;
    bitmap.close();
    let options = js::options([("type", "image/jpeg".into()), ("quality", 0.8.into())]);
    let blob = canvas.convert_to_blob_with_options(options.unchecked_ref())?;
    let blob: Blob = JsFuture::from(blob).await?.unchecked_into();
    let bytes = JsFuture::from(blob.array_buffer()).await?;
    Ok(Uint8Array::new(&bytes).to_vec())
}
