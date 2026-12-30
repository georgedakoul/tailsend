use crate::create::{DURATIONS, Durations};
use crate::friends::Answers;
use crate::platform::{self, Hosting, Share};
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
    let live = share.is_live();
    let time = match share.ends {
        Some(ends) => format::time_left(ends, platform::now_ms()),
        None => t("Until you stop it").into(),
    };
    rsx! {
        section { class: if live { "open" } else { "open ended" },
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
                Hosting::Ended => rsx! {
                    Again { share: share.clone() }
                },
            }
            if stopping() {
                div { class: "row", role: "group", "aria-label": if live { t("Close this share?") } else { t("Remove this folder?") },
                    button {
                        class: "danger",
                        onclick: move |_| {
                            platform::stop(id);
                            platform::go_back();
                        },
                        if live { {t("Close the link")} } else { {t("Remove")} }
                    }
                    button { class: "secondary", onclick: move |_| stopping.set(false),
                        if live { {t("Keep it open")} } else { {t("Keep")} }
                    }
                }
            } else {
                button { class: "quiet bad", onclick: move |_| stopping.set(true),
                    if live { {t("Stop sharing")} } else { {t("Remove")} }
                }
            }
        }
        if live {
            Answers { id }
        }
        Files { files: share.files.clone() }
    }
}

/// A share whose time was up, and the way to open it again.
#[component]
fn Again(share: Share) -> Element {
    const DAY_MS: u64 = 86_400_000;
    let id = share.id;
    // As long as last time, unless that is not one of the choices.
    let last = share
        .ends
        .map(|ends| ends.saturating_sub(share.opened) / DAY_MS);
    let known = DURATIONS.iter().any(|(days, _)| *days == last);
    let mut days = use_signal(|| if known { last } else { Some(1) });
    rsx! {
        p { class: "status", {t("Time is up")} }
        p { class: "notice", {t("Nobody can open the link now. Open the folder again, and the same link works.")} }
        Durations { legend: t("Open it again for"), days: days(), on_change: move |choice| days.set(choice) }
        button { class: "primary big", onclick: move |_| platform::open_again(id, days()), {t("Open again")} }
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
