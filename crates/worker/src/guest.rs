use crate::js::{Directory, TailcatConn};
use crate::links::Finder;
use crate::post;
use crate::sink::{Sink, blob, sweep};
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use gloo_timers::future::TimeoutFuture;
use js_sys::{Array, Uint8Array};
use std::cell::{Cell, RefCell};
use std::io::{Error, ErrorKind, Result};
use std::rc::Rc;
use tailsend_core::bridge::{FromWorker, ToWorker};
use tailsend_core::{Client, Entry, Link};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

const ATTEMPTS: u32 = 5;
const REPORT_EVERY_MS: f64 = 150.0;

struct Visit {
    finder: Finder,
    entries: RefCell<Vec<Entry>>,
    /// Counts saves, so that a cancelled one can notice it is no longer current.
    save: Cell<u32>,
}

/// An opened share. Browsing and saving use separate connections, so previews keep loading
/// while a large file arrives.
pub struct Guest {
    visit: Rc<Visit>,
    browse: UnboundedSender<ToWorker>,
}

impl Guest {
    pub fn open(link: String) -> Self {
        // The page only opens links it could read, so the fallback is never reached.
        let link = Link::parse(&link).unwrap_or(Link::Address(link));
        let visit = Rc::new(Visit {
            finder: Finder::new(&link),
            entries: RefCell::default(),
            save: Cell::new(0),
        });
        let (browse, requests) = unbounded();
        spawn_local(browsing(visit.clone(), requests));
        spawn_local(async {
            let _ = sweep().await;
        });
        Self { visit, browse }
    }

    pub fn handle(&self, message: ToWorker, beside: Option<JsValue>) {
        let current = self.visit.save.get() + 1;
        match message {
            ToWorker::Save(ids) => {
                self.visit.save.set(current);
                let folder = beside.map(JsCast::unchecked_into);
                spawn_local(save(self.visit.clone(), current, ids, folder));
            }
            ToWorker::CancelSave => {
                self.visit.save.set(current);
                post(&FromWorker::SaveEnded, None);
            }
            request => {
                let _ = self.browse.unbounded_send(request);
            }
        }
    }
}

async fn connect(visit: &Visit) -> Result<Client<TailcatConn>> {
    let address = visit.finder.address().await?;
    TailcatConn::dial(&address).await.map(Client::new)
}

async fn browsing(visit: Rc<Visit>, mut requests: UnboundedReceiver<ToWorker>) {
    let first = async || {
        let mut client = connect(&visit).await?;
        let folder = client.list().await?;
        Ok::<_, Error>((client, folder))
    };
    let mut opened = first().await;
    if opened.is_err() {
        // The shared relays lose an attempt now and then.
        opened = first().await;
    }
    let Ok((client, folder)) = opened else {
        post(&FromWorker::Unreachable, None);
        return;
    };
    visit.entries.replace(folder.files.clone());
    post(&FromWorker::Files(folder), None);

    let mut client = Some(client);
    while let Some(request) = requests.next().await {
        let mut result = browse(&visit, &mut client, &request).await;
        if result.is_err() {
            // The first failure usually means the phone slept or changed network.
            client = None;
            result = browse(&visit, &mut client, &request).await;
        }
        let blob = result.ok().flatten();
        let reply = match request {
            ToWorker::View(id) => FromWorker::View(id),
            ToWorker::Thumb(id) => FromWorker::Thumb(id),
            _ => continue,
        };
        post(&reply, blob.as_ref());
    }
}

async fn browse(
    visit: &Visit,
    slot: &mut Option<Client<TailcatConn>>,
    request: &ToWorker,
) -> Result<Option<JsValue>> {
    if slot.is_none() {
        let mut client = connect(visit).await?;
        // Listing is what makes the host count this connection as a guest.
        client.list().await?;
        *slot = Some(client);
    }
    let client = slot.as_mut().expect("connected above");
    let parts = Array::new();
    let mime = match *request {
        ToWorker::Thumb(id) => match client.thumb(id).await? {
            Some(jpeg) => {
                parts.push(&Uint8Array::from(&jpeg[..]));
                "image/jpeg".to_owned()
            }
            None => return Ok(None),
        },
        ToWorker::View(id) => {
            client.file(id, 0).await?;
            while let Some(data) = client.next().await? {
                parts.push(&Uint8Array::from(&data[..]));
            }
            let mime = visit.entries.borrow().get(id).map(|e| e.mime.clone());
            mime.unwrap_or_default()
        }
        _ => return Ok(None),
    };
    Ok(Some(blob(&parts, &mime)?.into()))
}

