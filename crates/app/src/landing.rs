//! The parts of the first page that only a visitor of the website needs.

use crate::platform;
use crate::widgets::{Icon, Symbol};
use dioxus::prelude::*;

static SHOWCASE: Asset = asset!("/assets/showcase.jpg");

const APPS: [(Symbol, &str, &str, &str); 3] = [
    (
        Symbol::Phone,
        "Android",
        "APK, Android 10 or newer",
        "tailsend.apk",
    ),
    (
        Symbol::Laptop,
        "Linux",
        "AppImage, any system",
        "tailsend-linux.AppImage",
    ),
    (
        Symbol::Laptop,
        "Ubuntu and Debian",
        "Package, .deb",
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
            alt: "TailSend on a computer with four shared folders, and on a phone showing the photos of one of them",
        }
        section { class: "apps", "aria-labelledby": "apps-title",
            h2 { id: "apps-title", "Get the app" }
            p { class: "lead",
                "The website needs its page to stay open. The apps bring your shares back with the same link after a restart, and on Android they keep going while the phone is locked."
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
                                b { "{name}" }
                                span { class: "muted", "{note}" }
                            }
                            span { class: "go", "Download" }
                        }
                    }
                }
            }
            p { class: "muted",
                "On an iPhone or iPad open this page in Safari, tap Share, then Add to Home Screen."
            }
        }
    }
}
