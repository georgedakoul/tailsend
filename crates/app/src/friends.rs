use crate::platform;
use crate::share::LinkCard;
use crate::widgets::{Avatar, FolderPicture, Icon, Symbol};
use crate::words::{t, tf};
use crate::{Ui, format};
use dioxus::prelude::*;
use tailsend_core::friends::{Bond, Book, Card, Change, Friend, Received};
use tailsend_core::{Code, Link, picture_url};

#[component]
pub fn Friends() -> Element {
    let ui = use_context::<Ui>();
    use_hook(platform::meet);
    let state = ui.state.read();
    let book = &state.book;
    if state.book_busy {
        return rsx! {
            section { class: "hero",
                h1 { {t("Friends are open in another tab")} }
                p { class: "lead", {t("Close the other TailSend tab, then load this page again.")} }
            }
        };
    }
    let of = |bond| {
        book.friends
            .iter()
            .filter(move |friend| friend.bond == bond)
    };
    rsx! {
        div { class: "heading",
            h1 { {t("Friends")} }
            p { class: "lead", {t("Share folders with people you know, without sending a link.")} }
        }
        if of(Bond::Asking).count() > 0 {
            section { class: "block",
                h2 { {t("Friend requests")} }
                ul { class: "people",
                    for friend in of(Bond::Asking) {
                        Request { key: "{friend.code}", friend: friend.clone() }
                    }
                }
            }
        }
        SharedWithMe {}
        if of(Bond::Friends).count() + of(Bond::Asked).count() > 0 {
            section { class: "block",
                h2 { {t("Your friends")} }
                ul { class: "people",
                    for friend in of(Bond::Friends).chain(of(Bond::Asked)) {
                        Known { key: "{friend.code}", friend: friend.clone() }
                    }
                }
            }
        }
        if platform::CAN_FIND_NEARBY {
            People {}
        }
        section { class: "block",
            h2 { {t("Add a friend")} }
            p { class: "muted", {t("Open the link they send you, or let them scan the code on your Profile page.")} }
            AddByLink {}
        }
    }
}

/// The code that others scan to become a friend.
#[component]
pub fn MyCode() -> Element {
    let ui = use_context::<Ui>();
    use_hook(platform::meet);
    let code = Code::parse(&ui.state.read().book.code);
    rsx! {
        if let Some(code) = code {
            section { class: "block",
                h2 { {t("Your code")} }
                div { class: "open my-code",
                    LinkCard { link: Link::Person(code).url() }
                }
                p { class: "notice",
                    {t("Someone with your code can only ask. They see your name, and nothing else until you accept.")}
                }
            }
        }
    }
}

/// The photo of a friend. Nobody else gets one shown: a picture is data from their device, and that
/// waits until they are accepted.
fn photo_of(friend: &Friend) -> Option<String> {
    let photo = friend.person.photo.as_deref();
    photo
        .filter(|_| friend.bond == Bond::Friends)
        .and_then(picture_url)
}

#[component]
fn Request(friend: Friend) -> Element {
    let (yes, no) = (friend.code.clone(), friend.code.clone());
    let name = &friend.person.name;
    rsx! {
        li {
            Avatar { name: name.clone() }
            span { class: "who name", "{name}" }
            button { class: "secondary small", onclick: move |_| platform::change_book(Change::Remove(no.clone())), {t("Decline")} }
            button { class: "primary small", onclick: move |_| platform::change_book(Change::Accept(yes.clone())), {t("Accept")} }
        }
    }
}

#[component]
fn Known(friend: Friend) -> Element {
    let mut removing = use_signal(|| false);
    let code = friend.code.clone();
    let name = &friend.person.name;
    rsx! {
        li {
            Avatar { name: name.clone(), photo: photo_of(&friend) }
            span { class: "who",
                span { class: "name", "{name}" }
                if friend.bond == Bond::Asked {
                    span { class: "muted", {t("Has not answered yet")} }
                }
            }
            if removing() {
                button { class: "secondary small", onclick: move |_| removing.set(false), {t("Keep")} }
                button { class: "danger small", onclick: move |_| platform::change_book(Change::Remove(code.clone())), {t("Remove")} }
            } else {
                button { class: "quiet small", "aria-label": tf("Remove {name}", &[("name", name)]), onclick: move |_| removing.set(true), {t("Remove")} }
            }
        }
    }
}

/// People who are close enough for Bluetooth and want to be found.
#[component]
fn People() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let nearby = &state.nearby;
    let on = state.settings.nearby;
    let new = |card: &&Card| {
        let known = state.book.friend(&card.code);
        known.is_none_or(|friend| friend.bond == Bond::Asking)
    };
    rsx! {
        section { class: "block",
            label { class: "switch-row",
                span {
                    b { {t("Visible nearby")} }
                    span { class: "muted",
                        {t("Finds people around you over Bluetooth, and lets them find you by name, until you turn it off. You hear once of each new person.")}
                    }
                }
                input {
                    r#type: "checkbox",
                    role: "switch",
                    checked: on,
                    onchange: move |_| platform::set_nearby(!on),
                }
            }
            if let Some(trouble) = &nearby.trouble {
                p { class: "notice bad", role: "alert", "{trouble}" }
            }
            if on {
                ul { class: "people", "aria-live": "polite",
                    for card in nearby.found.iter().filter(new) {
                        Found { key: "{card.code}", card: card.clone() }
                    }
                    li { class: "searching",
                        i { class: "spinner" }
                        span { class: "muted", {t("Looking for people who turned this on too")} }
                    }
                }
            }
        }
    }
}

