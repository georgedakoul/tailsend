//! The folder someone else shared.

use crate::format;
use crate::platform::{self, Destination, Heard, VIEW_LIMIT};
use crate::widgets::{Avatar, FolderPicture, Preview};
use crate::words::{k, n_of, t, tf};
use dioxus::prelude::*;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;
use tailsend_core::{Entry, Folder, Link, display_name, picture_url, safe_name};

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
    started: u64,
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
        viewing: use_signal(|| None),
        picture: use_signal(|| None),
    };
    let link = Link::parse(&link).unwrap_or(Link::Address(link));
    let open = move || {
        let mut contact = visit.contact;
        contact.set(Contact::Connecting);
        platform::open_folder(&link);
    };
    let retry = open.clone();
    use_hook(open);
    use_drop(platform::leave_folder);
    use_future(move || async move {
        loop {
            platform::heard()
                .into_iter()
                .for_each(|heard| visit.hear(heard));
            platform::sleep(Duration::from_millis(60)).await;
        }
    });
    let files = visit.files.read();
    rsx! {
            match &*visit.contact.read() {
                Contact::Connecting => rsx! {
                    section { class: "hero", "aria-live": "polite",
                        i { class: "spinner" }
                        h1 { {t("Connecting")} }
                        p { class: "lead", {t("Reaching the sender's device.")} }
                    }
                },
                Contact::Unreachable => rsx! {
                    section { class: "hero", "aria-live": "polite",
                        h1 { {t("This share is not open")} }
                        p { class: "lead",
                            {t("The sender closed it or their device is offline. Ask them to open TailSend, then try again.")}
                        }
                        button { class: "primary big", onclick: move |_| retry(), {t("Try again")} }
                    }
                },
                Contact::Connected => rsx! {
                    Heading { visit }
                    ul { class: "grid",
                        for (id , entry) in files.iter().enumerate() {
                            Tile { key: "{id}", visit, id, entry: entry.clone() }
                        }
                    }
                    // The website has this at the bottom of the page.
                    if !cfg!(target_arch = "wasm32") {
                        button { class: "quiet small report", onclick: move |_| platform::open_page(crate::support::REPORT), {t("Report this folder")} }
                    }
                    Dock { visit }
                },
        }
        if let Some(id) = *visit.viewing.read() {
            Viewer { visit, id }
        }
    }
}

impl Visit {
    fn hear(self, heard: Heard) {
        let Self {
            mut contact,
            mut files,
            mut about,
            mut thumbs,
            mut saving,
            mut picture,
            ..
        } = self;
        match heard {
            Heard::Folder(mut folder) => {
                let entries = std::mem::take(&mut folder.files);
                for (id, entry) in entries.iter().enumerate() {
                    if entry.mime.starts_with("image/") || entry.mime.starts_with("video/") {
                        platform::want_thumb(id);
                    }
                }
                files.set(entries);
                about.set(folder);
                contact.set(Contact::Connected);
            }
            Heard::Unreachable => {
                contact.set(Contact::Unreachable);
                platform::check_visits();
            }
            Heard::Thumb(id, url) => {
                thumbs.write().insert(id, url);
            }
            Heard::Picture(id, url) => {
                if let Some((_, old)) = picture.replace(Some((id, url))) {
                    platform::forget_picture(&old);
                }
            }
            Heard::Progress { id, bytes } => {
                if let Some(saving) = &mut *saving.write() {
                    saving.bytes.insert(id, bytes);
                }
            }
            Heard::Saved(id) => {
                let size = files.read().get(id).map_or(0, |entry| entry.size);
                if let Some(saving) = &mut *saving.write() {
                    saving.done += 1;
                    saving.bytes.insert(id, size);
                }
            }
            Heard::SaveFailed { id, reason } => {
                if let Some(saving) = &mut *saving.write() {
                    saving.failed.push((id, reason));
                }
            }
            Heard::SaveEnded => {
                if let Some(saving) = &mut *saving.write() {
                    saving.running = false;
                }
            }
        }
    }

