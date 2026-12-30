//! The calls between Rust and Android. The other side is `Bridge` in `MainActivity.kt`.

use super::nearby::{noticed, signal_trouble};
use super::{
    DEPTH, Offered, RUNTIME, Slot, add, data, friends, go_back, open_link, picture_of, reminders,
    restore, set_picture, stop,
};
use crate::platform::Notice;
use crate::words::{self, k, t};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use tokio::sync::oneshot;

pub const KEEP_OPEN: &str = k(
    "Links work until you stop them or their time is up. You can lock the phone, close TailSend, even restart.",
);
pub const CAN_NOTIFY: bool = true;
/// Now and then Android starts the process only to look for news, and then nobody is received.
pub(super) const MEETS_AT_ONCE: bool = false;

struct Android {
    vm: JavaVM,
    bridge: GlobalRef,
    folder: PathBuf,
    languages: Vec<String>,
}

static ANDROID: OnceLock<Android> = OnceLock::new();

/// Where the app may keep things.
pub(super) fn folder() -> Option<&'static PathBuf> {
    ANDROID.get().map(|android| &android.folder)
}

pub fn can_install() -> bool {
    false
}

pub fn can_share() -> bool {
    true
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
pub(super) fn reopen(uri: &str) -> Option<File> {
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

/// Lets go of the permission to open a file again. An app may only hold a few hundred of them.
pub(super) fn release(uri: &str) {
    call("release", Some(uri));
}

/// Starts the service that keeps the process alive.
pub(super) fn keep_running() {
    call("startService", None);
}

/// Corrects the notification, or ends the service after the last share.
pub(super) fn shares_changed() {
    call("refresh", None);
}

/// The languages of the phone, the preferred one first.
pub fn languages() -> Vec<String> {
    let known = ANDROID.get().map(|android| android.languages.clone());
    known.unwrap_or_default()
}

/// Asks to show notifications at the moment they become useful, and plans to look for news.
pub(super) fn met_friends(first: bool) {
    if first {
        call("askToNotify", None);
    }
    settings_changed();
}

/// There is something to look for while a kind of news from friends is wanted.
pub(super) fn settings_changed() {
    let wanted = {
        let data = data();
        let quiet = &data.state.settings.quiet;
        let kinds = [Notice::Folders, Notice::Requests, Notice::TheirsEnds];
        !data.state.book.code.is_empty() && kinds.iter().any(|kind| !quiet.contains(kind))
    };
    call(if wanted { "planNews" } else { "forgetNews" }, None);
    // The notification of the open shares may have to change its language.
    shares_changed();
}

pub fn may_notify() -> bool {
    let answer =
        with_bridge(|env, class| env.call_static_method(class, "mayNotify", "()Z", &[])?.z());
    !matches!(answer, Some(Ok(false)))
}

/// Opens the page of the phone where notifications are allowed.
pub fn allow_notices() {
    call("allowNotices", None);
}

pub const CAN_WAIT: bool = false;
pub fn waits() -> bool {
    false
}
pub fn set_waiting(_: bool) {}

pub(super) fn show_notice(kind: Notice, title: &str, hint: &str) {
    // The phone has a switch for each of these too, by this name.
    let (channel, name) = match kind {
        Notice::Folders | Notice::Requests => ("friends", t("Friends")),
        Notice::MineEnds | Notice::TheirsEnds => ("ends", t("Folders that close soon")),
    };
    let result = with_bridge(|env, class| {
        let mut text = |text| env.new_string(text);
        let texts = [text(channel)?, text(name)?, text(title)?, text(hint)?];
        let arguments = texts.each_ref().map(|text| JValue::from(&**text));
        let kind = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V";
        env.call_static_method(class, "notify", kind, &arguments)
            .map(drop)
    });
    if let Some(Err(error)) = result {
        eprintln!("showing a notification: {error}");
    }
}

/// Creates a file under a free name. Returns it with its place, for [`keep`] or [`discard`].
pub(super) fn create(folder: Option<&str>, name: &str, mime: &str) -> Result<(File, String)> {
    let created = with_bridge(|env, class| {
        let arguments = [folder.unwrap_or_default(), name, mime];
        let [folder, name, mime] = [0, 1, 2].map(|n| env.new_string(arguments[n]));
        let (folder, name, mime) = (folder?, name?, mime?);
        let arguments = [
            JValue::from(&folder),
            JValue::from(&name),
            JValue::from(&mime),
        ];
        let kind = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;";
        let created = env.call_static_method(class, "create", kind, &arguments)?;
        let created = JString::from(created.l()?);
        env.get_string(&created).map(String::from)
    });
    // "descriptor place", or a message that starts with a dash.
    let created = created.and_then(|created| created.ok()).unwrap_or_default();
    match created.split_once(' ') {
        Some((descriptor, place)) if descriptor != "-" => {
            let descriptor = descriptor.parse().map_err(Error::other)?;
            // SAFETY: Kotlin detached this descriptor, so nothing else owns or closes it.
            Ok((unsafe { File::from_raw_fd(descriptor) }, place.to_owned()))
        }
        Some((_, reason)) => Err(Error::other(reason.to_owned())),
        None => Err(Error::other("the file could not be created")),
    }
}

pub(super) fn keep(place: &str) {
    call("keep", Some(place));
}

pub(super) fn discard(place: &str) {
    call("discard", Some(place));
}

static FOLDER: Mutex<Option<oneshot::Sender<String>>> = Mutex::new(None);

/// Asks for a folder to save in. `None` when the person changed their mind.
pub async fn pick_folder() -> Option<super::Destination> {
    let (answer, folder) = oneshot::channel();
    *FOLDER.lock().ok()? = Some(answer);
    call("pickFolder", None);
    let folder = folder.await.ok()?;
    (!folder.is_empty()).then_some(Some(folder))
}

pub(super) fn stop_signal() {
    call("stopSignal", None);
}

/// Sends a service number over Bluetooth and listens for those of others.
pub(super) async fn start_signal(service: [u8; 16]) -> std::result::Result<(), String> {
    let number: String = service.iter().map(|byte| format!("{byte:02x}")).collect();
    // Android first asks the person, and reports trouble through `signalTrouble`.
    call("startSignal", Some(&number));
    Ok(())
}

pub fn pick() {
    call("pick", None);
}

pub fn has_gallery() -> bool {
    true
}

/// Opens the photos and videos of the phone.
pub fn pick_media() {
    call("pickMedia", None);
}

pub fn pick_picture(slot: Slot) {
    match slot {
        Slot::Cover => call("pickCover", None),
        Slot::Photo => call("pickPhoto", None),
    }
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
    languages: JString,
) {
    let android = (|| {
        let class = env.get_object_class(&bridge)?;
        Ok::<_, jni::errors::Error>(Android {
            vm: env.get_java_vm()?,
            bridge: env.new_global_ref(class)?,
            folder: String::from(env.get_string(&folder)?).into(),
            languages: {
                let tags = String::from(env.get_string(&languages)?);
                tags.split(',').map(str::to_owned).collect()
            },
        })
    })();
    if let Ok(android) = android
        && ANDROID.set(android).is_ok()
    {
        use_system_certificates();
        // The window says so when it is there.
        friends::set_visible(false);
        restore(true);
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
    add(Offered { uri, file, thumb }, name, size as u64, mime);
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

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_visible(
    _: JNIEnv,
    _: JObject,
    visible: jni::sys::jboolean,
) {
    friends::set_visible(visible != 0);
}

/// A TailSend link was opened anywhere on the phone.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_opened(mut env: JNIEnv, _: JObject, url: JString) {
    if let Ok(url) = env.get_string(&url) {
        open_link(&String::from(url));
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_folderPicked(
    mut env: JNIEnv,
    _: JObject,
    folder: JString,
) {
    let folder = env.get_string(&folder).map(String::from);
    if let Ok(mut answer) = FOLDER.lock()
        && let Some(answer) = answer.take()
    {
        let _ = answer.send(folder.unwrap_or_default());
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_noticed(
    env: JNIEnv,
    _: JObject,
    number: JByteArray,
) {
    if let Some(Ok(number)) = bytes(&env, &number).map(<[u8; 16]>::try_from) {
        noticed(number);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_signalTrouble(
    mut env: JNIEnv,
    _: JObject,
    reason: JString,
) {
    if let Ok(reason) = env.get_string(&reason) {
        signal_trouble(&String::from(reason));
    }
}

/// A text in the language of the app, for what Kotlin shows by itself.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_say(
    mut env: JNIEnv,
    _: JObject,
    text: JString,
    n: jint,
) -> jni::sys::jstring {
    let text = env.get_string(&text).map(String::from).unwrap_or_default();
    let said = env.new_string(words::say(&text, n.max(0) as usize));
    said.map_or(std::ptr::null_mut(), JString::into_raw)
}

/// Looks for news from friends and returns when that is done. Android calls it on its own thread.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dioxus_main_Bridge_lookForNews(_: JNIEnv, _: JObject) {
    RUNTIME.block_on(friends::look_for_news());
    reminders::look();
}
