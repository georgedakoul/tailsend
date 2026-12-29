use crate::friends::Invited;
use crate::platform::{self, Slot};
use crate::widgets::{Files, FolderPicture, Icon, Symbol};
use crate::{Page, Ui, format};
use dioxus::prelude::*;

const DURATIONS: [(Option<u64>, &str); 5] = [
    (None, "Until I stop it"),
    (Some(1), "1 day"),
    (Some(3), "3 days"),
    (Some(7), "7 days"),
    (Some(30), "30 days"),
];

#[component]
pub fn Create() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let draft = state.draft.clone();
    if draft.files.is_empty() {
        return rsx! {
            section { class: "hero",
                h1 { "New share" }
                p { class: "lead", "Photos, videos, documents. Choose as many as you like." }
                button { class: "primary big", onclick: move |_| platform::pick(), "Choose files" }
            }
        };
    }
    let first = draft.files.iter().find_map(|file| file.preview.clone());
    let cover = draft.cover.clone().or(first).as_deref().map(str::to_owned);
    let total = format::size(draft.files.iter().map(|file| file.entry.size).sum());
    let count = format::count(draft.files.len(), "file", "files");
    rsx! {
        div { class: "editor",
            button {
                class: "cover",
                "aria-label": "Choose a folder picture",
                onclick: move |_| platform::pick_picture(Slot::Cover),
                FolderPicture { src: cover }
                span { class: "badge",
                    Icon { symbol: Symbol::Camera }
                }
            }
            div { class: "fields",
                label { r#for: "share-name", "Name" }
                // Setting the text on every key would race with fast typing.
                input {
                    id: "share-name",
                    placeholder: "Summer in Naxos",
                    maxlength: "60",
                    autocomplete: "off",
                    initial_value: "{ui.state.peek().draft.name}",
                    oninput: move |event| platform::edit_draft(|draft| draft.name = event.value()),
                }
                if draft.cover.is_some() {
                    button { class: "quiet small", onclick: move |_| platform::clear_picture(Slot::Cover), "Remove the picture" }
                }
            }
        }
        fieldset { class: "choices",
            legend { "Keep it open" }
            for (days , name) in DURATIONS {
                label { key: "{name}",
                    input {
                        r#type: "radio",
                        name: "days",
                        checked: draft.days == days,
                        onchange: move |_| platform::edit_draft(|draft| draft.days = days),
                    }
                    span { "{name}" }
                }
            }
        }
        p { class: "muted", "You can close it earlier at any time." }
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
            button { class: "secondary", onclick: move |_| platform::pick(), "Add more" }
        }
        Files { files: draft.files.clone(), on_remove: platform::remove }
        div { class: "dock",
            button { class: "primary big", onclick: move |_| ui.replace(Page::Share(platform::start())), "Create link" }
        }
    }
}