    fn save(self, ids: Vec<usize>, to: Destination) {
        let mut saving = self.saving;
        saving.set(Some(Saving {
            ids: ids.clone(),
            started: platform::now_ms(),
            running: true,
            to_folder: to.is_some(),
            ..Default::default()
        }));
        platform::save(ids, to);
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
        format::files(all)
    } else {
        tf(
            "{n} of {all} selected",
            &[("n", &selected.to_string()), ("all", &all.to_string())],
        )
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
                h1 { class: "name", {name.unwrap_or(t("Shared files").into())} }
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
                    if selected == all { {t("Select none")} } else { {t("Select all")} }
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
                "aria-label": if is_picture { tf("View {name}", &[("name", &name)]) } else { tf("Select {name}", &[("name", &name)]) },
                onclick: move |_| if is_picture { view(visit, id) } else { toggle() },
                Preview { name: name.clone(), mime: entry.mime.clone(), src }
            }
            button {
                class: "corner check",
                role: "checkbox",
                "aria-checked": picked,
                "aria-label": tf("Select {name}", &[("name", &name)]),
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
        platform::want_picture(id);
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
                button { class: "round", "aria-label": t("Close"), onclick: move |_| viewing.set(None), "×" }
            }
            div { class: "stage",
                if let Some(src) = src {
                    img { src, alt: "{name}" }
                }
                if loading {
                    i { class: "spinner", role: "status", "aria-label": t("Loading full quality") }
                }
            }
            div { class: "row between",
                button {
                    class: "round",
                    "aria-label": t("Previous"),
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
                    {t("Save")}
                }
                button {
                    class: "round",
                    "aria-label": t("Next"),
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
    let saving = visit.saving.read();
    // Handing files over changes nothing on this page, but it does change the state.
    let _ = use_context::<crate::Ui>().state.read();
    let wanted = visit.wanted();
    let chosen = visit.chosen.read().len();
    let what = |all, some| match chosen {
        0 => t(all).to_owned(),
        n => n_of(n, some),
    };
    if let Some(saving) = saving.as_ref().filter(|saving| saving.running) {
        return rsx! {
            Running { visit, saving: saving.clone() }
        };
    }
    let folders = platform::can_pick_folder();
    rsx! {
        div { class: "dock",
            if let Some(saving) = saving.as_ref() {
                Outcome { visit, saving: saving.clone() }
            }
            if platform::files_waiting() > 0 {
                button { class: "primary big", onclick: move |_| platform::hand_over_files(), {t("Save to Photos or Files")} }
            } else if folders {
                div { class: "row",
                    button {
                        class: "primary big",
                        onclick: {
                            let wanted = wanted.clone();
                            move |_| {
                                let wanted = wanted.clone();
                                async move {
                                    if let Some(folder) = platform::pick_folder().await {
                                        visit.save(wanted, folder);
                                    }
                                }
                            }
                        },
                        {what(k("Save all to folder"), k("Save 1 to folder|Save {n} to folder"))}
                    }
                    button {
                        class: "secondary big",
                        onclick: move |_| visit.save(wanted.clone(), None),
                        {t("Downloads")}
                    }
                }
            } else {
                button {
                    class: "primary big",
                    onclick: move |_| visit.save(wanted.clone(), None),
                    {what(k("Save all"), k("Save 1|Save {n}"))}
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
    let seconds = platform::now_ms().saturating_sub(saving.started) as f64 / 1000.0;
    let speed = format::size((arrived as f64 / seconds.max(0.5)) as u64);
    let current = saving.done + saving.failed.len() + 1;
    let count = saving.ids.len();
    rsx! {
        div { class: "dock",
            div { class: "row between",
                span { {tf("Saving {n} of {all}", &[("n", &current.min(count).to_string()), ("all", &count.to_string())])} }
                span { class: "muted", "{format::size(arrived)} / {format::size(total)}, {speed}/s" }
            }
            progress { max: "100", value: "{percent}", "aria-label": t("Saving") }
            button { class: "secondary", onclick: move |_| platform::cancel_save(), {t("Cancel")} }
        }
    }
}

#[component]
fn Outcome(visit: Visit, saving: Saving) -> Element {
    let ready = platform::files_waiting() > 0;
    let count = saving.done;
    let files = visit.files.read();
    rsx! {
        div { "aria-live": "polite",
            if saving.done > 0 {
                p { class: "notice good",
                    if ready {
                        {n_of(count, "1 file ready. Choose where to keep it.|{n} files ready. Choose where to keep them.")}
                    } else if saving.to_folder {
                        {n_of(count, "1 file saved to your folder.|{n} files saved to your folder.")}
                    } else {
                        {n_of(count, "1 file saved to Downloads.|{n} files saved to Downloads.")}
                    }
                }
            } else if saving.failed.is_empty() {
                p { class: "notice", {t("Cancelled.")} }
            }
            for (id , reason) in saving.failed.iter() {
                p { class: "notice bad", key: "{id}",
                    {tf("{name} was not saved: {reason}.", &[("reason", known(reason)), ("name", &files.get(*id).map(|e| safe_name(&e.name)).unwrap_or_default())])}
                }
            }
        }
    }
}

/// A message from a part of the program that knows no languages. Only the usual ones have words.
fn known(text: &str) -> &str {
    const USUAL: [&str; 5] = [
        k("the sender went offline"),
        k("the sender changed this file"),
        k("the file is not shared"),
        k("this device is out of space"),
        k("the file could not be created"),
    ];
    USUAL
        .iter()
        .find(|known| **known == text)
        .map_or(text, |known| t(known))
}
