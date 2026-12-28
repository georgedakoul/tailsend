use crate::js::{self, RawConn, TailcatConn};
use crate::post;
use futures_util::future::select_ok;
use gloo_timers::future::TimeoutFuture;
use js_sys::{Function, Reflect, Uint8Array};
use std::cell::{Cell, RefCell};
use std::io::{Error, Result};
use std::rc::Rc;
use tailsend_core::bridge::{FromWorker, Traffic};
use tailsend_core::{Entry, Source, serve};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, File, ImageBitmap, OffscreenCanvas, OffscreenCanvasRenderingContext2d};

const THUMB_SIDE: f64 = 480.0;

struct Share {
    entries: Vec<Entry>,
    files: Vec<File>,
    traffic: Cell<Traffic>,
    stopped: Cell<bool>,
    listener: RefCell<Option<JsValue>>,
}

/// An open share. Dropping it closes the share.
pub struct Host(Rc<Share>);

impl Host {
    pub fn start(entries: Vec<Entry>, files: Vec<JsValue>) -> Self {
        let share = Rc::new(Share {
            entries,
            files: files.into_iter().map(JsCast::unchecked_into).collect(),
            traffic: Cell::default(),
            stopped: Cell::new(false),
            listener: RefCell::default(),
        });
        let opening = share.clone();
        spawn_local(async move {
            match open(&opening).await {
                Ok(address) if !opening.stopped.get() => {
                    post(&FromWorker::Hosting(address), None);
                    report(&opening).await;
                }
                Ok(_) => close(&opening),
                Err(error) => post(&FromWorker::HostFailed(error.to_string()), None),
            }
        });
        Self(share)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.0.stopped.set(true);
        close(&self.0);
    }
}

fn close(share: &Share) {
    if let Some(listener) = share.listener.take()
        && let Ok(close) = Reflect::get(&listener, &"close".into())
        && let Some(close) = close.dyn_ref::<Function>()
    {
        let _ = close.call0(&listener);
    }
}

async fn open(share: &Rc<Share>) -> Result<String> {
    let map = nearest_relay().await?;
    let guests = share.clone();
    let on_connection = Closure::<dyn Fn(RawConn)>::new(move |conn: RawConn| {
        let visit = Visit {
            share: guests.clone(),
            listed: Cell::new(false),
        };
        spawn_local(async move {
            // An error here only means this guest left.
            let _ = serve(TailcatConn(conn), &visit).await;
        });
    });
    let listener = js::tailcat_listen(&js::options([
        ("derpMapURL", map.into()),
        ("onConnection", on_connection.into_js_value()),
    ]))
    .await
    .map_err(js::error)?;
    let address = Reflect::get(&listener, &"addr".into())
        .ok()
        .and_then(|address| address.as_string())
        .ok_or_else(|| Error::other("no address"))?;
    share.listener.replace(Some(listener));
    Ok(address)
}

/// Upstream takes the first relay of the map it is given, so it is given only the fastest one.
async fn nearest_relay() -> Result<String> {
    let map = fetch(js::RELAY_MAP).await?;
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
        Some(Box::pin(async move { fetch(&probe).await.map(|_| only) }))
    });
    let races: Vec<_> = races.collect();
    if races.is_empty() {
        return Err(Error::other("no relays are available"));
    }
    let (only, _) = select_ok(races).await?;
    let blob = Blob::new_with_str_sequence(&js_sys::Array::of1(&only.into())).map_err(js::error)?;
    web_sys::Url::create_object_url_with_blob(&blob).map_err(js::error)
}

async fn fetch(url: &str) -> Result<JsValue> {
    let response: web_sys::Response = JsFuture::from(crate::scope().fetch_with_str(url))
        .await
        .map_err(js::error)?
        .unchecked_into();
    if response.ok() {
        Ok(response.into())
    } else {
        Err(Error::other(format!("{url}: HTTP {}", response.status())))
    }
}

async fn report(share: &Share) {
    let mut last = Traffic::default();
    while !share.stopped.get() {
        let now = share.traffic.get();
        if now != last {
            post(&FromWorker::Traffic(now), None);
            last = now;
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
    fn entries(&self) -> Vec<Entry> {
        if !self.listed.replace(true) {
            self.update(|traffic| traffic.guests += 1);
        }
        self.share.entries.clone()
    }

    fn size(&self, id: usize) -> Option<u64> {
        self.share.entries.get(id).map(|entry| entry.size)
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
        let entry = self.share.entries.get(id)?;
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
