use crate::format;
use crate::platform::{self, is_apple_mobile, listen_as_guest, set_busy, tell};
use crate::widgets::{Avatar, FolderPicture, Mark, Preview};
use dioxus::prelude::*;
use js_sys::{Array, Function, Promise, Reflect};
use std::collections::{BTreeSet, HashMap};
use tailsend_core::bridge::{FromWorker, ToWorker};
use tailsend_core::{Entry, Folder, display_name, picture_url, safe_name};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, HtmlAnchorElement, Url};

/// Opening a larger picture would cost more waiting than looking at it is worth.
const VIEW_LIMIT: u64 = 60_000_000;

#[derive(Clone, PartialEq)]
enum Contact {
    Connecting,
    Connected,
    Unreachable,
}

#[derive(Clone, Default, PartialEq)]
struct Saving {
    ids: Vec<usize>,
    /// Bytes that arrived, by file.
    bytes: HashMap<usize, u64>,
    done: usize,
    failed: Vec<(usize, String)>,
    started: f64,
    running: bool,
    to_folder: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Visit {
    contact: Signal<Contact>,
    files: Signal<Vec<Entry>>,
    /// The folder without its files.
    about: Signal<Folder>,
    thumbs: Signal<HashMap<usize, String>>,
    chosen: Signal<BTreeSet<usize>>,
    saving: Signal<Option<Saving>>,
    /// Files waiting for the share sheet, which only a tap may open.
    waiting: Signal<Vec<File>>,
    viewing: Signal<Option<usize>>,
    picture: Signal<Option<(usize, String)>>,
}

#[component]
pub fn Receive(link: String) -> Element {
    let visit = Visit {
        contact: use_signal(|| Contact::Connecting),
        files: use_signal(Vec::new),
        about: use_signal(Folder::default),
        thumbs: use_signal(HashMap::new),
        chosen: use_signal(BTreeSet::new),
        saving: use_signal(|| None),
        waiting: use_signal(Vec::new),
        viewing: use_signal(|| None),
        picture: use_signal(|| None),
    };
    let open = {
        let link = link.clone();
        move || {
            let mut contact = visit.contact;
            contact.set(Contact::Connecting);
            tell(ToWorker::Open(link.clone()), []);
        }
    };
    let retry = open.clone();
    use_hook(move || {
        // The worker calls from outside Dioxus, which needs the runtime to wake the interface.
        let runtime = dioxus::core::Runtime::current();
        let scope = dioxus::core::current_scope_id();
        listen_as_guest(Box::new(move |message, beside| {
            runtime.in_scope(scope, || visit.hear(message, beside));
        }));
        open();
    });
    let files = visit.files.read();
    rsx! {
        header { class: "bar",
            // A plain address leaves this share for the sender's side of the app.
            a { class: "brand", href: "/",
                Mark {}
                "TailSend"
            }
        }
        main {
            match &*visit.contact.read() {
                Contact::Connecting => rsx! {
                    section { class: "hero", "aria-live": "polite",
                        i { class: "spinner" }
                        h1 { "Connecting" }
                        p { class: "lead", "Reaching the sender's device." }
                    }
                },
                Contact::Unreachable => rsx! {
                    section { class: "hero", "aria-live": "polite",
                        h1 { "This share is not open" }
                        p { class: "lead",
                            "The sender closed it or their device is offline. Ask them to open TailSend, then try again."
                        }
                        button { class: "primary big", onclick: move |_| retry(), "Try again" }
                    }
                },
                Contact::Connected => rsx! {
                    Heading { visit }
                    ul { class: "grid",
                        for (id , entry) in files.iter().enumerate() {
                            Tile { key: "{id}", visit, id, entry: entry.clone() }
                        }
                    }
                    Dock { visit }
                },
            }
        }
        if let Some(id) = *visit.viewing.read() {
            Viewer { visit, id }
        }
    }
}

impl Visit {
    fn hear(self, message: FromWorker, beside: Option<JsValue>) {
        let Self {
            mut contact,
            mut files,
            mut about,
            mut thumbs,
            mut saving,
            mut waiting,
            mut picture,
            ..
        } = self;
        let url = || {
            let blob: web_sys::Blob = beside.clone()?.dyn_into().ok()?;
            Url::create_object_url_with_blob(&blob).ok()
        };
        match message {
            FromWorker::Files(mut folder) => {
                let entries = std::mem::take(&mut folder.files);
                for (id, entry) in entries.iter().enumerate() {
                    if entry.mime.starts_with("image/") || entry.mime.starts_with("video/") {
                        tell(ToWorker::Thumb(id), []);
                    }
                }
                files.set(entries);
                about.set(folder);
                contact.set(Contact::Connected);
            }
            FromWorker::Unreachable => contact.set(Contact::Unreachable),
            FromWorker::Thumb(id) => {
                if let Some(url) = url() {
                    thumbs.write().insert(id, url);
                }
            }
            FromWorker::View(id) => {
                if let Some(url) = url()
                    && let Some((_, old)) = picture.replace(Some((id, url)))
                {
                    let _ = Url::revoke_object_url(&old);
                }
            }
            FromWorker::Progress { id, bytes } => {
                if let Some(saving) = &mut *saving.write() {
                    saving.bytes.insert(id, bytes);
                }
            }
            FromWorker::Saved(id) => {
                let size = files.read().get(id).map_or(0, |entry| entry.size);
                if let Some(saving) = &mut *saving.write() {
                    saving.done += 1;
                    saving.bytes.insert(id, size);
                }
                if let Some(file) = beside.and_then(|file| file.dyn_into::<File>().ok()) {
                    if is_apple_mobile() {
                        waiting.write().push(file);
                    } else {
                        download(&file);
                    }
                }
            }
            FromWorker::SaveFailed { id, reason } => {
                if let Some(saving) = &mut *saving.write() {
                    saving.failed.push((id, reason));
                }
            }
            FromWorker::SaveEnded => {
                set_busy(false);
                if let Some(saving) = &mut *saving.write() {
                    saving.running = false;
                }
            }
            _ => (),
        }
    }

