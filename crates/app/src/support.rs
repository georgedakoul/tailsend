use crate::platform;
use crate::widgets::{Icon, Symbol};
use crate::words::t;
use dioxus::prelude::*;

pub const SOURCE: &str = "https://github.com/georgedakoul/tailsend";
const SPONSOR: &str = "https://github.com/sponsors/georgedakoul";
const IDEAS: &str = "https://github.com/georgedakoul/tailsend/issues/new";
pub const PRIVACY: &str = "https://tailsend.koulouris.dev/privacy";
pub const TERMS: &str = "https://tailsend.koulouris.dev/terms";
pub const REPORT: &str = "https://tailsend.koulouris.dev/report";

#[component]
pub fn Support() -> Element {
    rsx! {
        section { class: "hero support",
            span { class: "heart",
                Icon { symbol: Symbol::Heart }
            }
            h1 { {t("Support TailSend")} }
            p { class: "lead",
                {t("TailSend is free, has no ads and keeps nothing about you. I build it in my own time. If it saves you some, you can help keep it going.")}
            }
            button { class: "primary big", onclick: move |_| platform::open_page(SPONSOR), {t("Support me on GitHub")} }
        }
        ul { class: "rows",
            li {
                button { class: "link-row", onclick: move |_| platform::open_page(SOURCE), {t("Star the project on GitHub")} }
            }
            li {
                button { class: "link-row", onclick: move |_| platform::open_page(IDEAS), {t("Report a problem or suggest an idea")} }
            }
        }
    }
}

/// Stands beside every button that offers something to others.
#[component]
pub fn Agree() -> Element {
    // One sentence for translators, with the two links where the braces are.
    let text = t("By going on you accept the {terms}. See {privacy}");
    let (before, rest) = text.split_once("{terms}").unwrap_or((text, ""));
    let (between, after) = rest.split_once("{privacy}").unwrap_or((rest, ""));
    rsx! {
        p { class: "agree",
            "{before}"
            button { onclick: move |_| platform::open_page(TERMS), {t("Terms")} }
            "{between}"
            button { onclick: move |_| platform::open_page(PRIVACY), {t("Privacy")} }
            "{after}"
        }
    }
}
