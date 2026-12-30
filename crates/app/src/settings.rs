use crate::Ui;
use crate::platform::{self, Notice};
use crate::words::{LANGUAGES, k, t};
use dioxus::prelude::*;

const NOTICES: [(Notice, &str, &str); 5] = [
    (
        Notice::Folders,
        k("Folders from friends"),
        k("When a friend offers you a folder to accept."),
    ),
    (
        Notice::Requests,
        k("Friend requests"),
        k("When someone wants to be your friend."),
    ),
    (
        Notice::Nearby,
        k("People nearby"),
        k("When you and someone you do not know yet are close and both visible nearby."),
    ),
    (
        Notice::TheirsEnds,
        k("Folders you can still save"),
        k("Shortly before a friend's folder closes, unless you saved it already."),
    ),
    (
        Notice::MineEnds,
        k("Your folders"),
        k("Shortly before the time of a folder you share is up."),
    ),
];

#[component]
pub fn SettingsPage() -> Element {
    let ui = use_context::<Ui>();
    let settings = ui.state.read().settings.clone();
    rsx! {
        div { class: "heading",
            h1 { {t("Settings")} }
        }
        section { class: "block",
            div { class: "fields",
                label { r#for: "language", {t("Language")} }
                select {
                    id: "language",
                    onchange: move |event| {
                        let chosen = Some(event.value()).filter(|code| !code.is_empty());
                        platform::change_settings(|settings| settings.language = chosen);
                    },
                    option { value: "", selected: settings.language.is_none(), {t("Same as this device")} }
                    for language in &LANGUAGES {
                        option {
                            key: "{language.code}",
                            value: language.code,
                            lang: language.code,
                            selected: settings.language.as_deref() == Some(language.code),
                            "{language.name}"
                        }
                    }
                }
            }
        }
        section { class: "block",
            h2 { {t("Notifications")} }
            if platform::CAN_NOTIFY {
                Notices {}
            } else {
                p { class: "notice", {t("A website cannot reach you once it is closed. The apps for Android and for computers can.")} }
            }
        }
    }
}

#[component]
fn Notices() -> Element {
    let ui = use_context::<Ui>();
    let settings = ui.state.read().settings.clone();
    let mut waits = use_signal(platform::waits);
    // The person may come back from the settings of the phone with another answer.
    let mut allowed = use_signal(platform::may_notify);
    use_future(move || async move {
        loop {
            platform::sleep(std::time::Duration::from_secs(1)).await;
            if allowed() != platform::may_notify() {
                allowed.toggle();
            }
        }
    });
    rsx! {
        if !allowed() {
            div { class: "in-app",
                span {
                    b { {t("This phone blocks them")} }
                    span { class: "muted", {t("TailSend may not show notifications until you allow it.")} }
                }
                button { class: "secondary", onclick: move |_| platform::allow_notices(), {t("Allow")} }
            }
        }
        for (notice , name , about) in NOTICES {
            Switch {
                key: "{name}",
                name: t(name),
                about: t(about),
                on: !settings.quiet.contains(&notice),
                on_change: move |on| {
                    platform::change_settings(|settings| {
                        if on {
                            settings.quiet.remove(&notice);
                        } else {
                            settings.quiet.insert(notice);
                        }
                    });
                },
            }
        }
        if platform::CAN_WAIT {
            Switch {
                name: t("Also when TailSend is closed"),
                about: t("A small part of it starts with this computer and hears from your friends. Your own shares still pause."),
                on: waits(),
                on_change: move |on| {
                    platform::set_waiting(on);
                    waits.set(on);
                },
            }
        } else {
            p { class: "muted", {t("A friend's device wakes this phone through Google, which learns nothing but that. Where that is not possible, the phone looks for news about every 15 minutes.")} }
        }
    }
}

#[component]
pub fn Switch(name: String, about: String, on: bool, on_change: EventHandler<bool>) -> Element {
    rsx! {
        label { class: "switch-row",
            span {
                b { "{name}" }
                span { class: "muted", "{about}" }
            }
            input {
                r#type: "checkbox",
                role: "switch",
                checked: on,
                onchange: move |_| on_change.call(!on),
            }
        }
    }
}