    fn save(self, ids: Vec<usize>, folder: Option<JsValue>) {
        let Self {
            mut saving,
            mut waiting,
            ..
        } = self;
        waiting.write().clear();
        saving.set(Some(Saving {
            ids: ids.clone(),
            started: js_sys::Date::now(),
            running: true,
            to_folder: folder.is_some(),
            ..Default::default()
        }));
        set_busy(true);
        tell(ToWorker::Save(ids), folder);
    }

    /// The selection, or everything when nothing is selected.
    fn wanted(self) -> Vec<usize> {
        let chosen = self.chosen.read();
        if chosen.is_empty() {
            (0..self.files.read().len()).collect()
        } else {
            chosen.iter().copied().collect()
        }
    }

    fn size_of(self, ids: &[usize]) -> u64 {
        let files = self.files.read();
        ids.iter()
            .filter_map(|&id| files.get(id))
            .map(|e| e.size)
            .sum()
    }
}

#[component]
fn Heading(visit: Visit) -> Element {
    let Visit {
        mut chosen,
        files,
        about,
        thumbs,
        ..
    } = visit;
    let all = files.read().len();
    let selected = chosen.read().len();
    let total = format::size(visit.size_of(&visit.wanted()));
    let count = if selected == 0 {
        format::count(all, "file", "files")
    } else {
        format!("{selected} of {all} selected")
    };
    let about = about.read();
    let name = Some(display_name(&about.name)).filter(|name| !name.is_empty());
    let cover = about.cover.as_deref().and_then(picture_url);
    let cover = cover.or_else(|| {
        let thumbs = thumbs.read();
        (0..all).find_map(|id| thumbs.get(&id).cloned())
    });
    rsx! {
        div { class: "title-row",
            FolderPicture { src: cover }
            div {
                h1 { class: "name", {name.unwrap_or("Shared files".into())} }
                if let Some(sender) = &about.sender {
                    p { class: "sender",
                        Avatar { name: display_name(&sender.name), photo: sender.photo.as_deref().and_then(picture_url) }
                        "{display_name(&sender.name)}"
                    }
                }
                if let Some(ends) = about.ends {
                    p { class: "muted", {format::time_left(ends, platform::now_ms())} }
                }
            }
        }
        div { class: "row between files-heading",
            div {
                h2 { "{count}" }
                p { class: "muted", "{total}" }
            }
            if all > 1 {
                button {
                    class: "secondary",
                    onclick: move |_| {
                        if selected == all {
                            chosen.write().clear();
                        } else {
                            chosen.set((0..all).collect());
                        }
                    },
                    if selected == all { "Select none" } else { "Select all" }
                }
            }
        }
    }
}

#[component]
fn Tile(visit: Visit, id: usize, entry: Entry) -> Element {
    let Visit {
        mut chosen, thumbs, ..
    } = visit;
    let name = safe_name(&entry.name);
    let picked = chosen.read().contains(&id);
    let mut toggle = move || {
        let mut chosen = chosen.write();
        if !chosen.remove(&id) {
            chosen.insert(id);
        }
    };
    let is_picture = entry.mime.starts_with("image/");
    let src = thumbs.read().get(&id).cloned();
    rsx! {
        li { class: if picked { "tile picked" } else { "tile" },
            button {
                class: "face",
                "aria-label": if is_picture { "View {name}" } else { "Select {name}" },
                onclick: move |_| if is_picture { view(visit, id) } else { toggle() },
                Preview { name: name.clone(), mime: entry.mime.clone(), src }
            }
            button {
                class: "corner check",
                role: "checkbox",
                "aria-checked": picked,
                "aria-label": "Select {name}",
                onclick: move |_| toggle(),
                if picked { "✓" }
            }
            div { class: "caption",
                span { class: "name", "{name}" }
                span { class: "muted", {format::size(entry.size)} }
            }
        }
    }
}

fn view(visit: Visit, id: usize) {
    let mut viewing = visit.viewing;
    viewing.set(Some(id));
    let small = visit
        .files
        .read()
        .get(id)
        .is_some_and(|e| e.size <= VIEW_LIMIT);
    let loaded = matches!(&*visit.picture.read(), Some((shown, _)) if *shown == id);
    if small && !loaded {
        tell(ToWorker::View(id), []);
    }
}

#[component]
fn Viewer(visit: Visit, id: usize) -> Element {
    let mut viewing = visit.viewing;
    let files = visit.files.read();
    let name = files
        .get(id)
        .map(|e| safe_name(&e.name))
        .unwrap_or_default();
    let is_picture = |id: &usize| files[*id].mime.starts_with("image/");
    let before = (0..id).rev().find(is_picture);
    let after = (id + 1..files.len()).find(is_picture);
    let full = match &*visit.picture.read() {
        Some((shown, url)) if *shown == id => Some(url.clone()),
        _ => None,
    };
    let loading = full.is_none() && files.get(id).is_some_and(|e| e.size <= VIEW_LIMIT);
    let src = full.or_else(|| visit.thumbs.read().get(&id).cloned());
    let running = matches!(&*visit.saving.read(), Some(saving) if saving.running);
    rsx! {
        div {
            class: "viewer",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "{name}",
            tabindex: "-1",
            onmounted: move |element| async move {
                let _ = element.set_focus(true).await;
            },
            onkeydown: move |event| match event.key() {
                Key::Escape => viewing.set(None),
                Key::ArrowLeft => if let Some(id) = before { view(visit, id) },
                Key::ArrowRight => if let Some(id) = after { view(visit, id) },
                _ => (),
            },
            div { class: "row between",
                span { class: "name", "{name}" }
                button { class: "round", "aria-label": "Close", onclick: move |_| viewing.set(None), "×" }
            }
            div { class: "stage",
                if let Some(src) = src {
                    img { src, alt: "{name}" }
                }
                if loading {
                    i { class: "spinner", role: "status", "aria-label": "Loading full quality" }
                }
            }
            div { class: "row between",
                button {
                    class: "round",
                    "aria-label": "Previous",
                    disabled: before.is_none(),
                    onclick: move |_| if let Some(id) = before { view(visit, id) },
                    "‹"
                }
                button {
                    class: "primary",
                    disabled: running,
                    onclick: move |_| {
                        viewing.set(None);
                        visit.save(vec![id], None);
                    },
                    "Save"
                }
                button {
                    class: "round",
                    "aria-label": "Next",
                    disabled: after.is_none(),
                    onclick: move |_| if let Some(id) = after { view(visit, id) },
                    "›"
                }
            }
        }
    }
}

#[component]
fn Dock(visit: Visit) -> Element {
    let Visit {
        saving, waiting, ..
    } = visit;
    let saving = saving.read();
    let wanted = visit.wanted();
    let what = match visit.chosen.read().len() {
        0 => "all".to_owned(),
        n => n.to_string(),
    };
    if let Some(saving) = saving.as_ref().filter(|saving| saving.running) {
        return rsx! {
            Running { visit, saving: saving.clone() }
        };
    }
    let folders = has_folder_picker();
    rsx! {
        div { class: "dock",
            if let Some(saving) = saving.as_ref() {
                Outcome { visit, saving: saving.clone() }
            }
            if !waiting.read().is_empty() {
                button { class: "primary big", onclick: move |_| open_share_sheet(visit), "Save to Photos or Files" }
            } else if folders {
                div { class: "row",
                    button {
                        class: "primary big",
                        onclick: {
                            let wanted = wanted.clone();
                            move |_| {
                                let wanted = wanted.clone();
                                async move {
                                    // Closing the picker is a change of mind, not an error.
                                    if let Ok(folder) = pick_folder().await {
                                        visit.save(wanted, Some(folder));
                                    }
                                }
                            }
                        },
                        "Save {what} to folder"
                    }
                    button {
                        class: "secondary big",
                        onclick: move |_| visit.save(wanted.clone(), None),
                        "Downloads"
                    }
                }
            } else {
                button {
                    class: "primary big",
                    onclick: move |_| visit.save(wanted.clone(), None),
                    "Save {what}"
                }
            }
        }
    }
}

#[component]
fn Running(visit: Visit, saving: Saving) -> Element {
    let total = visit.size_of(&saving.ids);
    let arrived: u64 = saving.bytes.values().sum();
    let percent = (arrived * 100).checked_div(total).unwrap_or(0);
    let seconds = (js_sys::Date::now() - saving.started) / 1000.0;
    let speed = format::size((arrived as f64 / seconds.max(0.5)) as u64);
    let current = saving.done + saving.failed.len() + 1;
    let count = saving.ids.len();
    rsx! {
        div { class: "dock",
            div { class: "row between",
                span { "Saving {current.min(count)} of {count}" }
                span { class: "muted", "{format::size(arrived)} of {format::size(total)}, {speed}/s" }
            }
            progress { max: "100", value: "{percent}", "aria-label": "Saving" }
            button { class: "secondary", onclick: move |_| tell(ToWorker::CancelSave, []), "Cancel" }
        }
    }
}

#[component]
fn Outcome(visit: Visit, saving: Saving) -> Element {
    let ready = !visit.waiting.read().is_empty();
    let count = format::count(saving.done, "file", "files");
    let files = visit.files.read();
    rsx! {
        div { "aria-live": "polite",
            if saving.done > 0 {
                p { class: "notice good",
                    if ready {
                        "{count} ready. Choose where to keep them."
                    } else if saving.to_folder {
                        "{count} saved to your folder."
                    } else {
                        "{count} saved to Downloads."
                    }
                }
            } else if saving.failed.is_empty() {
                p { class: "notice", "Cancelled." }
            }
            for (id , reason) in saving.failed.iter() {
                p { class: "notice bad", key: "{id}",
                    "{files.get(*id).map(|e| safe_name(&e.name)).unwrap_or_default()} was not saved: {reason}."
                }
            }
        }
    }
}

fn download(file: &File) {
    let Ok(url) = Url::create_object_url_with_blob(file) else {
        return;
    };
    let window = web_sys::window().expect("the page has a window");
    let document = window.document().expect("the page has a document");
    let link: HtmlAnchorElement = document
        .create_element("a")
        .expect("a is an element")
        .unchecked_into();
    link.set_href(&url);
    link.set_download(&file.name());
    link.click();
    // The browser copies the file after the click, and gives no sign when it is done.
    spawn(async move {
        platform::sleep(std::time::Duration::from_secs(600)).await;
        let _ = Url::revoke_object_url(&url);
    });
}

fn open_share_sheet(visit: Visit) {
    let mut waiting = visit.waiting;
    let files: Array = waiting.read().iter().collect();
    let data = web_sys::ShareData::new();
    data.set_files(&files);
    let promise = web_sys::window()
        .expect("the page has a window")
        .navigator()
        .share_with_data(&data);
    spawn(async move {
        // Files stay ready when the sheet is dismissed, so that another try costs nothing.
        if JsFuture::from(promise).await.is_ok() {
            waiting.write().clear();
        }
    });
}

fn has_folder_picker() -> bool {
    let window = web_sys::window().expect("the page has a window");
    Reflect::has(&window, &"showDirectoryPicker".into()).unwrap_or(false)
}

async fn pick_folder() -> Result<JsValue, JsValue> {
    let window = web_sys::window().expect("the page has a window");
    let picker: Function = Reflect::get(&window, &"showDirectoryPicker".into())?.dyn_into()?;
    let options = js_sys::Object::new();
    Reflect::set(&options, &"mode".into(), &"readwrite".into())?;
    let promise: Promise = picker.call1(&window, &options)?.dyn_into()?;
    JsFuture::from(promise).await
}
