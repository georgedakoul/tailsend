use crate::format;
use crate::platform::Picked;
use crate::words::{t, tf};
use dioxus::prelude::*;

/// The logo: a dot, and the way out of it.
#[component]
pub fn Mark() -> Element {
    rsx! {
        svg { class: "mark", view_box: "0 0 24 24", "aria-hidden": "true",
            path { d: "M5 17 L17 5 M9 5 H17 V13", fill: "none" }
            circle { cx: "5", cy: "17", r: "2.4" }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Symbol {
    Back,
    Camera,
    Heart,
    Home,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Laptop,
    Lock,
    People,
    Person,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Phone,
    Picture,
    Plus,
    Upload,
}

#[component]
pub fn Icon(symbol: Symbol) -> Element {
    let path = match symbol {
        Symbol::Back => "M15 5 L8 12 L15 19",
        Symbol::Camera => {
            "M4 8 H8 L9.5 5.5 H14.5 L16 8 H20 V18.5 H4 Z M12 10 A3 3 0 1 0 12 16 A3 3 0 1 0 12 10"
        }
        Symbol::Heart => {
            "M12 20 C5 15 3.5 12 3.5 9 A4.3 4.3 0 0 1 12 7.5 A4.3 4.3 0 0 1 20.5 9 C20.5 12 19 15 12 20 Z"
        }
        Symbol::Home => "M4 11 L12 4 L20 11 V20 H14.5 V14.5 H9.5 V20 H4 Z",
        Symbol::Laptop => "M5 5 H19 V15 H5 Z M2.5 18.5 H21.5",
        Symbol::Phone => "M7.5 3 H16.5 V21 H7.5 Z M11 18 H13",
        Symbol::Lock => "M6 11 H18 V20 H6 Z M8.5 11 V8 A3.5 3.5 0 0 1 15.5 8 V11",
        Symbol::People => {
            "M9 5 A3.2 3.2 0 1 0 9 11.4 A3.2 3.2 0 1 0 9 5 M3 19.5 C3 12.8 15 12.8 15 19.5 M15.5 5.3 A3.2 3.2 0 0 1 15.5 11 M17.5 14 C20 14.8 21 16.8 21 19.5"
        }
        Symbol::Person => "M12 4 A4 4 0 1 0 12 12 A4 4 0 1 0 12 4 M4.5 20 C4.5 13 19.5 13 19.5 20",
        Symbol::Picture => {
            "M4 5 H20 V19 H4 Z M4 16 L9 11 L13 15 L16 12.5 L20 16 M15.5 8.7 A0.8 0.8 0 1 0 15.6 8.7"
        }
        Symbol::Plus => "M12 5 V19 M5 12 H19",
        Symbol::Upload => "M12 16 V5 M7 10 L12 5 L17 10 M5 19 H19",
    };
    rsx! {
        svg { class: "icon", view_box: "0 0 24 24", "aria-hidden": "true",
            path { d: path }
        }
    }
}

/// A person's photo, or their first letter.
#[component]
pub fn Avatar(name: String, photo: Option<String>) -> Element {
    let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    rsx! {
        span { class: "avatar", "aria-hidden": "true",
            if let Some(src) = photo {
                img { src, alt: "" }
            } else {
                "{letter}"
            }
        }
    }
}

/// The picture of a share, drawn as a folder.
#[component]
pub fn FolderPicture(src: Option<String>) -> Element {
    rsx! {
        span { class: "folder", "aria-hidden": "true",
            span { class: "front",
                if let Some(src) = src {
                    img { src, alt: "" }
                }
            }
        }
    }
}

#[component]
pub fn Files(files: Vec<Picked>, on_remove: Option<EventHandler<u64>>) -> Element {
    rsx! {
        ul { class: "grid",
            for file in files {
                li { key: "{file.key}", class: "tile",
                    Preview { name: file.entry.name.clone(), mime: file.entry.mime.clone(), src: file.preview.as_deref().map(str::to_owned) }
                    if let Some(on_remove) = on_remove {
                        button {
                            class: "corner",
                            "aria-label": tf("Remove {name}", &[("name", &file.entry.name)]),
                            onclick: move |_| on_remove.call(file.key),
                            "×"
                        }
                    }
                    div { class: "caption",
                        span { class: "name", "{file.entry.name}" }
                        span { class: "muted", {format::size(file.entry.size)} }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Preview(name: String, mime: String, src: Option<String>) -> Element {
    rsx! {
        div { class: "preview",
            if let Some(src) = src {
                img { src, alt: "", loading: "lazy" }
            } else {
                span { class: "kind", {format::extension(&name)} }
            }
            if mime.starts_with("video/") {
                span { class: "play", "aria-label": t("Video"), role: "img", "▶\u{fe0e}" }
            }
        }
    }
}
