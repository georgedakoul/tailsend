use crate::friends::MyCode;
use crate::platform::{self, Slot};
use crate::widgets::{Avatar, Icon, Symbol};
use crate::words::t;
use crate::{Page, Ui, support};
use dioxus::prelude::*;

#[component]
pub fn ProfilePage() -> Element {
    let ui = use_context::<Ui>();
    let profile = ui.state.read().profile.clone();
    rsx! {
        section { class: "profile",
            PhotoButton {}
            NameField {}
            if profile.photo.is_some() {
                button { class: "quiet small", onclick: move |_| platform::clear_picture(Slot::Photo), {t("Remove the photo")} }
            }
            p { class: "notice",
                {t("People who open your links see this name and photo. It is kept only on this device.")}
            }
        }
        MyCode {}
        ul { class: "rows",
            li {
                button { class: "link-row", onclick: move |_| ui.open(Page::Settings), {t("Settings")} }
            }
            li {
                button {
                    class: "link-row",
                    onclick: move |_| {
                        let mut introducing = ui.introducing;
                        introducing.set(true);
                    },
                    {t("How it works")}
                }
            }
            for (name , url) in [
                (t("Privacy policy"), support::PRIVACY),
                (t("Terms of use"), support::TERMS),
                (t("Report a problem or a person"), support::REPORT),
                (t("Source code"), support::SOURCE),
            ] {
                li { key: "{name}",
                    button { class: "link-row", onclick: move |_| platform::open_page(url), "{name}" }
                }
            }
        }
        p { class: "muted centered", "TailSend {env!(\"CARGO_PKG_VERSION\")}" }
    }
}

#[component]
pub fn PhotoButton() -> Element {
    let profile = use_context::<Ui>().state.read().profile.clone();
    rsx! {
        button {
            class: "cover photo",
            "aria-label": t("Choose your photo"),
            onclick: move |_| platform::pick_picture(Slot::Photo),
            Avatar { name: profile.name.clone(), photo: profile.photo.as_deref().map(str::to_owned) }
            span { class: "badge",
                Icon { symbol: Symbol::Camera }
            }
        }
    }
}

#[component]
pub fn NameField() -> Element {
    let ui = use_context::<Ui>();
    let name = use_hook(|| ui.state.peek().profile.name.clone());
    rsx! {
        div { class: "fields",
            label { r#for: "my-name", {t("Your name")} }
            input {
                id: "my-name",
                maxlength: "40",
                autocomplete: "name",
                // Setting the text on every key would race with fast typing.
                initial_value: "{name}",
                oninput: move |event| {
                    let name = tailsend_core::display_name(&event.value());
                    if !name.is_empty() {
                        platform::set_name(&name);
                    }
                },
            }
        }
    }
}
