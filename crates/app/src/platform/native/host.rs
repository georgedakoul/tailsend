//! Serves one share over Tailcat and keeps its link alive.

use super::road::{self, publish, withdraw};
use super::{Hosting, RUNTIME, Saved, change, data, friends, now_ms, pause, shares_changed};
use std::fs::File;
use std::io::{Error, Result};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tailcat::Server;
use tailsend_core::bridge::Traffic;
use tailsend_core::{Code, Folder, Link, PORT, Source, serve};

pub const RENEW_LINK: Duration = Duration::from_secs(12 * 3600);

pub struct Offered {
    /// Finds the file again in a later run of the app.
    pub uri: String,
    pub file: File,
    pub thumb: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Counters {
    guests: AtomicUsize,
    sent: AtomicU64,
}

impl Counters {
    pub fn read(&self) -> Traffic {
        Traffic {
            guests: self.guests.load(Ordering::Relaxed),
            sent: self.sent.load(Ordering::Relaxed),
        }
    }
}

/// Starts serving a share. A patient opening keeps trying, for a phone that restarted without a
/// network, where nobody is looking at a button to try again.
pub fn open(id: u64, patient: bool) {
    let offer = change(|data| {
        let live = data.live.get_mut(&id)?;
        live.turn += 1;
        let share = data.state.shares.iter_mut().find(|share| share.id == id)?;
        *share = live.saved.share_with_previews(&live.files);
        let offer = Offer {
            saved: live.saved.clone(),
            files: live.files.clone(),
            counters: live.counters.clone(),
        };
        Some((live.turn, Arc::new(offer)))
    });
    if let Some((turn, offer)) = offer {
        RUNTIME.spawn(run(id, turn, offer, patient));
    }
}

fn is_current(id: u64, turn: u64) -> bool {
    data().live.get(&id).is_some_and(|live| live.turn == turn)
}

async fn run(id: u64, turn: u64, offer: Arc<Offer>, patient: bool) {
    let mut wait = 5;
    let server = loop {
        match serve_offer(offer.clone()).await {
            Ok(server) => break server,
            Err(_) if patient && is_current(id, turn) => {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(120);
            }
            Err(error) => return show(id, turn, Hosting::Failed(error.to_string())),
        }
    };
    let address = server.tailcat_addr();
    let code = code(&offer.saved);
    let owner = &offer.saved.owner;
    let mut stored = publish(&code, owner, &address).await;
    let unwanted = change(|data| match data.live.get_mut(&id) {
        Some(live) if live.turn == turn => {
            live.server = Some(server);
            None
        }
        _ => Some(server),
    });
    if let Some(server) = unwanted {
        return server.close().await;
    }
    // The long link carries the address itself, so sharing works even without the site's storage.
    let long = Link::Address(address.clone());
    let link = if stored {
        Link::Code(code.clone())
    } else {
        long
    };
    show(id, turn, Hosting::Open(link.url()));
    friends::offer(id);

    let mut renewed = Instant::now();
    while is_current(id, turn) {
        if offer.saved.folder.ends.is_some_and(|ends| ends <= now_ms()) {
            return pause(id);
        }
        if stored && renewed.elapsed() > RENEW_LINK {
            stored = publish(&code, owner, &address).await;
            renewed = Instant::now();
        } else if !stored && renewed.elapsed() > Duration::from_secs(60) {
            // Brings back a short link that people may already have.
            stored = publish(&code, owner, &address).await;
            renewed = Instant::now();
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

fn show(id: u64, turn: u64, hosting: Hosting) {
    change(|data| {
        let current = data.live.get(&id).is_some_and(|live| live.turn == turn);
        if let Some(share) = data.state.shares.iter_mut().find(|share| share.id == id)
            && current
        {
            share.hosting = hosting;
        }
    });
    shares_changed();
}

fn code(saved: &Saved) -> Code {
    // Only a damaged file holds something else, and then a new link is all there is to give.
    Code::parse(&saved.code).unwrap_or_else(Code::random)
}

pub async fn remove_link(saved: &Saved) {
    withdraw(&code(saved), &saved.owner).await;
}

async fn serve_offer(offer: Arc<Offer>) -> anyhow::Result<Arc<Server>> {
    let (key, preshared_key) = (offer.saved.key, offer.saved.preshared_key);
    road::listen(key, preshared_key, PORT, move |stream| {
        let visit = Visit {
            offer: offer.clone(),
            listed: false.into(),
        };
        async move {
            // An error here only means this guest left.
            let _ = serve(stream, &visit).await;
        }
    })
    .await
}

/// Reads without a shared position, because several guests may read one file at once.
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> Result<usize> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(file, buffer, offset);
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(file, buffer, offset);
}

struct Offer {
    saved: Arc<Saved>,
    files: Arc<Vec<Offered>>,
    counters: Arc<Counters>,
}

/// One connection. A guest counts from the moment they list the files, because their downloads
/// use a second connection that never lists.
struct Visit {
    offer: Arc<Offer>,
    listed: AtomicBool,
}

impl Drop for Visit {
    fn drop(&mut self) {
        if *self.listed.get_mut() {
            self.offer.counters.guests.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Source for Visit {
    fn folder(&self) -> Folder {
        if !self.listed.swap(true, Ordering::Relaxed) {
            self.offer.counters.guests.fetch_add(1, Ordering::Relaxed);
        }
        self.offer.saved.folder.clone()
    }

    fn size(&self, id: usize) -> Option<u64> {
        self.offer.saved.folder.files.get(id).map(|file| file.size)
    }

    async fn read_at(&self, id: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
        let offer = self.offer.clone();
        tokio::task::spawn_blocking(move || {
            let mut data = vec![0; len];
            let n = read_at(&offer.files[id].file, &mut data, offset)?;
            data.truncate(n);
            Ok(data)
        })
        .await
        .map_err(Error::other)?
    }

    async fn thumb(&self, id: usize) -> Option<Vec<u8>> {
        self.offer.files.get(id)?.thumb.clone()
    }

    fn sent(&self, bytes: u64) {
        self.offer.counters.sent.fetch_add(bytes, Ordering::Relaxed);
    }
}
