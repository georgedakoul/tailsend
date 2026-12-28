//! The calls between Rust and Android. The other side is `Bridge` in `MainActivity.kt`.

use super::{DEPTH, Offered, Slot, add, data, go_back, picture_of, restore, set_picture, stop};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::fs::File;
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;

pub const KEEP_OPEN: &str = "Links work until you stop them or their time is up. You can lock the phone, close TailSend, even restart.";

struct Android {
    vm: JavaVM,
    bridge: GlobalRef,
    folder: PathBuf,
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

pub fn pick() {
    call("pick", None);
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
