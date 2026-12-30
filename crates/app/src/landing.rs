//! The parts of the first page that only a visitor of the website needs.

use crate::platform;
use crate::widgets::{Icon, Symbol};
use crate::words::{k, t};
use dioxus::prelude::*;
use tailsend_core::Link;

static SHOWCASE: Asset = asset!("/assets/showcase.jpg");

const APPS: [(Symbol, &str, &str, &str); 6] = [
    (
        Symbol::Phone,
        "Android",
        k("Android 10 or newer"),
        "tailsend.apk",
    ),
    (
        Symbol::Laptop,
        "Windows",
        k("Windows 10 or 11"),
        "tailsend-windows.exe",
    ),
    (
        Symbol::Laptop,
        k("Mac, Apple chip"),
        k("M1 or newer"),
        "tailsend-macos-apple.dmg",
    ),
    (
        Symbol::Laptop,
        k("Mac, Intel chip"),
        k("macOS 11 or newer"),
        "tailsend-macos-intel.dmg",
    ),
    (
        Symbol::Laptop,
        "Linux",
        k("AppImage, any system"),
        "tailsend-linux.AppImage",
    ),
    (
        Symbol::Laptop,
        k("Ubuntu and Debian"),
        k("Package, .deb"),
        "tailsend-linux.deb",
    ),
];

#[component]
pub fn Landing() -> Element {
    rsx! {
        img {
            class: "showcase",
            src: SHOWCASE,
            width: "1600",
            height: "860",
            loading: "lazy",
            alt: t("TailSend on a computer with four shared folders, and on a phone showing the photos of one of them"),
        }
        section { class: "apps", "aria-labelledby": "apps-title",
            h2 { id: "apps-title", {t("Get the app")} }
            p { class: "lead",
                {t("The website needs its page to stay open. The apps bring your shares back with the same link after a restart, and on Android they keep going while the phone is locked.")}
            }
            ul {
                for (symbol , name , note , file) in APPS {
                    li { key: "{file}",
                        button {
                            class: "link-row",
                            onclick: move |_| {
                                platform::open_page(
                                    &format!("{}/releases/latest/download/{file}", crate::support::SOURCE),
                                );
                            },
                            Icon { symbol }
                            span {
                                b { {t(name)} }
                                span { class: "muted", {t(note)} }
                            }
                            span { class: "go", {t("Download")} }
                        }
                    }
                }
            }
            p { class: "muted",
                {t("Windows and macOS warn about apps from outside their stores. On Windows choose More info, then Run anyway. On a Mac open System Settings, Privacy & Security, then Open Anyway.")}
            }
            p { class: "muted",
                {t("On an iPhone or iPad open this page in Safari, tap Share, then Add to Home Screen.")}
            }
        }
        Footer {}
    }
}

/// Offers to continue in the installed app, on a page that was opened from a link.
#[component]
pub fn OpenInApp(link: Link) -> Element {
    let mut asked = use_signal(|| false);
    if !platform::may_have_app() {
        return rsx! {};
    }
    rsx! {
        aside { class: "in-app",
            span {
                b { if asked() { {t("Nothing opened?")} } else { {t("Have the TailSend app?")} } }
                span { class: "muted",
                    if asked() { {t("The app may not be on this device. You can go on here, or get it.")} } else { {t("Continue there with the same link.")} }
                }
            }
            if asked() {
                a { class: "button", href: "/", target: "_blank", {t("Get the app")} }
            }
            button {
                class: "secondary",
                onclick: move |_| {
                    platform::open_in_app(&link);
                    spawn(async move {
                        // Time for the question of the browser, and for the app to come forward.
                        platform::sleep(std::time::Duration::from_secs(3)).await;
                        asked.set(true);
                    });
                },
                if asked() { {t("Try again")} } else { {t("Open in the app")} }
            }
        }
    }
}

/// Says what the site keeps. It sets no cookies, so there is nothing to ask consent for.
#[component]
pub fn Footer() -> Element {
    rsx! {
        footer { class: "legal",
            p {
                {t("No cookies and no tracking. TailSend keeps your name, your friends and unfinished downloads on this device only, because it cannot work without them.")}
            }
            nav { "aria-label": t("Legal"),
                for (name , page) in [(t("Privacy"), "/privacy"), (t("Terms"), "/terms"), (t("Report"), "/report")] {
                    a { key: "{name}", href: page, target: "_blank", "{name}" }
                }
            }
        }
    }
}