#[component]
fn Found(card: Card) -> Element {
    let name = card.person.name.clone();
    rsx! {
        li {
            Avatar { name: name.clone() }
            span { class: "who name", "{name}" }
            button { class: "primary small", onclick: move |_| platform::change_book(Change::Ask(card.clone())), {t("Add friend")} }
        }
    }
}

#[component]
fn AddByLink() -> Element {
    let ui = use_context::<Ui>();
    let mut wrong = use_signal(|| false);
    rsx! {
        div { class: "fields",
            label { r#for: "friend-link", {t("A friend's link")} }
            input {
                id: "friend-link",
                placeholder: "tailsend.koulouris.dev/#@…",
                autocomplete: "off",
                oninput: move |event| {
                    let text = event.value();
                    match Link::parse(&text) {
                        Some(link @ Link::Person(_)) => {
                            wrong.set(false);
                            ui.follow(&link);
                        }
                        // Said once it is long enough to be a link that leads elsewhere.
                        _ => wrong.set(text.trim().len() > 20),
                    }
                },
            }
            if wrong() {
                p { class: "notice bad", {t("This is not a friend's link. It has an @ after the #.")} }
            }
        }
    }
}

/// Who a friend's link leads to.
#[component]
pub fn Meet(link: String) -> Element {
    let ui = use_context::<Ui>();
    let code = match Link::parse(&link) {
        Some(Link::Person(code)) => code.as_str().to_owned(),
        _ => String::new(),
    };
    let asked = code.clone();
    use_hook(move || platform::look(asked));
    let state = ui.state.read();
    let looked = state.looked.as_ref().filter(|(about, _)| *about == code);
    let retry = code.clone();
    match looked {
        None => rsx! {
            section { class: "hero", "aria-live": "polite",
                i { class: "spinner" }
                h1 { {t("Looking them up")} }
            }
        },
        Some((_, None)) => rsx! {
            section { class: "hero", "aria-live": "polite",
                h1 { {t("They are not reachable")} }
                p { class: "lead", {t("Ask them to open TailSend, then try again.")} }
                button { class: "primary big", onclick: move |_| platform::look(retry.clone()), {t("Try again")} }
            }
        },
        Some((_, Some(card))) => {
            let bond = state.book.friend(&card.code).map(|friend| friend.bond);
            let name = card.person.name.clone();
            let me = card.code == state.book.code;
            let ask = card.clone();
            rsx! {
                section { class: "profile", "aria-live": "polite",
                    span { class: "cover photo",
                        Avatar { name: name.clone() }
                    }
                    h1 { "{name}" }
                    match bond {
                        _ if me => rsx! {
                            p { class: "notice", {t("This is you.")} }
                        },
                        Some(Bond::Friends) => rsx! {
                            p { class: "notice good", {t("You are friends.")} }
                        },
                        Some(Bond::Asked) => rsx! {
                            p { class: "notice good", {tf("Request sent. {name} has to accept it.", &[("name", &name)])} }
                        },
                        _ => rsx! {
                            p { class: "notice", {t("Friends can offer each other folders. You choose what to accept, every time.")} }
                            button { class: "primary big", onclick: move |_| platform::change_book(Change::Ask(ask.clone())),
                                Icon { symbol: Symbol::Plus }
                                {t("Add friend")}
                            }
                        },
                    }
                }
            }
        }
    }
}

fn accepted(book: &Book) -> impl Iterator<Item = (&Friend, &Received)> {
    let folders = book.friends.iter();
    folders.flat_map(|friend| {
        let yes = friend.offers.iter().filter(|o| o.answer == Some(true));
        yes.map(move |offer| (friend, offer))
    })
}

pub fn has_folders(book: &Book) -> bool {
    accepted(book).next().is_some()
}

/// The folders of friends that were accepted and are still open.
#[component]
pub fn SharedWithMe() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    if !has_folders(&state.book) {
        return rsx! {};
    }
    rsx! {
        section { class: "block",
            h2 { {t("Shared with you")} }
            ul { class: "folders",
                for (friend , received) in accepted(&state.book) {
                    OfferedFolder { key: "{friend.code}-{received.offer.id}", friend: friend.person.name.clone(), received: received.clone() }
                }
            }
        }
    }
}

