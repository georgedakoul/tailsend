//! Hosting on a phone. Everything here outlives the window: Android may end the process at any
//! time, and a share picks up again, with the same link, from what `saved` wrote down.

mod host;
mod saved;

use super::{Draft, Hosting, PICTURE, Picked, Picture, Profile, Share, Slot, State};
use base64::Engine;
use host::{Counters, Offered};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use saved::Saved;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tailcat::Server;
use tailsend_core::Entry;
use tailsend_core::bridge::Traffic;
use tokio::runtime::Runtime;

pub const KEEP_OPEN: &str = "Links work until you stop them or their time is up. You can lock the phone, close TailSend, even restart.";

struct Android {
    vm: JavaVM,
    bridge: GlobalRef,
    folder: PathBuf,
}

static ANDROID: OnceLock<Android> = OnceLock::new();
static DATA: LazyLock<Mutex<Data>> = LazyLock::new(Mutex::default);
static RUNTIME: LazyLock<Runtime> =
    LazyLock::new(|| Runtime::new().expect("threads are available"));
static BACK: AtomicU32 = AtomicU32::new(0);
static DEPTH: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Data {
    state: State,
    /// In step with the files of the draft.
    drafted: Vec<Offered>,
    /// What serves each share.
    live: HashMap<u64, Live>,
    next_key: u64,
}

struct Live {
    saved: Arc<Saved>,
    files: Arc<Vec<Offered>>,
    counters: Arc<Counters>,
    server: Option<Server>,
    /// Counts openings, so that one overtaken by a retry or a stop throws its result away.
    turn: u64,
}

fn data() -> MutexGuard<'static, Data> {
    DATA.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn change<T>(update: impl FnOnce(&mut Data) -> T) -> T {
    let mut data = data();
    let result = update(&mut data);
    data.state.revision += 1;
    result
}

fn folder() -> Option<&'static PathBuf> {
    ANDROID.get().map(|android| &android.folder)
}

pub fn state() -> State {
    data().state.clone()
}

pub fn revision() -> u64 {
    let mut data = data();
    let Data { state, live, .. } = &mut *data;
    let mut changed = false;
    for share in &mut state.shares {
        let traffic = live
            .get(&share.id)
            .map_or(Traffic::default(), |live| live.counters.read());
        changed |= traffic != share.traffic;
        share.traffic = traffic;
    }
    state.revision += u64::from(changed);
    state.revision
}

pub fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as u64)
}

pub async fn sleep(time: Duration) {
    tokio::time::sleep(time).await
}

pub fn introduced() -> bool {
    folder().is_some_and(|folder| folder.join("introduced").exists())
}

pub fn set_introduced() {
    if let Some(folder) = folder() {
        // Losing this only shows the introduction once more.
        let _ = std::fs::write(folder.join("introduced"), "");
    }
}

pub fn can_install() -> bool {
    false
}

pub fn can_share() -> bool {
    true
}

pub fn went_forward() {
    DEPTH.fetch_add(1, Ordering::Relaxed);
}

pub fn go_back() {
    BACK.fetch_add(1, Ordering::Relaxed);
}

/// Whether back was pressed since the last question.
pub fn take_back() -> bool {
    let one_less = |n: u32| n.checked_sub(1);
    let pressed = BACK
        .try_update(Ordering::Relaxed, Ordering::Relaxed, one_less)
        .is_ok();
    if pressed {
        let _ = DEPTH.try_update(Ordering::Relaxed, Ordering::Relaxed, one_less);
    }
    pressed
}

/// Calls a method of the Kotlin `Bridge` that returns nothing.
fn call(name: &str, text: Option<&str>) {
    let result = with_bridge(|env, class| match text {
        Some(text) => {
            let text = env.new_string(text)?;
            let arguments = [JValue::from(&text)];
            env.call_static_method(class, name, "(Ljava/lang/String;)V", &arguments)
                .map(drop)
        }
        None => env.call_static_method(class, name, "()V", &[]).map(drop),
    });
    if let Some(Err(error)) = result {
        eprintln!("calling {name}: {error}");
    }
}

