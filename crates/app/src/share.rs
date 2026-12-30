use crate::friends::Answers;
use crate::platform::{self, Hosting};
use crate::widgets::{Files, FolderPicture};
use crate::words::{n_of, t};
use crate::{Ui, format};
use dioxus::prelude::*;
use qrcode::{QrCode, render::svg};
use std::time::Duration;

#[component]
pub fn SharePage(id: u64) -> Element {
    let ui = use_context::<Ui>();
    let mut stopping = use_signal(|| false);
    let state = ui.state.read();
    let Some(share) = state.shares.iter().find(|share| share.id == id).cloned() else {
        return rsx! {
            section { class: "hero",
                h1 { {t("This share has ended")} }
                p { class: "lead", {t("Its link no longer works.")} }
                button { class: "primary big", onclick: move |_| platform::go_back(), {t("Back to your shares")} }
            }
        };
    };
    let first = share.files.iter().find_map(|file| file.preview.clone());
    let cover = share.cover.clone().or(first).as_deref().map(str::to_owned);
    let time = match share.ends {
        Some(ends) => format::time_left(ends, platform::now_ms()),
        None => t("Until you stop it").into(),
    };
    rsx! {
        section { class: "open",
            div { class: "title-row",
                FolderPicture { src: cover }
                div {
                    h1 { class: "name", "{share.name}" }
                    p { class: "muted",
                        "{format::files(share.files.len())}, {format::size(share.size())}"
                    }
                }
            }
            match share.hosting.clone() {
                Hosting::Opening => rsx! {
                    i { class: "spinner" }
                    p { class: "status", role: "status", {t("Creating your link")} }
                },
                Hosting::Failed(reason) => rsx! {
                    p { class: "notice bad", role: "alert",
                        {t("The share could not open. Check your connection and try again.")}
                        " ({reason})"
                    }
                    button { class: "primary", onclick: move |_| platform::retry(id), {t("Try again")} }
                },
                Hosting::Open(link) => rsx! {
                    LinkCard { link, status: t("Your share is open") }
                    dl { class: "facts",
                        div {
                            dt { {t("Here now")} }
                            dd { {n_of(share.traffic.guests, "1 person|{n} people")} }
                        }
                        div {
                            dt { {t("Sent")} }
                            dd { {format::size(share.traffic.sent)} }
                        }
                        div {
                            dt { {t("Open")} }
                            dd { "{time}" }
                        }
                    }
                    p { class: "notice", {t(platform::KEEP_OPEN)} }
                },
            }
            if stopping() {
                div { class: "row", role: "group", "aria-label": t("Close this share?"),
                    button {
                        class: "danger",
                        onclick: move |_| {
                            platform::stop(id);
                            platform::go_back();
                        },
                        {t("Close the link")}
                    }
                    button { class: "secondary", onclick: move |_| stopping.set(false), {t("Keep it open")} }
                }
            } else {
                button { class: "quiet bad", onclick: move |_| stopping.set(true), {t("Stop sharing")} }
            }
        }
        Answers { id }
        Files { files: share.files.clone() }
    }
}

/// A link as a QR code and as text, with ways to pass it on.
#[component]
pub fn LinkCard(link: String, status: Option<String>) -> Element {
    let mut copied = use_signal(|| false);
    let qr = use_memo(use_reactive!(|link| {
        QrCode::new(link).map(|code| {
            code.render::<svg::Color>()
                .quiet_zone(false)
                .dark_color(svg::Color("#111317"))
                .light_color(svg::Color("#ffffff"))
                .build()
        })
    }));
    let shown = link.trim_start_matches("https://").to_owned();
    let to_copy = link.clone();
    rsx! {
        if let Some(status) = status {
            p { class: "status",
                i { class: "pulse" }
                "{status}"
            }
        }
        if let Ok(svg) = &*qr.read() {
            div { class: "qr", role: "img", "aria-label": t("QR code of the link"), dangerous_inner_html: "{svg}" }
        }
        p { class: "link", "{shown}" }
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
                span { "aria-live": "polite", if copied() { {t("Copied")} } else { {t("Copy link")} } }
            }
            if platform::can_share() {
                button { class: "secondary", onclick: move |_| platform::share_link(&link), {t("Share")} }
            }
        }
    }
}
