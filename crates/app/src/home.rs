use crate::friends::{SharedWithMe, has_folders};
use crate::platform::{self, Hosting, Share};
use crate::widgets::{FolderPicture, Icon, Symbol};
use crate::words::{n_of, t, tf};
use crate::{Page, Ui, format};
use dioxus::prelude::*;

#[component]
pub fn Home() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    if state.shares.is_empty() && !has_folders(&state.book) {
        return rsx! {
            Welcome { unfinished: !state.draft.files.is_empty() }
        };
    }
    let live = state.shares.iter().filter(|share| share.is_live()).count();
    let count = match live {
        0 => t("No open shares").into(),
        n => n_of(n, "1 open share|{n} open shares"),
    };
    rsx! {
        div { class: "row between heading",
            div {
                p { class: "muted", {tf("Hi, {name}", &[("name", &state.profile.name)])} }
                h1 { "{count}" }
            }
            button { class: "primary", onclick: move |_| ui.open(Page::Create),
                Icon { symbol: Symbol::Plus }
                {t("New share")}
            }
        }
        ul { class: "folders",
            for share in state.shares.iter() {
                Folder { key: "{share.id}", share: share.clone() }
            }
        }
        if live > 0 {
            p { class: "notice", {t(platform::KEEP_OPEN)} }
        }
        SharedWithMe {}
    }
}

#[component]
fn Folder(share: Share) -> Element {
    let ui = use_context::<Ui>();
    let id = share.id;
    let first = share.files.iter().find_map(|file| file.preview.clone());
    let cover = share.cover.clone().or(first).as_deref().map(str::to_owned);
    let files = format::files(share.files.len());
    rsx! {
        li {
            button {
                class: if share.is_live() { "folder-card" } else { "folder-card ended" },
                onclick: move |_| ui.open(Page::Share(id)),
                FolderPicture { src: cover }
                span { class: "name title", "{share.name}" }
                span { class: "muted", "{files}, {format::size(share.size())}" }
                span { class: "muted state",
                    match share.hosting {
                        Hosting::Opening => rsx! { {t("Opening…")} },
                        Hosting::Failed(_) => rsx! {
                            i { class: "dot bad" }
                            {t("Could not open")}
                        },
                        Hosting::Ended => rsx! {
                            i { class: "dot ended" }
                            {t("Time is up")}
                        },
                        Hosting::Open(_) => rsx! {
                            i { class: "dot" }
                            if share.traffic.guests > 0 {
                                {n_of(share.traffic.guests, "1 person here|{n} people here")}
                            } else if let Some(ends) = share.ends {
                                {format::time_left(ends, platform::now_ms())}
                            } else {
                                {t("Open")}
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn Welcome(unfinished: bool) -> Element {
    let ui = use_context::<Ui>();
    let points = [
        (
            Symbol::Upload,
            t("Any size"),
            t("Long videos, whole albums, full quality. Nothing is compressed."),
        ),
        (
            Symbol::Lock,
            t("Straight from you"),
            t("Files stay on this device and travel end-to-end encrypted."),
        ),
        (
            Symbol::People,
            t("One short link"),
            t("People open it in their browser. They install nothing."),
        ),
    ];
    rsx! {
        section { class: "hero welcome",
            Art {}
            h1 { {t("Send files of any size")} }
            p { class: "lead",
                {t("Put them in a folder, send the link, and close it whenever you like.")}
            }
            div { class: "row",
                button { class: "primary big", onclick: move |_| ui.open(Page::Create),
                    Icon { symbol: Symbol::Plus }
                    if unfinished { {t("Continue your share")} } else { {t("New share")} }
                }
                button {
                    class: "quiet",
                    onclick: move |_| {
                        let mut introducing = ui.introducing;
                        introducing.set(true);
                    },
                    {t("How it works")}
                }
            }
        }
        ul { class: "points",
            for (symbol , title , text) in points {
                li { key: "{title}",
                    Icon { symbol }
                    h2 { "{title}" }
                    p { class: "muted", "{text}" }
                }
            }
        }
        {landing()}
    }
}

#[cfg(target_arch = "wasm32")]
fn landing() -> Element {
    rsx! {
        crate::landing::Landing {}
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn landing() -> Element {
    rsx! {}
}

/// Three folders with photos, which is what a share looks like.
#[component]
fn Art() -> Element {
    rsx! {
        div { class: "art", "aria-hidden": "true",
            for src in [photos::HARBOUR, photos::PIER, photos::VILLAGE] {
                FolderPicture { key: "{src}", src: src.to_string() }
            }
        }
    }
}

pub mod photos {
    use dioxus::prelude::*;

    pub static HARBOUR: Asset = asset!("/assets/photos/harbour.jpg");
    pub static PIER: Asset = asset!("/assets/photos/pier.jpg");
    pub static VILLAGE: Asset = asset!("/assets/photos/village.jpg");
    pub static BOAT: Asset = asset!("/assets/photos/boat.jpg");
}
