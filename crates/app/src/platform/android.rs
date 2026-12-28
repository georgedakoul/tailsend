use super::{Hosting, Picked, Share};
use base64::Engine;
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::FromRawFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tailcat::{Region, Server, ServerConfig, TcpHandler, protocol};
use tailsend_core::bridge::Traffic;
use tailsend_core::{Conn, Entry, PORT, Source, serve, share_link as link_to, unique_names};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::runtime::Runtime;
use tokio::task::JoinSet;

pub const KEEP_OPEN: &str = "The link works until you press Stop. You can lock your phone or use other apps meanwhile. Closing TailSend from the recent apps ends it.";

struct Android {
    vm: JavaVM,
    bridge: GlobalRef,
    folder: PathBuf,
}

static ANDROID: OnceLock<Android> = OnceLock::new();
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);
static RUNTIME: LazyLock<Runtime> =
    LazyLock::new(|| Runtime::new().expect("threads are available"));

#[derive(Default)]
struct State {
    share: Share,
    /// In step with `share.files`.
    files: Vec<Arc<Offered>>,
    next_key: u64,
    /// Counts starts and stops, so that a link that arrives after Stop is thrown away.
    turn: u64,
    server: Option<Server>,
    counters: Arc<Counters>,
}

struct Offered {
    file: File,
    thumb: Option<Vec<u8>>,
}

#[derive(Default)]
struct Counters {
    guests: AtomicUsize,
    sent: AtomicU64,
}

fn state() -> MutexGuard<'static, State> {
    STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn change<T>(update: impl FnOnce(&mut State) -> T) -> T {
    let mut state = state();
    let result = update(&mut state);
    state.share.revision += 1;
    result
}

pub fn share() -> Share {
    state().share.clone()
}

pub fn revision() -> u64 {
    let mut state = state();
    let traffic = Traffic {
        guests: state.counters.guests.load(Ordering::Relaxed),
        sent: state.counters.sent.load(Ordering::Relaxed),
    };
    if state.share.traffic != traffic {
        state.share.traffic = traffic;
        state.share.revision += 1;
    }
    state.share.revision
}

pub async fn sleep(time: Duration) {
    tokio::time::sleep(time).await
}

fn introduced_marker() -> Option<PathBuf> {
    ANDROID.get().map(|a| a.folder.join("introduced"))
}

pub fn introduced() -> bool {
    introduced_marker().is_some_and(|marker| marker.exists())
}

pub fn set_introduced() {
    if let Some(marker) = introduced_marker() {
        // Losing this only shows the introduction once more.
        let _ = std::fs::write(marker, "");
    }
}

pub fn can_install() -> bool {
    false
}

pub fn can_share() -> bool {
    true
}

fn call(name: &str, text: Option<&str>) {
    let Some(android) = ANDROID.get() else { return };
    let result = android.vm.attach_current_thread().and_then(|mut env| {
        let class = <&JClass>::from(android.bridge.as_obj());
        let result = match text {
            Some(text) => {
                let text = env.new_string(text)?;
                env.call_static_method(class, name, "(Ljava/lang/String;)V", &[JValue::from(&text)])
            }
            None => env.call_static_method(class, name, "()V", &[]),
        };
        if env.exception_check()? {
            env.exception_describe()?;
            env.exception_clear()?;
        }
        result.map(drop)
    });
    if let Err(error) = result {
        eprintln!("calling {name}: {error}");
    }
}

pub fn pick() {
    call("pick", None);
}

pub fn copy(text: &str) {
    call("copy", Some(text));
}

pub fn share_link(link: &str) {
    call("shareLink", Some(link));
}

pub fn remove(key: u64) {
    change(|state| {
        if let Some(n) = state.share.files.iter().position(|file| file.key == key) {
            state.share.files.remove(n);
            state.files.remove(n);
        }
    });
}

pub fn start() {
    let (turn, offer) = change(|state| {
        state.turn += 1;
        state.share.hosting = Hosting::Opening;
        state.counters = Arc::default();
        let offer = Offer {
            entries: state.share.files.iter().map(|f| f.entry.clone()).collect(),
            files: state.files.clone(),
            counters: state.counters.clone(),
        };
        (state.turn, Arc::new(offer))
    });
    // Android only lets a visible app start this, so it cannot wait for the link.
    call("startService", None);
    RUNTIME.spawn(async move {
        let opened = open(offer).await;
        let unwanted = change(|state| {
            if state.turn != turn {
                return opened.ok();
            }
            match opened {
                Ok(server) => {
                    state.share.hosting = Hosting::Open(link_to(&server.tailcat_addr()));
                    state.server = Some(server);
                }
                Err(error) => {
                    state.share.hosting = Hosting::Failed(error.to_string());
                    call("stopService", None);
                }
            }
            None
        });
        if let Some(server) = unwanted {
            server.close().await;
        }
    });
}

pub fn stop() {
    end();
    call("stopService", None);
}

