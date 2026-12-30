// Without this Windows opens a console behind the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod create;
mod format;
mod friends;
mod home;
#[cfg(target_arch = "wasm32")]
mod landing;
mod onboarding;
mod platform;
mod profile;
mod receive;
mod settings;
mod share;
mod support;
mod widgets;
mod words;

use dioxus::prelude::*;
use platform::State;
use std::time::Duration;
use tailsend_core::Link;
use widgets::{Icon, Mark, Symbol};
use words::t;

static CSS: Asset = asset!("/assets/app.css");

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Home,
    Friends,
    Profile,
    Support,
    /// Opened from another page, with a way back to it.
    Settings,
    Create,
    Share(u64),
    /// A folder someone shared, at `Ui::link`.
    Folder,
    /// Someone who may become a friend, behind the code in `Ui::link`.
    Person,
}

/// The state every page reads, and the page on show.
#[derive(Clone, Copy, PartialEq)]
pub struct Ui {
    pub state: Signal<State>,
    pages: Signal<Vec<Page>>,
    pub introducing: Signal<bool>,
    /// What the pages for folders and people are about.
    pub link: Signal<String>,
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

    /// Opens what a link leads to.
    pub fn follow(self, link: &Link) {
        let mut shown = self.link;
        shown.set(link.url());
        let page = match link {
            Link::Person(_) => Page::Person,
            _ => Page::Folder,
        };
        // Links open one after the other should not pile up behind the back button.
        if matches!(self.page(), Page::Person | Page::Folder) {
            self.replace(page);
        } else {
            self.open(page);
        }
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
        link: use_signal(String::new),
    };
    use_context_provider(|| ui);
    use_hook(platform::meet_again);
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
            #[cfg(feature = "desktop")]
            platform::raise_window();
            if let Some(link) = platform::take_opened() {
                ui.follow(&link);
            }
            platform::sleep(Duration::from_millis(100)).await;
        }
    });
    let language = use_memo(move || {
        let chosen = ui.state.read().settings.language.clone();
        words::speak(chosen.as_deref(), &platform::languages());
        words::current().code
    });
    use_effect(move || platform::set_page_language(language()));
    rsx! {
        // On the web index.html has the title, and setting it here needs an `eval` the page forbids.
        if cfg!(target_os = "android") {
            document::Title { "TailSend" }
        }
        document::Stylesheet { href: CSS }
        // Built anew when the language changes, because every text on it does.
        for language in [language()] {
            Screen { key: "{language}" }
        }
    }
}

#[component]
fn Screen() -> Element {
    #[cfg(target_arch = "wasm32")]
    if let Some(link) = platform::opened_link().filter(|link| !matches!(link, Link::Person(_))) {
        // A recipient came for the files, not for a tour of how to send.
        return rsx! {
            header { class: "bar",
                // A plain address leaves this share for the sender's side of the app.
                a { class: "brand", href: "/",
                    Mark {}
                    "TailSend"
                }
            }
            main {
                landing::OpenInApp { link: link.clone() }
                receive::Receive { link: link.url() }
                landing::Footer {}
            }
        };
    }
    let ui = use_context::<Ui>();
    let page = ui.page();
    rsx! {
        header { class: "bar",
            match page {
                Page::Home | Page::Friends | Page::Profile | Page::Support => rsx! {
                    span { class: "brand",
                        Mark {}
                        "TailSend"
                    }
                    Tabs { page }
                },
                Page::Settings | Page::Create | Page::Share(_) | Page::Folder | Page::Person => rsx! {
                    button { class: "quiet back", onclick: move |_| platform::go_back(),
                        Icon { symbol: Symbol::Back }
                        {t("Back")}
                    }
                },
            }
        }
        main {
            match page {
                Page::Home => rsx! {
                    home::Home {}
                },
                Page::Friends => rsx! {
                    friends::Friends {}
                },
                Page::Folder => rsx! {
                    receive::Receive { key: "{ui.link}", link: (ui.link)() }
                },
                Page::Person => rsx! {
                    div { key: "{ui.link}",
                        {open_in_app((ui.link)())}
                        friends::Meet { link: (ui.link)() }
                    }
                },
                Page::Profile => rsx! {
                    profile::ProfilePage {}
                },
                Page::Settings => rsx! {
                    settings::SettingsPage {}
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
        } else {
            friends::Question {}
        }
    }
}

#[component]
fn Tabs(page: Page) -> Element {
    let ui = use_context::<Ui>();
    let tabs = [
        (Page::Home, Symbol::Home, t("Home")),
        (Page::Friends, Symbol::People, t("Friends")),
        (Page::Profile, Symbol::Person, t("Profile")),
        (Page::Support, Symbol::Heart, t("Support")),
    ];
    rsx! {
        nav { class: "tabs", "aria-label": t("Pages"),
            // Google Play has its own rules for payments, so the Android app does not ask for support.
            for (tab , symbol , name) in tabs
                .into_iter()
                .filter(|(tab, ..)| !(cfg!(target_os = "android") && *tab == Page::Support))
            {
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

#[cfg(target_arch = "wasm32")]
fn open_in_app(link: String) -> Element {
    let link = Link::parse(&link);
    rsx! {
        if let Some(link) = link {
            landing::OpenInApp { link }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn open_in_app(_: String) -> Element {
    rsx! {}
}
