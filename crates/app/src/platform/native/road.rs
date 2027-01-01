//! Ways to other devices: finding an address behind a code, connecting, and being found.

use super::RUNTIME;
use std::collections::HashMap;
use std::io::{Error, Result};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
use std::time::Duration;
use tailcat::runtime::CONNECTION_INFO;
use tailcat::{Client, PrivateKey, Region, Server, ServerConfig, TcpHandler, protocol};
use tailsend_core::visits::Found;
use tailsend_core::{Code, Conn, Link, Locker, SITE, WAKE_PATH};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::task::JoinSet;

pub struct Stream {
    bytes: DuplexStream,
    /// The tunnel closes with its client, so a stream that was dialed keeps it.
    _tunnel: Option<Client>,
}

impl Conn for Stream {
    async fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let mut buffer = Vec::with_capacity(64 << 10);
        let n = self.bytes.read_buf(&mut buffer).await?;
        Ok((n > 0).then_some(buffer))
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.bytes.write_all(data).await
    }
}

/// Connects to whoever a link leads to.
pub async fn dial(link: &Link, port: u16) -> Result<Stream> {
    let connect = async {
        let address = address_of(link).await?;
        let tunnel = Client::connect(&address, None, None).await?;
        let bytes = tunnel.dial_tcp_port(port).await?;
        anyhow::Ok(Stream {
            bytes,
            _tunnel: Some(tunnel),
        })
    };
    match tokio::time::timeout(Duration::from_secs(30), connect).await {
        Ok(stream) => stream.map_err(Error::other),
        Err(_) => Err(Error::other("no answer")),
    }
}

async fn address_of(link: &Link) -> anyhow::Result<String> {
    let code = match link {
        Link::Address(address) => return Ok(address.clone()),
        Link::Code(code) | Link::Person(code) => code,
    };
    let locker = locker(code).await;
    let answer = http().get(locker.url()).send().await?.error_for_status()?;
    let address = locker.open(&answer.bytes().await?);
    address.ok_or_else(|| anyhow::anyhow!("the link is damaged"))
}

/// Deriving a locker is slow on purpose, and a friend is visited every minute.
pub async fn locker(code: &Code) -> Locker {
    static KNOWN: LazyLock<Mutex<HashMap<String, Locker>>> = LazyLock::new(Mutex::default);
    let known = || KNOWN.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some(locker) = known().get(code.as_str()) {
        return locker.clone();
    }
    let deriving = code.clone();
    let locker = RUNTIME
        .spawn_blocking(move || deriving.locker())
        .await
        .expect("deriving a key does not panic");
    known().insert(code.as_str().to_owned(), locker.clone());
    locker
}

/// Stores the address behind a code, or renews it. Returns whether the site took it.
pub async fn publish(code: &Code, owner: &str, address: &str) -> bool {
    let locker = locker(code).await;
    let request = http().put(locker.url()).body(locker.seal(address));
    let answer = request.header("X-Owner", owner).send().await;
    answer.is_ok_and(|answer| answer.status().is_success())
}

pub async fn withdraw(code: &Code, owner: &str) {
    let request = http().delete(locker(code).await.url());
    // Left alone, the record expires by itself.
    let _ = request.header("X-Owner", owner).send().await;
}

/// Whether a share still exists, unless the site cannot be asked.
pub async fn find(code: &Code) -> Option<Found> {
    let answer = http().get(locker(code).await.url()).send().await.ok()?;
    Found::of_status(answer.status().as_u16())
}

/// Wakes a phone through the site, which passes it on to Google.
pub async fn knock(wake: String) {
    let request = http().post(format!("{SITE}{WAKE_PATH}")).body(wake);
    // Without it the phone looks for itself after a while.
    let _ = request.send().await;
}

fn http() -> reqwest::Client {
    let builder = reqwest::Client::builder().timeout(Duration::from_secs(10));
    builder.build().expect("the TLS setup is fixed")
}

/// Waits for connections on one port under a key.
pub async fn listen<F>(
    key: [u8; 32],
    preshared_key: [u8; 32],
    port: u16,
    visit: impl Fn(Stream) -> F + Send + Sync + 'static,
) -> anyhow::Result<Arc<Server>>
where
    F: Future<Output = ()> + Send + 'static,
{
    let visit = Arc::new(visit);
    let myself: Arc<OnceLock<Weak<Server>>> = Arc::default();
    let running = myself.clone();
    let server = Server::start(ServerConfig {
        key: Some(PrivateKey(key)),
        preshared_key: Some(preshared_key),
        region: Some(nearest_relay().await?),
        on_tcp: Some(Arc::new(move |asked| {
            let (visit, running) = (visit.clone(), running.clone());
            let handler: TcpHandler = Arc::new(move |bytes| {
                let visiting = visit(Stream {
                    bytes,
                    _tunnel: None,
                });
                let running = running.clone();
                Box::pin(async move {
                    visiting.await;
                    // Every visit comes under a key of its own. Upstream would go on greeting the
                    // ones that left, a packet every few seconds for each.
                    let guest = CONNECTION_INFO.try_with(|info| info.peer_key);
                    let server = running.get().and_then(Weak::upgrade);
                    if let (Ok(guest), Some(server)) = (guest, server) {
                        let _ = server.disconnect_client(guest).await;
                    }
                })
            });
            (asked == port).then_some(handler)
        })),
        served_tcp_ports: Some(vec![(port, port)]),
        ..Default::default()
    })
    .await?;
    let server = Arc::new(server);
    let _ = myself.set(Arc::downgrade(&server));
    Ok(server)
}

/// Upstream measures relays over UDP and picks one at random, perhaps on another continent, where
/// a network blocks that. This waits for a whole answer over HTTPS, because some mobile networks
/// accept a bare connection on the relay's behalf.
async fn nearest_relay() -> anyhow::Result<Region> {
    let map = protocol::fetch_derp_map(None, true).await?;
    let http = http();
    let mut race = JoinSet::new();
    for region in map.regions.into_values() {
        let http = http.clone();
        race.spawn(async move {
            let host = &region.nodes.first()?.host_name;
            let probe = format!("https://{host}/derp/latency-check");
            let answer = http.get(probe).send().await.ok()?;
            answer.status().is_success().then_some(region)
        });
    }
    while let Some(finished) = race.join_next().await {
        if let Ok(Some(region)) = finished {
            return Ok(region);
        }
    }
    anyhow::bail!("no relay could be reached")
}