fn end() {
    let server = change(|state| {
        state.turn += 1;
        state.share.hosting = Hosting::Closed;
        state.counters = Arc::default();
        state.server.take()
    });
    if let Some(server) = server {
        RUNTIME.spawn(async move { server.close().await });
    }
}

async fn open(offer: Arc<Offer>) -> anyhow::Result<Server> {
    Server::start(ServerConfig {
        region: Some(nearest_relay().await?),
        on_tcp: Some(Arc::new(move |port| {
            let offer = offer.clone();
            let handler: TcpHandler = Arc::new(move |stream| {
                let visit = Visit {
                    offer: offer.clone(),
                    listed: false.into(),
                };
                Box::pin(async move {
                    // An error here only means this guest left.
                    let _ = serve(Stream(stream), &visit).await;
                })
            });
            (port == PORT).then_some(handler)
        })),
        served_tcp_ports: Some(vec![(PORT, PORT)]),
        ..Default::default()
    })
    .await
}

/// Upstream measures relays over UDP and picks one at random, perhaps on another continent, where
/// a network blocks that. This waits for a whole answer over HTTPS, because some mobile networks
/// accept a bare connection on the relay's behalf.
async fn nearest_relay() -> anyhow::Result<Region> {
    let map = protocol::fetch_derp_map(None, true).await?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()?;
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

struct Stream(DuplexStream);

impl Conn for Stream {
    async fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let mut buffer = Vec::with_capacity(4096);
        let n = self.0.read_buf(&mut buffer).await?;
        Ok((n > 0).then_some(buffer))
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        self.0.write_all(data).await
    }
}

struct Offer {
    entries: Vec<Entry>,
    files: Vec<Arc<Offered>>,
    counters: Arc<Counters>,
}

/// One connection. A guest counts from the moment they list the files, because their downloads
/// use a second connection that never lists.
struct Visit {
    offer: Arc<Offer>,
    listed: std::sync::atomic::AtomicBool,
}

impl Drop for Visit {
    fn drop(&mut self) {
        if *self.listed.get_mut() {
            self.offer.counters.guests.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Source for Visit {
    fn entries(&self) -> Vec<Entry> {
        if !self.listed.swap(true, Ordering::Relaxed) {
            self.offer.counters.guests.fetch_add(1, Ordering::Relaxed);
        }
        self.offer.entries.clone()
    }

    fn size(&self, id: usize) -> Option<u64> {
        self.offer.entries.get(id).map(|entry| entry.size)
    }

    async fn read_at(&self, id: usize, offset: u64, len: usize) -> Result<Vec<u8>> {
        let offer = self.offer.clone();
        tokio::task::spawn_blocking(move || {
            let mut data = vec![0; len];
            let n = offer.files[id].file.read_at(&mut data, offset)?;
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

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_attach(
    mut env: JNIEnv,
    bridge: JObject,
    folder: JString,
) {
    let android = (|| {
        let class = env.get_object_class(&bridge)?;
        Ok::<_, jni::errors::Error>(Android {
            vm: env.get_java_vm()?,
            bridge: env.new_global_ref(class)?,
            folder: String::from(env.get_string(&folder)?).into(),
        })
    })();
    if let Ok(android) = android {
        // A second window of the same process attaches again, and the first one still serves.
        if ANDROID.set(android).is_ok() {
            use_system_certificates();
        }
    }
}

/// The TLS library looks for certificates where desktop Linux keeps them.
fn use_system_certificates() {
    let folders = [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ];
    if let Some(folder) = folders
        .iter()
        .find(|folder| std::fs::exists(folder).unwrap_or(false))
    {
        // SAFETY: runs once, before the app starts any thread of its own.
        unsafe { std::env::set_var("SSL_CERT_DIR", folder) };
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_picked(
    mut env: JNIEnv,
    _: JObject,
    descriptor: jint,
    name: JString,
    mime: JString,
    size: jlong,
    thumb: JByteArray,
) {
    // SAFETY: Kotlin detached this descriptor, so nothing else owns or closes it.
    let file = unsafe { File::from_raw_fd(descriptor) };
    let name = env.get_string(&name).map(String::from).unwrap_or_default();
    let mime = env.get_string(&mime).map(String::from).unwrap_or_default();
    let thumb = (!thumb.is_null())
        .then(|| env.convert_byte_array(&thumb).ok())
        .flatten();
    let preview = thumb.as_ref().map(|jpeg| {
        let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
        format!("data:image/jpeg;base64,{data}").into()
    });
    change(|state| {
        state.next_key += 1;
        state.share.files.push(Picked {
            key: state.next_key,
            entry: Entry {
                name,
                size: size as u64,
                mime,
            },
            preview,
        });
        state.files.push(Arc::new(Offered { file, thumb }));
        let names = unique_names(state.share.files.iter().map(|f| f.entry.name.clone()));
        for (file, name) in state.share.files.iter_mut().zip(names) {
            file.entry.name = name;
        }
    });
}

/// The Stop button of the notification.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_stop(_: JNIEnv, _: JObject) {
    end();
}
