use crate::friends::Invited;
use crate::platform::{self, Slot};
use crate::support::Agree;
use crate::widgets::{Files, FolderPicture, Icon, Symbol};
use crate::words::{k, t};
use crate::{Page, Ui, format};
use dioxus::prelude::*;

pub const DURATIONS: [(Option<u64>, &str); 5] = [
    (None, k("Until I stop it")),
    (Some(1), k("1 day")),
    (Some(3), k("3 days")),
    (Some(7), k("7 days")),
    (Some(30), k("30 days")),
];

#[component]
pub fn Create() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let draft = state.draft.clone();
    if draft.files.is_empty() {
        return rsx! {
            section { class: "hero",
                h1 { {t("New share")} }
                p { class: "lead", {t("Photos, videos, documents. Choose as many as you like.")} }
                Pick {}
            }
        };
    }
    let first = draft.files.iter().find_map(|file| file.preview.clone());
    let cover = draft.cover.clone().or(first).as_deref().map(str::to_owned);
    let total = format::size(draft.files.iter().map(|file| file.entry.size).sum());
    let count = format::files(draft.files.len());
    rsx! {
        div { class: "editor",
            button {
                class: "cover",
                "aria-label": t("Choose a folder picture"),
                onclick: move |_| platform::pick_picture(Slot::Cover),
                FolderPicture { src: cover }
                span { class: "badge",
                    Icon { symbol: Symbol::Camera }
                }
            }
            div { class: "fields",
                label { r#for: "share-name", {t("Name")} }
                // Setting the text on every key would race with fast typing.
                input {
                    id: "share-name",
                    placeholder: t("Summer in Naxos"),
                    maxlength: "60",
                    autocomplete: "off",
                    initial_value: "{ui.state.peek().draft.name}",
                    oninput: move |event| platform::edit_draft(|draft| draft.name = event.value()),
                }
                if draft.cover.is_some() {
                    button { class: "quiet small", onclick: move |_| platform::clear_picture(Slot::Cover), {t("Remove the picture")} }
                }
            }
        }
        Durations {
            legend: t("Keep it open"),
            days: draft.days,
            on_change: move |days| platform::edit_draft(|draft| draft.days = days),
        }
        p { class: "muted", {t("You can close it earlier at any time.")} }
        Invited { chosen: draft.friends.clone(), on_change: move |(code, invited)| {
            platform::edit_draft(|draft| {
                draft.friends.retain(|other| *other != code);
                if invited {
                    draft.friends.push(code);
                }
            });
        } }
        div { class: "row between files-heading",
            div {
                h2 { "{count}" }
                p { class: "muted", "{total}" }
            }
            Pick { more: true }
        }
        Files { files: draft.files.clone(), on_remove: platform::remove }
        div { class: "dock",
            button { class: "primary big", onclick: move |_| ui.replace(Page::Share(platform::start())), {t("Create link")} }
            Agree {}
        }
    }
}

/// How long a share stays open. `None` is until it is stopped.
#[component]
pub fn Durations(
    legend: String,
    days: Option<u64>,
    on_change: EventHandler<Option<u64>>,
) -> Element {
    rsx! {
        fieldset { class: "choices",
            legend { "{legend}" }
            for (choice , name) in DURATIONS {
                label { key: "{name}",
                    input {
                        r#type: "radio",
                        name: "days",
                        checked: days == choice,
                        onchange: move |_| on_change.call(choice),
                    }
                    span { {t(name)} }
                }
            }
        }
    }
}

/// Asks for files. A phone keeps photos and videos apart from everything else.
#[component]
fn Pick(#[props(default)] more: bool) -> Element {
    let (first, second) = if more {
        ("secondary", "secondary")
    } else {
        ("primary big", "secondary big")
    };
    if !platform::has_gallery() {
        return rsx! {
            button { class: first, onclick: move |_| platform::pick(),
                if more { {t("Add more")} } else { {t("Choose files")} }
            }
        };
    }
    rsx! {
        div { class: "row",
            button { class: first, onclick: move |_| platform::pick_media(),
                Icon { symbol: Symbol::Picture }
                {t("Gallery")}
            }
            button { class: second, onclick: move |_| platform::pick(), {t("Files")} }
        }
    }
}
