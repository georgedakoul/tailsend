use crate::profile::{NameField, PhotoButton};
use crate::{Ui, platform};
use dioxus::prelude::*;

const STEPS: [(&str, &str); 4] = [
    (
        "Choose anything",
        "Photos, videos, documents. Full quality, with no limit on size. Nothing is uploaded, your files stay on this device.",
    ),
    (
        "Send one link",
        "Share it in any chat or show the QR code. People open it in their browser and save what they want. They install nothing.",
    ),
    ("Keep it open", platform::KEEP_OPEN),
    (
        "Say who you are",
        "People who open your links see this name and photo. You can change them later in Profile.",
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
            button { class: "quiet skip", onclick: move |_| done(), "Skip" }
            div { class: "intro-body",
                if last {
                    PhotoButton {}
                } else {
                    Picture { step: step() }
                }
                div { "aria-live": "polite",
                    h1 { id: "intro-title", "{title}" }
                    p { class: "lead", "{text}" }
                    if step() == 2 && platform::can_install() {
                        p { class: "tip",
                            "To keep TailSend as an app, tap the Share button in Safari, then Add to Home Screen."
                        }
                    }
                }
                if last {
                    NameField {}
                }
            }
            div { class: "intro-foot",
                div { class: "dots", "aria-label": "Step {step() + 1} of {STEPS.len()}", role: "img",
                    for n in 0..STEPS.len() {
                        i { key: "{n}", class: if n == step() { "on" } }
                    }
                }
                button {
                    class: "primary",
                    autofocus: true,
                    onclick: move |_| if last { done() } else { step += 1 },
                    if last { "Get started" } else { "Next" }
                }
            }
        }
    }
}

#[component]
fn Picture(step: usize) -> Element {
    rsx! {
        svg { class: "picture", view_box: "0 0 240 160", "aria-hidden": "true",
            match step {
                0 => rsx! {
                    rect { class: "soft", x: "52", y: "38", width: "64", height: "84", rx: "10", transform: "rotate(-8 84 80)" }
                    rect { class: "soft", x: "124", y: "38", width: "64", height: "84", rx: "10", transform: "rotate(8 156 80)" }
                    rect { class: "card", x: "84", y: "28", width: "72", height: "96", rx: "12" }
                    path { class: "line", d: "M94 104 L112 82 L124 94 L134 84 L146 104" }
                    circle { class: "dot", cx: "134", cy: "56", r: "7" }
                },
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
