mod format;
mod onboarding;
mod platform;
#[cfg(target_arch = "wasm32")]
mod receive;
mod send;

use dioxus::prelude::*;

static CSS: Asset = asset!("/assets/app.css");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut introducing = use_signal(|| !platform::introduced());
    rsx! {
        // On the web index.html has the title, and setting it here needs an `eval` the page forbids.
        if cfg!(target_os = "android") {
            document::Title { "TailSend" }
        }
        document::Stylesheet { href: CSS }
        Screen { on_help: move |_| introducing.set(true) }
        // A recipient came for the files, not for a tour of how to send.
        if introducing() && !is_receiving() {
            onboarding::Onboarding {
                on_done: move |_| {
                    platform::set_introduced();
                    introducing.set(false);
                },
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn is_receiving() -> bool {
    platform::opened_address().is_some()
}

#[cfg(not(target_arch = "wasm32"))]
fn is_receiving() -> bool {
    false
}

#[component]
fn Screen(on_help: EventHandler) -> Element {
    #[cfg(target_arch = "wasm32")]
    if let Some(address) = platform::opened_address() {
        return rsx! {
            receive::Receive { address }
        };
    }
    rsx! {
        send::Send { on_help }
    }
}

#[component]
fn Header(children: Element) -> Element {
    rsx! {
        header { class: "bar",
            span { class: "brand",
                Mark {}
                "TailSend"
            }
            {children}
        }
    }
}

/// Two devices and the line between them.
#[component]
fn Mark() -> Element {
    rsx! {
        svg { class: "mark", view_box: "0 0 24 24", "aria-hidden": "true",
            path { d: "M5 17 L17 5 M9 5 H17 V13", fill: "none" }
            circle { cx: "5", cy: "17", r: "2.4" }
        }
    }
}
