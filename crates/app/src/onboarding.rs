use crate::profile::{NameField, PhotoButton};
use crate::support::Agree;
use crate::words::{k, t, tf};
use crate::{Ui, platform};
use dioxus::prelude::*;

const STEPS: [(&str, &str); 4] = [
    (
        k("Choose anything"),
        k(
            "Photos, videos, documents. Full quality, with no limit on size. Nothing is uploaded, your files stay on this device.",
        ),
    ),
    (
        k("Send one link"),
        k(
            "Share it in any chat or show the QR code. People open it in their browser and save what they want. They install nothing.",
        ),
    ),
    (k("Keep it open"), platform::KEEP_OPEN),
    (
        k("Say who you are"),
        k(
            "People who open your links see this name and photo. You can change them later in Profile.",
        ),
    ),
];

#[component]
pub fn Onboarding() -> Element {
    let ui = use_context::<Ui>();
    let mut step = use_signal(|| 0);
    let done = move || {
        let mut introducing = ui.introducing;
        platform::set_introduced();
        introducing.set(false);
    };
    let (title, text) = STEPS[step()];
    let last = step() == STEPS.len() - 1;
    rsx! {
        div { class: "intro", role: "dialog", "aria-modal": "true", "aria-labelledby": "intro-title",
            button { class: "quiet skip", onclick: move |_| done(), {t("Skip")} }
            div { class: "intro-body",
                if last {
                    PhotoButton {}
                } else {
                    Picture { step: step() }
                }
                div { "aria-live": "polite",
                    h1 { id: "intro-title", {t(title)} }
                    p { class: "lead", {t(text)} }
                    if step() == 2 && platform::can_install() {
                        p { class: "tip",
                            {t("To keep TailSend as an app, tap the Share button in Safari, then Add to Home Screen.")}
                        }
                    }
                }
                if last {
                    NameField {}
                }
            }
            div { class: "intro-foot",
                div { class: "dots", "aria-label": tf("Step {n} of {all}", &[("n", &(step() + 1).to_string()), ("all", &STEPS.len().to_string())]), role: "img",
                    for n in 0..STEPS.len() {
                        i { key: "{n}", class: if n == step() { "on" } }
                    }
                }
                button {
                    class: "primary",
                    autofocus: true,
                    onclick: move |_| if last { done() } else { step += 1 },
                    if last { {t("Get started")} } else { {t("Next")} }
                }
                Agree {}
            }
        }
    }
}

#[component]
fn Picture(step: usize) -> Element {
    use crate::home::photos;
    if step == 0 {
        return rsx! {
            div { class: "prints", "aria-hidden": "true",
                for src in [photos::BOAT, photos::HARBOUR, photos::VILLAGE] {
                    img { key: "{src}", src, alt: "" }
                }
            }
        };
    }
    rsx! {
        svg { class: "picture", view_box: "0 0 240 160", "aria-hidden": "true",
            match step {
                1 => rsx! {
                    path { class: "line dash", d: "M78 80 H162" }
                    rect { class: "card", x: "34", y: "36", width: "48", height: "88", rx: "10" }
                    rect { class: "card", x: "158", y: "36", width: "48", height: "88", rx: "10" }
                    circle { class: "dot", cx: "120", cy: "80", r: "9" }
                    path { class: "line", d: "M50 114 H66 M174 114 H190" }
                },
                _ => rsx! {
                    rect { class: "card", x: "88", y: "20", width: "64", height: "120", rx: "14" }
                    path { class: "line", d: "M112 128 H128" }
                    circle { class: "halo", cx: "120", cy: "72", r: "18" }
                    circle { class: "live", cx: "120", cy: "72", r: "8" }
                },
            }
        }
    }
}
