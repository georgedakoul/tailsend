use crate::platform::{self, Hosting, Picked};
use crate::{Header, format};
use dioxus::prelude::*;
use qrcode::{QrCode, render::svg};
use std::time::Duration;

#[component]
pub fn Send(on_help: EventHandler) -> Element {
    let mut share = use_signal(platform::share);
    // The share lives outside the interface, because on Android it outlasts the window.
    use_future(move || async move {
        loop {
            if share.peek().revision != platform::revision() {
                share.set(platform::share());
            }
            platform::sleep(Duration::from_millis(200)).await;
        }
    });
    let current = share.read();
    rsx! {
        Header {
            button { class: "quiet", onclick: move |_| on_help.call(()), "How it works" }
        }
        main {
            match &current.hosting {
                Hosting::Open(link) => rsx! {
                    Open { link: link.clone(), guests: current.traffic.guests, sent: current.traffic.sent }
                    Files { files: current.files.clone(), removable: false }
                },
                state => rsx! {
                    if let Hosting::Failed(reason) = state {
                        p { class: "notice bad", role: "alert",
                            "The share could not open. Check your connection and try again. ({reason})"
                        }
                    }
                    if current.files.is_empty() {
                        Empty {}
                    } else {
                        Ready { files: current.files.clone(), opening: matches!(state, Hosting::Opening) }
                    }
                },
            }
        }
    }
}

#[component]
fn Empty() -> Element {
    rsx! {
        section { class: "hero",
            h1 { "Send files of any size" }
            p { class: "lead",
                "They stay on this device. People save them straight from you, through one link."
            }
            button { class: "primary big", onclick: move |_| platform::pick(), "Choose files" }
        }
    }
}

#[component]
fn Ready(files: Vec<Picked>, opening: bool) -> Element {
    let total = format::size(files.iter().map(|file| file.entry.size).sum());
    let count = format::count(files.len(), "file", "files");
    rsx! {
        div { class: "row between",
            div {
                h1 { "{count}" }
                p { class: "muted", "{total}" }
            }
            button { class: "secondary", disabled: opening, onclick: move |_| platform::pick(), "Add more" }
        }
        Files { files, removable: !opening }
        div { class: "dock",
            button {
                class: "primary big",
                disabled: opening,
                "aria-busy": opening,
                onclick: move |_| platform::start(),
                if opening { "Creating link…" } else { "Create link" }
            }
        }
    }
}

#[component]
fn Files(files: Vec<Picked>, removable: bool) -> Element {
    rsx! {
        ul { class: "grid",
            for file in files {
                li { key: "{file.key}", class: "tile",
                    Preview { name: file.entry.name.clone(), mime: file.entry.mime.clone(), src: file.preview.as_deref().map(str::to_owned) }
                    if removable {
                        button {
                            class: "corner",
                            "aria-label": "Remove {file.entry.name}",
                            onclick: move |_| platform::remove(file.key),
                            "×"
                        }
                    }
                    div { class: "caption",
                        span { class: "name", "{file.entry.name}" }
                        span { class: "muted", {format::size(file.entry.size)} }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Preview(name: String, mime: String, src: Option<String>) -> Element {
    rsx! {
        div { class: "preview",
            if let Some(src) = src {
                img { src, alt: "", loading: "lazy" }
            } else {
                span { class: "kind", {format::extension(&name)} }
            }
            if mime.starts_with("video/") {
                span { class: "play", "aria-label": "Video", role: "img", "▶\u{fe0e}" }
            }
        }
    }
}

#[component]
fn Open(link: String, guests: usize, sent: u64) -> Element {
    let mut copied = use_signal(|| false);
    let mut stopping = use_signal(|| false);
    let qr = use_memo(use_reactive!(|link| {
        QrCode::new(link).map(|code| {
            code.render::<svg::Color>()
                .quiet_zone(false)
                .dark_color(svg::Color("#111317"))
                .light_color(svg::Color("#ffffff"))
                .build()
        })
    }));
    let to_copy = link.clone();
    let to_share = link.clone();
    rsx! {
        section { class: "open",
            p { class: "status",
                i { class: "pulse" }
                "Your share is open"
            }
            if let Ok(svg) = &*qr.read() {
                div { class: "qr", role: "img", "aria-label": "QR code of the link", dangerous_inner_html: "{svg}" }
            }
            p { class: "link", "{link}" }
            div { class: "row",
                button {
                    class: "primary",
                    onclick: move |_| {
                        platform::copy(&to_copy);
                        copied.set(true);
                        spawn(async move {
                            platform::sleep(Duration::from_secs(2)).await;
                            copied.set(false);
                        });
                    },
                    span { "aria-live": "polite", if copied() { "Copied" } else { "Copy link" } }
                }
                if platform::can_share() {
                    button { class: "secondary", onclick: move |_| platform::share_link(&to_share), "Share" }
                }
            }
            dl { class: "facts",
                div {
                    dt { "Connected" }
                    dd { {format::count(guests, "person", "people")} }
                }
                div {
                    dt { "Sent" }
                    dd { {format::size(sent)} }
                }
            }
            p { class: "notice", {platform::KEEP_OPEN} }
            if stopping() {
                div { class: "row", role: "group", "aria-label": "Stop sharing?",
                    button { class: "danger", onclick: move |_| platform::stop(), "Close the link" }
                    button { class: "secondary", onclick: move |_| stopping.set(false), "Keep it open" }
                }
            } else {
                button { class: "quiet bad", onclick: move |_| stopping.set(true), "Stop sharing" }
            }
        }
    }
}
