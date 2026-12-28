use super::{Draft, Hosting, Picked, Picture, Profile, Share, Slot, State};
use js_sys::{Array, Function, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use tailsend_core::bridge::{FromWorker, ToWorker};
use tailsend_core::{Entry, Link};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    CanvasRenderingContext2d, File, HtmlCanvasElement, HtmlInputElement, ImageBitmap, MessageEvent,
    Worker, WorkerOptions, WorkerType,
};

pub const KEEP_OPEN: &str =
    "Your links work while this page is open and the screen is on. Close the page and they end.";
const INTRODUCED: &str = "tailsend-introduced";
const NAME: &str = "tailsend-name";
const PHOTO: &str = "tailsend-photo";
const PICTURE_SIDE: f64 = 360.0;

type Listener = Box<dyn Fn(FromWorker, Option<JsValue>)>;

#[derive(Default)]
struct Data {
    state: State,
    /// In step with the files of the draft.
    drafted: Vec<File>,
    /// The files of each share, kept for another try.
    offered: HashMap<u64, Vec<File>>,
    next_key: u64,
}

thread_local! {
    static DATA: RefCell<Data> = RefCell::new(remembered());
    static WORKER: Worker = start_worker();
    static GUEST: RefCell<Option<Listener>> = const { RefCell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static BACK: Cell<u32> = const { Cell::new(0) };
    static WAKE_LOCK: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

fn window() -> web_sys::Window {
    web_sys::window().expect("the page has a window")
}

fn remembered() -> Data {
    let read = |key| storage()?.get_item(key).ok().flatten();
    let mut profile = Profile::invent();
    match read(NAME) {
        Some(name) => profile.name = name,
        None => remember(NAME, &profile.name),
    }
    profile.photo = read(PHOTO).map(Into::into);
    let mut data = Data::default();
    data.state.profile = profile;
    data
}

fn change(update: impl FnOnce(&mut Data)) {
    DATA.with_borrow_mut(|data| {
        update(data);
        data.state.revision += 1;
    });
    let hosting = DATA.with_borrow(|data| !data.state.shares.is_empty());
    let awake = WAKE_LOCK.with_borrow(Option::is_some);
    if awake != (hosting || BUSY.get()) {
        stay_awake(!awake);
    }
}

fn change_share(id: u64, update: impl FnOnce(&mut Share)) {
    change(|data| {
        // It may have been stopped in the meantime.
        if let Some(share) = data.state.shares.iter_mut().find(|share| share.id == id) {
            update(share);
        }
    });
}

pub fn state() -> State {
    DATA.with_borrow(|data| data.state.clone())
}

pub fn revision() -> u64 {
    DATA.with_borrow(|data| data.state.revision)
}

pub fn now_ms() -> u64 {
    js_sys::Date::now() as u64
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
    remember(INTRODUCED, "1");
}

fn remember(key: &str, value: &str) {
    // Private windows may refuse, and then this visit simply starts fresh next time.
    if let Some(store) = storage() {
        let _ = store.set_item(key, value);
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

/// The link this page was opened with, if it leads to a share.
pub fn opened_link() -> Option<Link> {
    Link::parse(&window().location().hash().ok()?)
}

/// Listens for the browser's own back button, and for a link pasted over the current one.
fn watch_history() {
    let on_back = Closure::<dyn Fn()>::new(|| BACK.set(BACK.get() + 1));
    window().set_onpopstate(Some(on_back.as_ref().unchecked_ref()));
    on_back.forget();
    let on_link = Closure::<dyn Fn()>::new(|| {
        if opened_link().is_some() {
            let _ = window().location().reload();
        }
    });
    window().set_onhashchange(Some(on_link.as_ref().unchecked_ref()));
    on_link.forget();
}

/// Tells the browser that a page was opened, so that its back button returns from it.
pub fn went_forward() {
    thread_local!(static WATCHING: () = watch_history());
    WATCHING.with(|()| ());
    if let Ok(history) = window().history() {
        let _ = history.push_state_with_url(&JsValue::NULL, "", None);
    }
}

pub fn go_back() {
    if let Ok(history) = window().history() {
        let _ = history.back();
    }
}

/// Whether back was pressed since the last question.
pub fn take_back() -> bool {
    let waiting = BACK.get();
    BACK.set(waiting.saturating_sub(1));
    waiting > 0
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

    let leaving =
        Closure::<dyn Fn(web_sys::BeforeUnloadEvent)>::new(|event: web_sys::BeforeUnloadEvent| {
            let open = DATA.with_borrow(|data| !data.state.shares.is_empty());
            if open || BUSY.get() {
                event.prevent_default();
            }
        });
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
        FromWorker::Hosting { id, link } => {
            change_share(id, |share| share.hosting = Hosting::Open(link));
        }
        FromWorker::HostFailed { id, reason } => {
            change_share(id, |share| share.hosting = Hosting::Failed(reason));
        }
        FromWorker::Traffic { id, traffic } => change_share(id, |share| share.traffic = traffic),
        FromWorker::HostEnded(id) => stop(id),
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
    change(|_| ());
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
    choose("", true, add);
}

pub fn pick_picture(slot: Slot) {
    choose("image/*", false, move |files| {
        spawn_local(async move {
            let Some(file) = files.first() else { return };
            match shrink(file).await {
                Ok(picture) => set_picture(slot, Some(picture)),
                Err(error) => web_sys::console::warn_2(&"not a picture".into(), &error),
            }
        });
    });
}

pub fn clear_picture(slot: Slot) {
    set_picture(slot, None);
}

fn set_picture(slot: Slot, picture: Option<Picture>) {
    if slot == Slot::Photo {
        match &picture {
            Some(picture) => remember(PHOTO, picture),
            None => drop(storage().map(|store| store.remove_item(PHOTO))),
        }
    }
    change(|data| data.state.set_picture(slot, picture));
}

async fn shrink(file: &File) -> Result<Picture, JsValue> {
    let bitmap = window().create_image_bitmap_with_blob(file)?;
    let bitmap: ImageBitmap = JsFuture::from(bitmap).await?.unchecked_into();
    let (width, height) = (bitmap.width() as f64, bitmap.height() as f64);
    let scale = (PICTURE_SIDE / width.min(height)).min(1.0);
    // A very long picture keeps its middle, which is all a square shows of it.
    let side = (width.min(height) * scale).max(1.0);
    let document = window().document().ok_or("no document")?;
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.unchecked_into();
    canvas.set_width(side as u32);
    canvas.set_height(side as u32);
    let context = canvas.get_context("2d")?.ok_or("no canvas")?;
    let context: CanvasRenderingContext2d = context.unchecked_into();
    context.set_fill_style_str("#fff");
    context.fill_rect(0.0, 0.0, side, side);
    let (width, height) = (width * scale, height * scale);
    context.draw_image_with_image_bitmap_and_dw_and_dh(
        &bitmap,
        (side - width) / 2.0,
        (side - height) / 2.0,
        width,
        height,
    )?;
    bitmap.close();
    let picture = canvas.to_data_url_with_type_and_encoder_options("image/jpeg", &0.82.into())?;
    Ok(picture.into())
}

fn choose(accept: &str, multiple: bool, chosen: impl FnOnce(Vec<File>) + 'static) {
    let document = window().document().expect("the page has a document");
    let input: HtmlInputElement = document
        .create_element("input")
        .expect("input is an element")
        .unchecked_into();
    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(multiple);
    input.set_hidden(true);
    // Safari only reports a choice for an input that is in the page.
    let body = document.body().expect("the page has a body");
    let _ = body.append_child(&input);
    let source = input.clone();
    let on_change = Closure::once_into_js(move || {
        if let Some(files) = source.files() {
            chosen((0..files.length()).filter_map(|n| files.get(n)).collect());
        }
        source.remove();
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    let cancelled = input.clone();
    let on_cancel = Closure::once_into_js(move || cancelled.remove());
    let _ = input.add_event_listener_with_callback("cancel", on_cancel.unchecked_ref());
    input.click();
}

fn add(files: Vec<File>) {
    change(|data| {
        for file in files {
            let mime = file.type_();
            let preview = mime
                .starts_with("image/")
                .then(|| web_sys::Url::create_object_url_with_blob(&file).ok())
                .flatten()
                .map(Into::into);
            data.next_key += 1;
            data.state.draft.files.push(Picked {
                key: data.next_key,
                entry: Entry {
                    name: file.name(),
                    size: file.size() as u64,
                    mime,
                },
                preview,
            });
            data.drafted.push(file);
        }
        data.state.draft.number_repeats();
    });
}

pub fn edit_draft(update: impl FnOnce(&mut Draft)) {
    change(|data| update(&mut data.state.draft));
}

pub fn remove(key: u64) {
    change(|data| {
        let files = &mut data.state.draft.files;
        if let Some(n) = files.iter().position(|file| file.key == key) {
            data.drafted.remove(n);
            forget_preview(&files.remove(n));
        }
    });
}

fn forget_preview(file: &Picked) {
    if let Some(url) = &file.preview {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

pub fn set_name(name: &str) {
    remember(NAME, name);
    change(|data| data.state.profile.name = name.to_owned());
}

/// Opens the draft as a share and returns its id.
pub fn start() -> u64 {
    let id = now_ms();
    change(|data| {
        let share = std::mem::take(&mut data.state.draft).into_share(id);
        data.state.shares.insert(0, share);
        data.offered.insert(id, std::mem::take(&mut data.drafted));
    });
    retry(id);
    id
}

pub fn retry(id: u64) {
    change_share(id, |share| share.hosting = Hosting::Opening);
    let offer = DATA.with_borrow(|data| {
        let share = data.state.shares.iter().find(|share| share.id == id)?;
        let files = data.offered.get(&id)?.iter().cloned();
        let files: Vec<JsValue> = files.map(Into::into).collect();
        Some((share.folder(&data.state.profile), files))
    });
    if let Some((folder, files)) = offer {
        tell(ToWorker::Host { id, folder }, files);
    }
}

pub fn stop(id: u64) {
    tell(ToWorker::StopHosting(id), []);
    change(|data| {
        data.offered.remove(&id);
        data.state.shares.retain(|share| {
            if share.id == id {
                share.files.iter().for_each(forget_preview);
            }
            share.id != id
        });
    });
}

pub fn open_page(url: &str) {
    let _ = window().open_with_url_and_target_and_features(url, "_blank", "noopener");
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
