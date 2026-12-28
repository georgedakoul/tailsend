// Without this Windows opens a console behind the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod create;
mod format;
mod home;
#[cfg(target_arch = "wasm32")]
mod landing;
mod onboarding;
mod platform;
mod profile;
#[cfg(target_arch = "wasm32")]
mod receive;
mod share;
mod support;
mod widgets;

use dioxus::prelude::*;
use platform::State;
use std::time::Duration;
use widgets::{Icon, Mark, Symbol};

static CSS: Asset = asset!("/assets/app.css");

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Home,
    Profile,
    Support,
    /// Opened from another page, with a way back to it.
    Create,
    Share(u64),
}

/// The state every page reads, and the page on show.
#[derive(Clone, Copy, PartialEq)]
pub struct Ui {
    pub state: Signal<State>,
    pages: Signal<Vec<Page>>,
    pub introducing: Signal<bool>,
}

impl Ui {
    pub fn page(self) -> Page {
        self.pages.read().last().copied().unwrap_or(Page::Home)
    }

    /// Opens a page on top of this one.
    pub fn open(self, page: Page) {
        let mut pages = self.pages;
        pages.write().push(page);
        platform::went_forward();
    }

    /// Puts a page in the place of this one, so that back skips it.
    pub fn replace(self, page: Page) {
        let mut pages = self.pages;
        let mut pages = pages.write();
        pages.pop();
        pages.push(page);
    }

    fn switch(self, tab: Page) {
        let mut pages = self.pages;
        pages.set(vec![tab]);
    }
}

fn main() {
    #[cfg(feature = "desktop")]
    platform::run(App);
    #[cfg(not(feature = "desktop"))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let ui = Ui {
        state: use_signal(platform::state),
        pages: use_signal(|| vec![Page::Home]),
        introducing: use_signal(|| !platform::introduced()),
    };
    use_context_provider(|| ui);
    // Shares live outside the interface, because on Android they outlast the window.
    use_future(move || async move {
        let (mut state, mut pages) = (ui.state, ui.pages);
        loop {
            if state.peek().revision != platform::revision() {
                state.set(platform::state());
            }
            if platform::take_back() && pages.peek().len() > 1 {
                pages.write().pop();
            }
            platform::sleep(Duration::from_millis(100)).await;
        }
    });
    rsx! {
        // On the web index.html has the title, and setting it here needs an `eval` the page forbids.
        if cfg!(target_os = "android") {
            document::Title { "TailSend" }
        }
        document::Stylesheet { href: CSS }
        Screen {}
    }
}

#[component]
fn Screen() -> Element {
    #[cfg(target_arch = "wasm32")]
    if let Some(link) = platform::opened_link() {
        // A recipient came for the files, not for a tour of how to send.
        return rsx! {
            receive::Receive { link: link.url() }
        };
    }
    let ui = use_context::<Ui>();
    let page = ui.page();
    rsx! {
        header { class: "bar",
            match page {
                Page::Home | Page::Profile | Page::Support => rsx! {
                    span { class: "brand",
                        Mark {}
                        "TailSend"
                    }
                    Tabs { page }
                },
                Page::Create | Page::Share(_) => rsx! {
                    button { class: "quiet back", onclick: move |_| platform::go_back(),
                        Icon { symbol: Symbol::Back }
                        "Back"
                    }
                },
            }
        }
        main {
            match page {
                Page::Home => rsx! {
                    home::Home {}
                },
                Page::Profile => rsx! {
                    profile::ProfilePage {}
                },
                Page::Support => rsx! {
                    support::Support {}
                },
                Page::Create => rsx! {
                    create::Create {}
                },
                Page::Share(id) => rsx! {
                    share::SharePage { key: "{id}", id }
                },
            }
        }
        if (ui.introducing)() {
            onboarding::Onboarding {}
        }
    }
}

#[component]
fn Tabs(page: Page) -> Element {
    let ui = use_context::<Ui>();
    let tabs = [
        (Page::Home, Symbol::Home, "Home"),
        (Page::Profile, Symbol::Person, "Profile"),
        (Page::Support, Symbol::Heart, "Support"),
    ];
    rsx! {
        nav { class: "tabs", "aria-label": "Pages",
            for (tab , symbol , name) in tabs {
                button {
                    key: "{name}",
                    "aria-current": if tab == page { "page" },
                    onclick: move |_| ui.switch(tab),
                    Icon { symbol }
                    "{name}"
                }
            }
        }
    }
}