#[component]
fn OfferedFolder(friend: String, received: Received) -> Element {
    let ui = use_context::<Ui>();
    let offer = received.offer;
    let link = Link::parse(&offer.link);
    let files = format::files(offer.count);
    rsx! {
        li {
            button {
                class: "folder-card",
                disabled: link.is_none(),
                onclick: move |_| if let Some(link) = &link { ui.follow(link) },
                FolderPicture { src: offer.cover.as_deref().and_then(picture_url) }
                span { class: "name title", if offer.name.is_empty() { {t("Opening…")} } else { "{offer.name}" } }
                span { class: "muted", "{files}, {format::size(offer.size)}" }
                span { class: "muted state",
                    i { class: "dot" }
                    span { class: "name", {tf("From {name}", &[("name", &friend)])} }
                }
            }
        }
    }
}

/// Asks about whatever a friend wants, wherever the person is in the app. It says who and how much,
/// and nothing the other side could dress up.
#[component]
pub fn Question() -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let waiting = state.book.friends.iter().find_map(|friend| {
        if friend.bond == Bond::Asking {
            return Some((friend, None));
        }
        let open = friend.offers.iter().find(|offer| offer.answer.is_none());
        open.map(|received| (friend, Some(received.offer.clone())))
    });
    let Some((friend, offer)) = waiting else {
        return rsx! {};
    };
    let name = friend.person.name.clone();
    let answer = {
        let (code, id) = (friend.code.clone(), offer.as_ref().map(|offer| offer.id));
        move |accept| {
            let code = code.clone();
            platform::change_book(match (id, accept) {
                (Some(id), _) => Change::Answer { code, id, accept },
                (None, true) => Change::Accept(code),
                (None, false) => Change::Remove(code),
            });
        }
    };
    let decline = answer.clone();
    let photo = photo_of(friend);
    rsx! {
        div { class: "sheet-back",
            div { key: "{friend.code}{offer.is_some()}", class: "sheet", role: "alertdialog", "aria-modal": "true", "aria-labelledby": "question",
                Avatar { name: name.clone(), photo }
                h2 { id: "question",
                    if offer.is_some() {
                        {tf("{name} wants to share files with you", &[("name", &name)])}
                    } else {
                        {tf("{name} wants to be your friend", &[("name", &name)])}
                    }
                }
                p { class: "muted",
                    if let Some(offer) = &offer {
                        "{format::files(offer.count)}, {format::size(offer.size)}. "
                        {t("Nothing opens unless you accept.")}
                    } else {
                        {t("Only accept people you know. Friends can offer you folders, and you decide about each one.")}
                    }
                }
                div { class: "row",
                    button { class: "secondary big", onclick: move |_| decline(false), {t("Decline")} }
                    button { class: "primary big", autofocus: true, onclick: move |_| answer(true), {t("Accept")} }
                }
            }
        }
    }
}

/// Chooses friends for a share that is being made.
#[component]
pub fn Invited(chosen: Vec<String>, on_change: EventHandler<(String, bool)>) -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let mut friends = state
        .book
        .friends
        .iter()
        .filter(|f| f.bond == Bond::Friends)
        .peekable();
    if friends.peek().is_none() {
        return rsx! {};
    }
    rsx! {
        fieldset { class: "choices",
            legend { {t("Offer it to friends")} }
            for friend in friends {
                label { key: "{friend.code}",
                    input {
                        r#type: "checkbox",
                        checked: chosen.contains(&friend.code),
                        onchange: {
                            let (code, invited) = (friend.code.clone(), !chosen.contains(&friend.code));
                            move |_| on_change.call((code.clone(), invited))
                        },
                    }
                    span {
                        Avatar { name: friend.person.name.clone(), photo: photo_of(friend) }
                        "{friend.person.name}"
                    }
                }
            }
        }
    }
}

/// The friends of an open share, and what each of them said.
#[component]
pub fn Answers(id: u64) -> Element {
    let ui = use_context::<Ui>();
    let state = ui.state.read();
    let answers = state.book.mine.get(&id).map(|mine| mine.answers.clone());
    let answers = answers.unwrap_or_default();
    let chosen: Vec<String> = answers.keys().cloned().collect();
    let said = |code: &str| match answers.get(code) {
        Some(Some(true)) => Some(("good", t("Accepted"))),
        Some(Some(false)) => Some(("bad", t("Declined"))),
        Some(None) => Some(("", t("Waiting for an answer"))),
        None => None,
    };
    rsx! {
        Invited { chosen, on_change: move |(code, invited)| {
            platform::change_book(Change::Invite { id, code, invited });
        } }
        if !answers.is_empty() {
            ul { class: "people answers", "aria-live": "polite",
                for friend in state.book.friends.iter() {
                    if let Some((tone, text)) = said(&friend.code) {
                        li { key: "{friend.code}",
                            Avatar { name: friend.person.name.clone(), photo: photo_of(friend) }
                            span { class: "who name", "{friend.person.name}" }
                            span { class: "notice {tone}", "{text}" }
                        }
                    }
                }
            }
        }
    }
}
