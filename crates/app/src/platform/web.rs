use super::{Draft, Heard, Hosting, Picked, Picture, Profile, Share, Slot, State};
use crate::words::k;
use js_sys::{Array, Function, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use tailsend_core::bridge::{FromWorker, ToWorker};
use tailsend_core::friends::{Book, Change};
use tailsend_core::visits::Visits;
use tailsend_core::{APP_SCHEME, Entry, Folder, Link};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, CanvasRenderingContext2d, File, HtmlAnchorElement, HtmlCanvasElement, HtmlInputElement,
    ImageBitmap, MessageEvent, Worker, WorkerOptions, WorkerType,
};

pub const KEEP_OPEN: &str =
    k("Your links work while this page is open and the screen is on. Close the page and they end.");
const SETTINGS: &str = "tailsend-settings";
/// A page hears nothing once it is closed, and an open one shows everything itself.
pub const CAN_NOTIFY: bool = false;
const INTRODUCED: &str = "tailsend-introduced";
const NAME: &str = "tailsend-name";
const PHOTO: &str = "tailsend-photo";
const FRIENDS: &str = "tailsend-friends";
const VISITS: &str = "tailsend-visits";
/// Opening a larger picture would cost more waiting than looking at it is worth.
pub const VIEW_LIMIT: u64 = 60_000_000;
/// Browsers may not send Bluetooth signals.
pub const CAN_FIND_NEARBY: bool = false;
pub const CAN_WAIT: bool = false;
const PICTURE_SIDE: f64 = 360.0;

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
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
    /// Files waiting for the share sheet, which only a tap may open.
    static WAITING: RefCell<Vec<File>> = const { RefCell::new(Vec::new()) };
    /// The link of the folder on show.
    static VISITING: RefCell<Option<Link>> = const { RefCell::new(None) };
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
    let book = read(FRIENDS).and_then(|json| serde_json::from_str(&json).ok());
    let mut book: Book = book.unwrap_or_default();
    book.me = profile.person();
    // Shares end with their page, and so do the invitations to them.
    book.mine.clear();
    data.state.book = book;
    data.state.profile = profile;
    let settings = read(SETTINGS).and_then(|json| serde_json::from_str(&json).ok());
    data.state.settings = settings.unwrap_or_default();
    data.state.visits = read_visits();
    data
}