fn with_bridge<T>(
    action: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<T>,
) -> Option<jni::errors::Result<T>> {
    let android = ANDROID.get()?;
    Some(android.vm.attach_current_thread().and_then(|mut env| {
        // Threads of the runtime never return to Java, which is what frees references otherwise.
        env.with_local_frame(8, |env| {
            let result = action(env, <&JClass>::from(android.bridge.as_obj()));
            if env.exception_check()? {
                env.exception_describe()?;
                env.exception_clear()?;
            }
            result
        })
    }))
}

/// Opens a file that was chosen in an earlier run of the app.
fn reopen(uri: &str) -> Option<File> {
    let descriptor = with_bridge(|env, class| {
        let uri = env.new_string(uri)?;
        let arguments = [JValue::from(&uri)];
        env.call_static_method(class, "reopen", "(Ljava/lang/String;)I", &arguments)?
            .i()
    });
    let descriptor = descriptor?.ok().filter(|descriptor| *descriptor >= 0)?;
    // SAFETY: Kotlin detached this descriptor, so nothing else owns or closes it.
    Some(unsafe { File::from_raw_fd(descriptor) })
}

pub fn pick() {
    call("pick", None);
}

pub fn pick_picture(slot: Slot) {
    match slot {
        Slot::Cover => call("pickCover", None),
        Slot::Photo => call("pickPhoto", None),
    }
}

pub fn clear_picture(slot: Slot) {
    set_picture(slot, None);
}

fn set_picture(slot: Slot, picture: Option<Picture>) {
    let profile = change(|data| {
        data.state.set_picture(slot, picture);
        data.state.profile.clone()
    });
    if slot == Slot::Photo {
        saved::write_profile(&profile);
    }
}

pub fn set_name(name: &str) {
    let profile = change(|data| {
        data.state.profile.name = name.to_owned();
        data.state.profile.clone()
    });
    saved::write_profile(&profile);
}

pub fn copy(text: &str) {
    call("copy", Some(text));
}

pub fn share_link(link: &str) {
    call("shareLink", Some(link));
}

pub fn open_page(url: &str) {
    call("openPage", Some(url));
}

pub fn edit_draft(update: impl FnOnce(&mut Draft)) {
    change(|data| update(&mut data.state.draft));
}

pub fn remove(key: u64) {
    change(|data| {
        let files = &mut data.state.draft.files;
        if let Some(n) = files.iter().position(|file| file.key == key) {
            files.remove(n);
            data.drafted.remove(n);
        }
    });
}

/// Opens the draft as a share and returns its id.
pub fn start() -> u64 {
    let id = now_ms();
    let share = change(|data| {
        let share = std::mem::take(&mut data.state.draft).into_share(id);
        let files = std::mem::take(&mut data.drafted);
        let folder = share.folder(&data.state.profile);
        let saved = Saved::new(id, folder, &files);
        saved.write(&files);
        data.state.shares.insert(0, share);
        data.live.insert(id, Live::new(saved, files));
        id
    });
    // Android only lets a visible app start this, so it cannot wait for the link.
    call("startService", None);
    host::open(share, false);
    id
}

pub fn retry(id: u64) {
    host::open(id, false);
}

pub fn stop(id: u64) {
    let (live, unused) = change(|data| {
        data.state.shares.retain(|share| share.id != id);
        let live = data.live.remove(&id);
        let used = data.live.values().flat_map(|live| live.files.iter());
        let used: HashSet<&str> = used
            .chain(&data.drafted)
            .map(|file| file.uri.as_str())
            .collect();
        let files = live.iter().flat_map(|live| live.files.iter());
        let unused: Vec<String> = files
            .filter(|file| !used.contains(file.uri.as_str()))
            .map(|file| file.uri.clone())
            .collect();
        (live, unused)
    });
    saved::forget(id);
    // An app may only hold a few hundred of these permissions.
    unused.iter().for_each(|uri| call("release", Some(uri)));
    // Corrects the notification, or ends the service after the last share.
    call("refresh", None);
    if let Some(live) = live {
        RUNTIME.spawn(async move {
            if let Some(server) = live.server {
                server.close().await;
            }
            // Left alone, the record expires by itself.
            let _ = host::remove_link(&live.saved).await;
        });
    }
}

