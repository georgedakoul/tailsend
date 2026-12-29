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
use tailsend_core::{Client, Entry, Kept, Link, PORT, Road, Unfinished, fetch};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

struct Visit {
    finder: Finder,
    entries: RefCell<Vec<Entry>>,
    kept: RefCell<Kept>,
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
            kept: RefCell::default(),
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

async fn browsing(visit: Rc<Visit>, mut requests: UnboundedReceiver<ToWorker>) {
    let first = async || {
        let mut client = Client::new(visit.dial().await?);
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
        let mut client = Client::new(visit.dial().await?);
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
            let entry = visit.entries.borrow().get(id).cloned();
            let Some(entry) = entry else { return Ok(None) };
            let here = visit.kept.borrow_mut().open(id);
            if here < entry.size {
                client.file(id, here).await?;
                while let Some(data) = client.next().await? {
                    if !visit.kept.borrow_mut().add(id, &data) {
                        // The rest of the file is still in this connection.
                        *slot = None;
                        return Ok(None);
                    }
                }
            }
            let kept = visit.kept.borrow();
            let Some(data) = kept.get(id) else {
                return Ok(None);
            };
            parts.push(&Uint8Array::from(data));
            entry.mime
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
    let report = |bytes| {
        post(&FromWorker::Progress { id, bytes }, None);
        visit.save.get() == current
    };
    let have = visit.kept.borrow_mut().for_save(id, entry.size);
    match fetch(visit, client, (id, entry.size), &have, &mut sink, report).await {
        Ok(()) => sink.finish(entry).await,
        Err(stop) => {
            sink.discard().await;
            Err(match stop {
                Unfinished::Failed(error) => error,
                Unfinished::Cancelled => ErrorKind::Interrupted.into(),
            })
        }
    }
}

impl Road for Visit {
    type Conn = TailcatConn;

    async fn dial(&self) -> Result<TailcatConn> {
        TailcatConn::dial(&self.finder.address().await?, PORT).await
    }

    async fn pause(&self, ms: u32) {
        TimeoutFuture::new(ms).await;
    }

    fn now_ms(&self) -> u64 {
        js_sys::Date::now() as u64
    }
}

impl tailsend_core::Sink for Sink {
    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.write(data).await
    }
}
