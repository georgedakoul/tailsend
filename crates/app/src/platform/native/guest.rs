//! Receives a shared folder inside the app.

use super::road::{Stream, dial};
use super::{PICTURE, RUNTIME, now_ms, picture_of, system, visits};
use base64::Engine;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tailsend_core::{
    Client, Entry, Folder, Kept, Link, PORT, Road, Sink, Unfinished, fetch, safe_name,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::super::Heard;

/// Larger pictures are too much to hand to the window at once.
pub const VIEW_LIMIT: u64 = 25_000_000;

static VISIT: Mutex<Option<Arc<Visit>>> = Mutex::new(None);
static HEARD: Mutex<Vec<Heard>> = Mutex::new(Vec::new());

enum Want {
    Thumb(usize),
    Picture(usize),
}

struct Visit {
    link: Link,
    folder: Mutex<Folder>,
    kept: Mutex<Kept>,
    saved: Mutex<BTreeSet<usize>>,
    browse: UnboundedSender<Want>,
    /// Counts saves, so that a cancelled one can notice it is no longer current.
    save: AtomicU64,
}

/// Where saved files go. `None` is the Downloads folder.
pub type Destination = Option<String>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// What happened since the last question.
pub fn heard() -> Vec<Heard> {
    std::mem::take(&mut *lock(&HEARD))
}

pub fn open_folder(link: &Link) {
    let (browse, wants) = unbounded_channel();
    let visit = Arc::new(Visit {
        link: link.clone(),
        folder: Mutex::default(),
        kept: Mutex::default(),
        saved: Mutex::default(),
        browse,
        save: AtomicU64::new(0),
    });
    *lock(&VISIT) = Some(visit.clone());
    lock(&HEARD).clear();
    RUNTIME.spawn(browsing(visit, wants));
}

pub fn leave_folder() {
    if let Some(visit) = lock(&VISIT).take() {
        visit.save.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn want_thumb(id: usize) {
    want(Want::Thumb(id));
}

pub fn want_picture(id: usize) {
    want(Want::Picture(id));
}

fn want(want: Want) {
    if let Some(visit) = &*lock(&VISIT) {
        let _ = visit.browse.send(want);
    }
}

/// Pictures live in their address here, so there is nothing to free.
pub fn forget_picture(_: &str) {}

pub fn save(ids: Vec<usize>, to: Destination) {
    if let Some(visit) = lock(&VISIT).clone() {
        let current = visit.save.fetch_add(1, Ordering::Relaxed) + 1;
        RUNTIME.spawn(save_all(visit, current, ids, to));
    }
}

pub fn cancel_save() {
    if let Some(visit) = &*lock(&VISIT) {
        visit.save.fetch_add(1, Ordering::Relaxed);
        visit.tell(Heard::SaveEnded);
    }
}

/// Saved files are already where they belong. Only a browser on an iPhone has to ask.
pub fn files_waiting() -> usize {
    0
}

pub fn hand_over_files() {}

pub fn can_pick_folder() -> bool {
    true
}

impl Visit {
    /// Says something to the page, unless it has moved on to another folder.
    fn tell(&self, heard: Heard) {
        lock(&HEARD).push(heard);
    }

    fn is_open(self: &Arc<Self>) -> bool {
        matches!(&*lock(&VISIT), Some(open) if Arc::ptr_eq(open, self))
    }
}

async fn browsing(visit: Arc<Visit>, mut wants: UnboundedReceiver<Want>) {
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
    if !visit.is_open() {
        return;
    }
    let Ok((client, folder)) = opened else {
        return visit.tell(Heard::Unreachable);
    };
    *lock(&visit.folder) = folder.clone();
    visits::opened(&visit.link, &folder);
    visit.tell(Heard::Folder(folder));

    let mut client = Some(client);
    while let Some(want) = wants.recv().await {
        let mut result = browse(&visit, &mut client, &want).await;
        if result.is_err() {
            // The first failure usually means the device slept or changed network.
            client = None;
            result = browse(&visit, &mut client, &want).await;
        }
        if !visit.is_open() {
            return;
        }
        if let Ok(Some(heard)) = result {
            if let Heard::Thumb(_, url) = &heard {
                visits::cover(&visit.link, url.trim_start_matches(PICTURE));
            }
            visit.tell(heard);
        }
    }
}

async fn browse(
    visit: &Visit,
    slot: &mut Option<Client<Stream>>,
    want: &Want,
) -> Result<Option<Heard>> {
    if slot.is_none() {
        let mut client = Client::new(visit.dial().await?);
        // Listing is what makes the host count this connection as a guest.
        client.list().await?;
        *slot = Some(client);
    }
    let client = slot.as_mut().expect("connected above");
    match *want {
        Want::Thumb(id) => {
            let jpeg = client.thumb(id).await?;
            Ok(jpeg.map(|jpeg| Heard::Thumb(id, picture_of(&jpeg).to_string())))
        }
        Want::Picture(id) => {
            let entry = lock(&visit.folder).files.get(id).cloned();
            let Some(Entry { mime, size, .. }) = entry else {
                return Ok(None);
            };
            // The type becomes part of an address in the page, so only known ones may.
            let known = [
                "image/jpeg",
                "image/png",
                "image/webp",
                "image/gif",
                "image/avif",
            ];
            let Some(mime) = known.iter().find(|known| mime == **known) else {
                return Ok(None);
            };
            let here = lock(&visit.kept).open(id);
            if here < size {
                client.file(id, here).await?;
                while let Some(data) = client.next().await? {
                    if !lock(&visit.kept).add(id, &data) {
                        // The rest of the file is still in this connection.
                        *slot = None;
                        return Ok(None);
                    }
                }
            }
            let Some(data) = lock(&visit.kept)
                .get(id)
                .map(|data| base64::engine::general_purpose::STANDARD.encode(data))
            else {
                return Ok(None);
            };
            let url = format!("data:{mime};base64,{data}");
            Ok(Some(Heard::Picture(id, url)))
        }
    }
}

async fn save_all(visit: Arc<Visit>, current: u64, ids: Vec<usize>, to: Destination) {
    let mut client = None;
    for id in ids {
        let entry = lock(&visit.folder).files.get(id).cloned();
        let Some(entry) = entry else { continue };
        let result = save_one(&visit, current, id, &entry, to.as_deref(), &mut client).await;
        if visit.save.load(Ordering::Relaxed) != current {
            return;
        }
        if result.is_ok() {
            let mut saved = lock(&visit.saved);
            saved.insert(id);
            if saved.len() == lock(&visit.folder).files.len() {
                super::reminders::saved_all(&visit.link);
            }
        }
        visit.tell(match result {
            Ok(()) => Heard::Saved(id),
            Err(error) => {
                client = None;
                let reason = error.to_string();
                Heard::SaveFailed { id, reason }
            }
        });
    }
    visit.tell(Heard::SaveEnded);
}

async fn save_one(
    visit: &Visit,
    current: u64,
    id: usize,
    entry: &Entry,
    to: Option<&str>,
    client: &mut Option<Client<Stream>>,
) -> Result<()> {
    let (file, place) = system::create(to, &safe_name(&entry.name), &entry.mime)?;
    let mut disk = Disk(file);
    let report = |bytes| {
        visit.tell(Heard::Progress { id, bytes });
        visit.save.load(Ordering::Relaxed) == current
    };
    let have = lock(&visit.kept).for_save(id, entry.size);
    let result = match fetch(visit, client, (id, entry.size), &have, &mut disk, report).await {
        Ok(()) => disk.0.sync_all(),
        Err(Unfinished::Failed(error)) => Err(error),
        Err(Unfinished::Cancelled) => Err(ErrorKind::Interrupted.into()),
    };
    drop(disk);
    match result {
        Ok(()) => system::keep(&place),
        Err(_) => system::discard(&place),
    }
    result
}

struct Disk(File);

impl Sink for Disk {
    async fn write(&mut self, data: &[u8]) -> Result<()> {
        // Short writes to local storage, on a thread that serves only this transfer.
        tokio::task::block_in_place(|| self.0.write_all(data))
    }
}

impl Road for Visit {
    type Conn = Stream;

    async fn dial(&self) -> Result<Stream> {
        dial(&self.link, PORT).await
    }

    async fn pause(&self, ms: u32) {
        tokio::time::sleep(Duration::from_millis(ms.into())).await;
    }

    fn now_ms(&self) -> u64 {
        now_ms()
    }
}