async fn save(visit: Rc<Visit>, current: u32, ids: Vec<usize>, folder: Option<Directory>) {
    let mut client = None;
    for id in ids {
        let entry = visit.entries.borrow().get(id).cloned();
        let Some(entry) = entry else { continue };
        let result = save_one(&visit, current, id, &entry, folder.as_ref(), &mut client).await;
        if visit.save.get() != current {
            return;
        }
        match result {
            Ok(file) => post(&FromWorker::Saved(id), file.as_ref().map(AsRef::as_ref)),
            Err(error) => {
                let reason = error.to_string();
                post(&FromWorker::SaveFailed { id, reason }, None);
                client = None;
            }
        }
    }
    post(&FromWorker::SaveEnded, None);
}

async fn save_one(
    visit: &Visit,
    current: u32,
    id: usize,
    entry: &Entry,
    folder: Option<&Directory>,
    client: &mut Option<Client<TailcatConn>>,
) -> Result<Option<web_sys::File>> {
    let mut sink = Sink::open(folder, id, entry).await?;
    let mut transfer = Transfer {
        visit,
        current,
        id,
        size: entry.size,
        bytes: 0,
        reported: 0.0,
    };
    let mut attempts = 0;
    while transfer.bytes < entry.size {
        let before = transfer.bytes;
        match transfer.advance(client, &mut sink).await {
            Ok(()) => (),
            Err(Stop::Retry) if visit.save.get() == current => {
                *client = None;
                attempts = if transfer.bytes > before {
                    1
                } else {
                    attempts + 1
                };
                if attempts > ATTEMPTS {
                    sink.discard().await;
                    return Err(Error::new(ErrorKind::TimedOut, "the sender went offline"));
                }
                TimeoutFuture::new(1000 * attempts).await;
            }
            Err(stop) => {
                *client = None;
                sink.discard().await;
                return Err(match stop {
                    Stop::Failed(error) => error,
                    Stop::Retry => ErrorKind::Interrupted.into(),
                });
            }
        }
    }
    sink.finish(entry).await
}

enum Stop {
    /// The connection broke. The bytes already written stay valid.
    Retry,
    Failed(Error),
}

struct Transfer<'a> {
    visit: &'a Visit,
    current: u32,
    id: usize,
    size: u64,
    bytes: u64,
    reported: f64,
}

impl Transfer<'_> {
    /// Receives from where the file stands to its end.
    async fn advance(
        &mut self,
        slot: &mut Option<Client<TailcatConn>>,
        sink: &mut Sink,
    ) -> std::result::Result<(), Stop> {
        if slot.is_none() {
            let client = connect(self.visit).await;
            *slot = Some(client.map_err(|_| Stop::Retry)?);
        }
        let client = slot.as_mut().expect("connected above");
        let left = match client.file(self.id, self.bytes).await {
            Ok(left) => left,
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(Stop::Failed(error)),
            Err(_) => return Err(Stop::Retry),
        };
        if left != self.size - self.bytes {
            return Err(Stop::Failed(Error::other("the sender changed this file")));
        }
        while let Some(data) = client.next().await.map_err(|_| Stop::Retry)? {
            if self.visit.save.get() != self.current {
                return Err(Stop::Failed(ErrorKind::Interrupted.into()));
            }
            sink.write(&data).await.map_err(Stop::Failed)?;
            self.bytes += data.len() as u64;
            let now = js_sys::Date::now();
            if now - self.reported > REPORT_EVERY_MS || self.bytes == self.size {
                self.reported = now;
                let (id, bytes) = (self.id, self.bytes);
                post(&FromWorker::Progress { id, bytes }, None);
            }
        }
        Ok(())
    }
}