fn read_visits() -> Visits {
    let json = storage().and_then(|store| store.get_item(VISITS).ok().flatten());
    json.and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Starts from what is stored, because another tab may have opened a folder meanwhile.
fn change_visits(update: impl FnOnce(&mut Visits)) {
    let before = read_visits();
    let mut visits = before.clone();
    update(&mut visits);
    if visits != before {
        let json = serde_json::to_string(&visits).expect("plain data always serializes");
        remember(VISITS, &json);
    }
    if DATA.with_borrow(|data| data.state.visits != visits) {
        change(|data| data.state.visits = visits);
    }
}

pub fn forget_visit(link: &str) {
    change_visits(|visits| visits.remove(link));
}

/// Takes the folders off the list whose sender stopped sharing or whose time is up.
pub fn check_visits() {
    change_visits(|visits| visits.expire(now_ms()));
    for link in state().visits.links() {
        tell(ToWorker::Check(link), []);
    }
}

fn opened(folder: &Folder) {
    let Some(link) = VISITING.with_borrow(Clone::clone) else {
        return;
    };
    // What a friend offers is listed already, for as long as they offer it.
    if !DATA.with_borrow(|data| data.state.book.has_folder(&link.url())) {
        change_visits(|visits| visits.opened(&link, folder, now_ms()));
    }
}

/// Gives the folder on show the picture of a file in it, if it has none of its own.
async fn cover(picture: Blob) {
    let Some(link) = VISITING.with_borrow(Clone::clone) else {
        return;
    };
    if DATA.with_borrow(|data| data.state.visits.lacks_cover(&link))
        && let Some(picture) = super::base64(&shrink(&picture).await.ok())
    {
        change_visits(|visits| visits.cover(&link, &picture));
    }
}

fn is_hosting() -> bool {
    DATA.with_borrow(|data| data.state.shares.iter().any(Share::is_live))
}

fn change(update: impl FnOnce(&mut Data)) {
    DATA.with_borrow_mut(|data| {
        update(data);
        data.state.revision += 1;
    });
    let hosting = is_hosting();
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
            let open = is_hosting();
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

fn tell(message: ToWorker, beside: impl IntoIterator<Item = JsValue>) {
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

fn receive(message: FromWorker, beside: Option<JsValue>) {
    match message {
        FromWorker::Hosting { id, link } => {
            change_share(id, |share| share.hosting = Hosting::Open(link));
            spawn_local(offer(id));
        }
        FromWorker::HostFailed { id, reason } => {
            change_share(id, |share| share.hosting = Hosting::Failed(reason));
        }
        FromWorker::Traffic { id, traffic } => change_share(id, |share| share.traffic = traffic),
        FromWorker::HostEnded(id) => {
            change_share(id, |share| share.hosting = Hosting::Ended);
            change_book(Change::Pause(id));
        }
        FromWorker::Book(book) => {
            if let Ok(json) = serde_json::to_string(&book.for_storage()) {
                remember(FRIENDS, &json);
            }
            change(|data| data.state.book = book);
        }
        FromWorker::BookBusy => change(|data| data.state.book_busy = true),
        FromWorker::Looked { code, card } => change(|data| data.state.looked = Some((code, card))),
        FromWorker::Checked { link, found } => {
            change_visits(|visits| visits.found(&link, found, now_ms()));
        }
        FromWorker::Files(folder) => {
            opened(&folder);
            tell_page(Heard::Folder(folder));
        }
        FromWorker::Unreachable => tell_page(Heard::Unreachable),
        FromWorker::Thumb(id) => {
            if let Some(Ok(picture)) = beside.clone().map(JsCast::dyn_into) {
                spawn_local(cover(picture));
            }
            if let Some(url) = address_of(beside) {
                tell_page(Heard::Thumb(id, url));
            }
        }
        FromWorker::View(id) => {
            if let Some(url) = address_of(beside) {
                tell_page(Heard::Picture(id, url));
            }
        }
        FromWorker::Progress { id, bytes } => tell_page(Heard::Progress { id, bytes }),
        FromWorker::Saved(id) => {
            if let Some(file) = beside.and_then(|file| file.dyn_into::<File>().ok()) {
                if is_apple_mobile() {
                    WAITING.with_borrow_mut(|waiting| waiting.push(file));
                } else {
                    download(&file);
                }
            }
            tell_page(Heard::Saved(id));
        }
        FromWorker::SaveFailed { id, reason } => tell_page(Heard::SaveFailed { id, reason }),
        FromWorker::SaveEnded => {
            set_busy(false);
            tell_page(Heard::SaveEnded);
        }
    }
}

fn tell_page(heard: Heard) {
    HEARD.with_borrow_mut(|all| all.push(heard));
}

fn address_of(blob: Option<JsValue>) -> Option<String> {
    let blob: Blob = blob?.dyn_into().ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
}

/// What happened in the opened folder since the last question.
pub fn heard() -> Vec<Heard> {
    HEARD.take()
}

pub fn open_folder(link: &Link) {
    HEARD.take();
    WAITING.take();
    VISITING.set(Some(link.clone()));
    tell(ToWorker::Open(link.url()), []);
}

pub fn leave_folder() {
    VISITING.take();
    tell(ToWorker::Leave, []);
    set_busy(false);
}

pub fn want_thumb(id: usize) {
    tell(ToWorker::Thumb(id), []);
}

pub fn want_picture(id: usize) {
    tell(ToWorker::View(id), []);
}

pub fn forget_picture(url: &str) {
    let _ = web_sys::Url::revoke_object_url(url);
}

/// Where saved files go. `None` is Downloads, or the share sheet on an iPhone.
pub type Destination = Option<JsValue>;

pub fn save(ids: Vec<usize>, to: Destination) {
    WAITING.take();
    set_busy(true);
    tell(ToWorker::Save(ids), to);
}

pub fn cancel_save() {
    tell(ToWorker::CancelSave, []);
}

/// How many files wait for the person to say where they go.
pub fn files_waiting() -> usize {
    WAITING.with_borrow(Vec::len)
}

/// Opens the share sheet with the waiting files.
pub fn hand_over_files() {
    let files: Array = WAITING.with_borrow(|waiting| waiting.iter().collect());
    let data = web_sys::ShareData::new();
    data.set_files(&files);
    let sharing = window().navigator().share_with_data(&data);
    spawn_local(async move {
        // Files stay ready when the sheet is dismissed, so that another try costs nothing.
        if JsFuture::from(sharing).await.is_ok() {
            WAITING.take();
            change(|_| ());
        }
    });
}

fn download(file: &File) {
    let Ok(url) = web_sys::Url::create_object_url_with_blob(file) else {
        return;
    };
    let document = window().document().expect("the page has a document");
    let link: HtmlAnchorElement = document
        .create_element("a")
        .expect("a is an element")
        .unchecked_into();
    link.set_href(&url);
    link.set_download(&file.name());
    link.click();
    // The browser copies the file after the click, and gives no sign when it is done.
    spawn_local(async move {
        sleep(Duration::from_secs(600)).await;
        let _ = web_sys::Url::revoke_object_url(&url);
    });
}

pub fn can_pick_folder() -> bool {
    Reflect::has(&window(), &"showDirectoryPicker".into()).unwrap_or(false)
}

/// Asks for a folder to save in. `None` when the person changed their mind.
pub async fn pick_folder() -> Option<Destination> {
    let folder = async {
        let picker = Reflect::get(&window(), &"showDirectoryPicker".into())?;
        let picker: Function = picker.dyn_into()?;
        let options = js_sys::Object::new();
        Reflect::set(&options, &"mode".into(), &"readwrite".into())?;
        let promise: Promise = picker.call1(&window(), &options)?.dyn_into()?;
        JsFuture::from(promise).await
    };
    Some(Some(folder.await.ok()?))
}

/// Starts talking with friends, and gives the person a code the first time.
pub fn meet() {
    thread_local!(static STARTED: Cell<bool> = const { Cell::new(false) });
    if !STARTED.replace(true) {
        let State {
            mut book,
            profile,
            shares,
            ..
        } = state();
        book.me = profile.person();
        tell(ToWorker::Meet(book), []);
        // Friends may be invited to shares that were open before.
        for share in shares {
            spawn_local(offer(share.id));
        }
    }
}

/// Continues with the friends of an earlier visit.
pub fn meet_again() {
    if DATA.with_borrow(|data| !data.state.book.code.is_empty()) {
        meet();
    }
}

pub fn change_book(change: Change) {
    // The other tab has the book, and this one would only overwrite it.
    if DATA.with_borrow(|data| data.state.book_busy) {
        return;
    }
    tell(ToWorker::Change(change), []);
}

/// Asks who is behind a code. The answer appears in the state.
pub fn look(code: String) {
    meet();
    change(|data| data.state.looked = None);
    tell(ToWorker::Look(code), []);
}

pub fn set_nearby(_: bool) {}

/// A friend's link opened with the page, once. Links to shares have a page of their own.
pub fn take_opened() -> Option<Link> {
    let link = opened_link().filter(|link| matches!(link, Link::Person(_)))?;
    if let Ok(history) = window().history() {
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some("/"));
    }
    Some(link)
}

/// Marks a transfer that closing the page would lose, and keeps the screen on for it.
fn set_busy(busy: bool) {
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

/// A phone shows its photos for these kinds of files, and a file browser for others.
pub fn pick_media() {
    choose("image/*,video/*", true, add);
}

pub fn waits() -> bool {
    false
}

pub fn may_notify() -> bool {
    true
}

pub fn allow_notices() {}

pub fn change_settings(update: impl FnOnce(&mut super::Settings)) {
    change(|data| update(&mut data.state.settings));
    let settings = serde_json::to_string(&state().settings);
    remember(SETTINGS, &settings.expect("settings always serialize"));
}

/// The languages of the browser, the preferred one first.
pub fn languages() -> Vec<String> {
    let tags = window().navigator().languages();
    tags.iter().filter_map(|tag| tag.as_string()).collect()
}

pub fn set_page_language(code: &str) {
    let page = window().document().and_then(|page| page.document_element());
    if let Some(page) = page {
        let _ = page.set_attribute("lang", code);
    }
}

pub fn set_waiting(_: bool) {}

pub fn has_gallery() -> bool {
    let touch = window().match_media("(pointer: coarse)").ok().flatten();
    touch.is_some_and(|query| query.matches())
}

/// Whether an installed app could take over from this page. On an iPhone the page is the app.
pub fn may_have_app() -> bool {
    !is_apple_mobile()
}

/// Hands a link to the installed app. A page cannot find out whether there is one.
pub fn open_in_app(link: &Link) {
    let agent = window().navigator().user_agent().unwrap_or_default();
    let url = if agent.contains("Android") {
        // Without the fallback, a phone that lacks the app would be sent to the Play Store.
        let page = js_sys::encode_uri_component(&link.url());
        format!(
            "intent://open/{}#Intent;scheme={APP_SCHEME};package=dev.koulouris.tailsend;S.browser_fallback_url={page};end",
            link.fragment()
        )
    } else {
        link.app_url()
    };
    let _ = window().location().set_href(&url);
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
    if slot == Slot::Photo {
        profile_changed();
    }
}

async fn shrink(file: &Blob) -> Result<Picture, JsValue> {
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
    profile_changed();
}

fn profile_changed() {
    change_book(Change::Me(state().profile.person()));
}

/// Tells the invited friends about a share that now has a link.
async fn offer(id: u64) {
    let share = |data: &Data| {
        data.state
            .shares
            .iter()
            .find(|share| share.id == id)
            .cloned()
    };
    let Some(share) = DATA.with_borrow(share) else {
        return;
    };
    let Some(mut offer) = share.offer() else {
        return;
    };
    if offer.cover.is_none() {
        // The previews of a browser live in the page, so a friend needs one made for them.
        let is_picture = |file: &&File| file.type_().starts_with("image/");
        let first = |data: &Data| data.offered.get(&id)?.iter().find(is_picture).cloned();
        if let Some(first) = DATA.with_borrow(first) {
            offer.cover = super::base64(&shrink(&first).await.ok());
        }
    }
    change_book(Change::Offer(offer));
}

/// Opens the draft as a share and returns its id.
pub fn start() -> u64 {
    let id = now_ms();
    let mut invited = Vec::new();
    change(|data| {
        let mut draft = std::mem::take(&mut data.state.draft);
        invited = std::mem::take(&mut draft.friends);
        data.state.shares.insert(0, draft.into_share(id));
        data.offered.insert(id, std::mem::take(&mut data.drafted));
    });
    for code in invited {
        change_book(Change::Invite {
            id,
            code,
            invited: true,
        });
    }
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

/// Opens a share again under the same link.
pub fn open_again(id: u64, days: Option<u64>) {
    let now = now_ms();
    change_share(id, |share| {
        share.ends = super::end_of(days, now);
        share.opened = now;
    });
    retry(id);
}

pub fn stop(id: u64) {
    tell(ToWorker::StopHosting(id), []);
    change_book(Change::Close(id));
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
