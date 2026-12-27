use super::{Hosting, Picked, Share};
use js_sys::{Array, Function, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use tailsend_core::bridge::{FromWorker, ToWorker, Traffic};
use tailsend_core::{Entry, address_from_link, share_link as link_to, unique_names};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{File, HtmlInputElement, MessageEvent, Worker, WorkerOptions, WorkerType};

pub const KEEP_OPEN: &str = "The link works while this page is open and the screen is on. Close the page, or press Stop, and it ends.";
const INTRODUCED: &str = "tailsend-introduced";

type Listener = Box<dyn Fn(FromWorker, Option<JsValue>)>;

#[derive(Default)]
struct State {
    share: Share,
    files: Vec<File>,
    next_key: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static WORKER: Worker = start_worker();
    static GUEST: RefCell<Option<Listener>> = const { RefCell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static WAKE_LOCK: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

fn window() -> web_sys::Window {
    web_sys::window().expect("the page has a window")
}

fn change(update: impl FnOnce(&mut State)) {
    STATE.with_borrow_mut(|state| {
        update(state);
        state.share.revision += 1;
    });
}

pub fn share() -> Share {
    STATE.with_borrow(|state| state.share.clone())
}

pub fn revision() -> u64 {
    STATE.with_borrow(|state| state.share.revision)
}

pub async fn sleep(time: Duration) {
    gloo_timers::future::sleep(time).await
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

pub fn introduced() -> bool {
    storage().is_some_and(|store| store.get_item(INTRODUCED).ok().flatten().is_some())
}

pub fn set_introduced() {
    if let Some(store) = storage() {
        let _ = store.set_item(INTRODUCED, "1");
    }
}

pub fn is_apple_mobile() -> bool {
    let navigator = window().navigator();
    let agent = navigator.user_agent().unwrap_or_default();
    // An iPad introduces itself as a Mac, but no Mac has a touch screen.
    agent.contains("iPhone")
        || agent.contains("iPad")
        || (agent.contains("Macintosh") && navigator.max_touch_points() > 1)
}

pub fn can_install() -> bool {
    let installed = window()
        .match_media("(display-mode: standalone)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches());
    is_apple_mobile() && !installed
}

/// The address in the page's link. Following a different link reloads the page.
pub fn opened_address() -> Option<String> {
    let hash = window().location().hash().ok()?;
    address_from_link(&hash).map(str::to_owned)
}

fn start_worker() -> Worker {
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let worker =
        Worker::new_with_options("/net/worker.js", &options).expect("browsers have workers");
    let receive = Closure::<dyn Fn(MessageEvent)>::new(|event: MessageEvent| {
        let parts: Array = event.data().unchecked_into();
        let json = parts.shift().as_string().unwrap_or_default();
        if let Ok(message) = serde_json::from_str(&json) {
            receive(message, parts.iter().next());
        }
    });
    worker.set_onmessage(Some(receive.as_ref().unchecked_ref()));
    receive.forget();

    let leaving = Closure::<dyn Fn(web_sys::BeforeUnloadEvent)>::new(
        |event: web_sys::BeforeUnloadEvent| {
            let open = STATE.with_borrow(|s| matches!(s.share.hosting, Hosting::Open(_)));
            if open || BUSY.get() {
                event.prevent_default();
            }
        },
    );
    window().set_onbeforeunload(Some(leaving.as_ref().unchecked_ref()));
    leaving.forget();

    // Browsers drop the lock whenever the page is hidden.
    let shown = Closure::<dyn Fn()>::new(|| {
        if WAKE_LOCK.with_borrow(Option::is_some) {
            stay_awake(true);
        }
    });
    let _ = window()
        .document()
        .expect("the page has a document")
        .add_event_listener_with_callback("visibilitychange", shown.as_ref().unchecked_ref());
    shown.forget();
    worker
}

pub fn tell(message: ToWorker, beside: impl IntoIterator<Item = JsValue>) {
    let json = serde_json::to_string(&message).expect("bridge messages always serialize");
    let parts = Array::of1(&json.into());
    for value in beside {
        parts.push(&value);
    }
    WORKER.with(|worker| {
        if let Err(error) = worker.post_message(&parts) {
            web_sys::console::error_1(&error);
        }
    });
}

/// Hears everything the worker says about an opened share.
pub fn listen_as_guest(listener: Listener) {
    GUEST.set(Some(listener));
}

fn receive(message: FromWorker, beside: Option<JsValue>) {
    match message {
        FromWorker::Hosting(address) => change(|state| {
            // Stop may have been pressed while the link was being created.
            if state.share.hosting == Hosting::Opening {
                state.share.hosting = Hosting::Open(link_to(&address));
            }
        }),
        FromWorker::HostFailed(reason) => {
            stay_awake(false);
            change(|state| state.share.hosting = Hosting::Failed(reason));
        }
        FromWorker::Traffic(traffic) => change(|state| state.share.traffic = traffic),
        other => GUEST.with_borrow(|guest| {
            if let Some(guest) = guest {
                guest(other, beside);
            }
        }),
    }
}

/// Marks a transfer that closing the page would lose, and keeps the screen on for it.
pub fn set_busy(busy: bool) {
    BUSY.set(busy);
    stay_awake(busy);
}

fn stay_awake(awake: bool) {
    if !awake {
        if let Some(lock) = WAKE_LOCK.take()
            && let Ok(release) = Reflect::get(&lock, &"release".into())
            && let Some(release) = release.dyn_ref::<Function>()
        {
            let _ = release.call0(&lock);
        }
        return;
    }
    WAKE_LOCK.set(Some(JsValue::UNDEFINED));
    spawn_local(async {
        // Not every browser has wake locks, and a low battery refuses them.
        let lock = async {
            let navigator = window().navigator();
            let wake = Reflect::get(&navigator, &"wakeLock".into())?;
            let request: Function = Reflect::get(&wake, &"request".into())?.dyn_into()?;
            let promise: Promise = request.call1(&wake, &"screen".into())?.dyn_into()?;
            JsFuture::from(promise).await
        };
        if let Ok(lock) = lock.await {
            WAKE_LOCK.with_borrow_mut(|slot| {
                if slot.is_some() {
                    *slot = Some(lock);
                }
            });
        }
    });
}

pub fn pick() {
    let document = window().document().expect("the page has a document");
    let input: HtmlInputElement = document
        .create_element("input")
        .expect("input is an element")
        .unchecked_into();
    input.set_type("file");
    input.set_multiple(true);
    input.set_hidden(true);
    // Safari only reports a choice for an input that is in the page.
    let body = document.body().expect("the page has a body");
    let _ = body.append_child(&input);
    let chosen = input.clone();
    let on_change = Closure::once_into_js(move || {
        if let Some(files) = chosen.files() {
            add((0..files.length()).filter_map(|n| files.get(n)).collect());
        }
        chosen.remove();
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    let cancelled = input.clone();
    let on_cancel = Closure::once_into_js(move || cancelled.remove());
    let _ = input.add_event_listener_with_callback("cancel", on_cancel.unchecked_ref());
    input.click();
}

fn add(files: Vec<File>) {
    change(|state| {
        for file in files {
            let mime = file.type_();
            let preview = mime
                .starts_with("image/")
                .then(|| web_sys::Url::create_object_url_with_blob(&file).ok())
                .flatten()
                .map(Into::into);
            state.next_key += 1;
            state.share.files.push(Picked {
                key: state.next_key,
                entry: Entry {
                    name: file.name(),
                    size: file.size() as u64,
                    mime,
                },
                preview,
            });
            state.files.push(file);
        }
        rename(&mut state.share.files);
    });
}

fn rename(files: &mut [Picked]) {
    let names = unique_names(files.iter().map(|file| file.entry.name.clone()));
    for (file, name) in files.iter_mut().zip(names) {
        file.entry.name = name;
    }
}

pub fn remove(key: u64) {
    change(|state| {
        if let Some(n) = state.share.files.iter().position(|file| file.key == key) {
            state.files.remove(n);
            if let Some(url) = state.share.files.remove(n).preview {
                let _ = web_sys::Url::revoke_object_url(&url);
            }
        }
    });
}

pub fn start() {
    change(|state| state.share.hosting = Hosting::Opening);
    stay_awake(true);
    let (entries, files) = STATE.with_borrow(|state| {
        let entries = state.share.files.iter().map(|file| file.entry.clone());
        let files = state.files.iter().map(|file| file.clone().into());
        (entries.collect(), files.collect::<Vec<JsValue>>())
    });
    tell(ToWorker::Host(entries), files);
}

pub fn stop() {
    tell(ToWorker::StopHosting, []);
    stay_awake(false);
    change(|state| {
        state.share.hosting = Hosting::Closed;
        state.share.traffic = Traffic::default();
    });
}

pub fn copy(text: &str) {
    let _ = window().navigator().clipboard().write_text(text);
}

pub fn can_share() -> bool {
    Reflect::has(&window().navigator(), &"share".into()).unwrap_or(false)
}

pub fn share_link(link: &str) {
    let data = web_sys::ShareData::new();
    data.set_url(link);
    let _ = window().navigator().share_with_data(&data);
}