impl Live {
    fn new(saved: Saved, files: Vec<Offered>) -> Self {
        Self {
            saved: Arc::new(saved),
            files: Arc::new(files),
            counters: Arc::default(),
            server: None,
            turn: 0,
        }
    }
}

/// Brings back what an earlier run of the app was sharing.
fn restore() {
    let profile = saved::read_profile().unwrap_or_else(|| {
        let profile = Profile::invent();
        saved::write_profile(&profile);
        profile
    });
    let mut all = saved::read_all();
    all.retain(|saved| {
        let over = saved.folder.ends.is_some_and(|ends| ends <= now_ms());
        if over {
            saved::forget(saved.id);
        }
        !over
    });
    all.sort_by_key(|saved| std::cmp::Reverse(saved.id));
    change(|data| {
        data.state.profile = profile;
        // Listed at once, so that the service knows it has work, and served once the files open.
        data.state.shares = all.iter().map(Saved::share).collect();
    });
    if all.is_empty() {
        return;
    }
    RUNTIME.spawn_blocking(move || {
        // When the window came first, the service still has to start.
        call("startService", None);
        for mut saved in all {
            let id = saved.id;
            let files = saved.reopen_files();
            let share = saved.share();
            change(|data| {
                // It may have been stopped in the meantime.
                if let Some(shown) = data.state.shares.iter_mut().find(|share| share.id == id) {
                    *shown = share;
                    data.live.insert(id, Live::new(saved, files));
                }
            });
            host::open(id, true);
        }
    });
}

fn picture_of(jpeg: &[u8]) -> Picture {
    let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
    format!("{PICTURE}{data}").into()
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

/// Called first by whatever starts the process: the window or the service.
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
    if let Ok(android) = android
        && ANDROID.set(android).is_ok()
    {
        use_system_certificates();
        restore();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_picked(
    mut env: JNIEnv,
    _: JObject,
    uri: JString,
    descriptor: jint,
    name: JString,
    mime: JString,
    size: jlong,
    thumb: JByteArray,
) {
    // SAFETY: Kotlin detached this descriptor, so nothing else owns or closes it.
    let file = unsafe { File::from_raw_fd(descriptor) };
    let mut text = |text: &JString| env.get_string(text).map(String::from).unwrap_or_default();
    let (uri, name, mime) = (text(&uri), text(&name), text(&mime));
    let thumb = bytes(&env, &thumb);
    let preview = thumb.as_deref().map(picture_of);
    change(|data| {
        data.next_key += 1;
        data.state.draft.files.push(Picked {
            key: data.next_key,
            entry: Entry {
                name,
                size: size as u64,
                mime,
            },
            preview,
        });
        data.drafted.push(Offered { uri, file, thumb });
        data.state.draft.number_repeats();
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_pictured(
    env: JNIEnv,
    _: JObject,
    photo: jni::sys::jboolean,
    jpeg: JByteArray,
) {
    let slot = if photo != 0 { Slot::Photo } else { Slot::Cover };
    if let Some(jpeg) = bytes(&env, &jpeg) {
        set_picture(slot, Some(picture_of(&jpeg)));
    }
}

fn bytes(env: &JNIEnv, array: &JByteArray) -> Option<Vec<u8>> {
    if array.is_null() {
        return None;
    }
    env.convert_byte_array(array).ok()
}

/// How many shares the service has to keep alive.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_count(_: JNIEnv, _: JObject) -> jint {
    data().state.shares.len() as jint
}

/// The Stop button of the notification.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_stopAll(_: JNIEnv, _: JObject) {
    let ids: Vec<u64> = data().state.shares.iter().map(|share| share.id).collect();
    ids.into_iter().for_each(stop);
}

/// Returns whether a page was open that back leads out of.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_back(_: JNIEnv, _: JObject) -> jni::sys::jboolean {
    let inside = DEPTH.load(Ordering::Relaxed) > 0;
    if inside {
        go_back();
    }
    inside.into()
}
