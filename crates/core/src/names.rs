use std::collections::HashSet;

const MAX_BYTES: usize = 200;

/// Turns a name chosen by the other side into one that is safe to create in a folder.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if is_invisible(c) => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);
    if cleaned.is_empty() {
        return "file".into();
    }
    let (stem, extension) = split(cleaned);
    let extension = truncate(extension, 20);
    format!("{}{extension}", truncate(stem, MAX_BYTES - extension.len()))
}

/// Direction marks count too, because they can disguise `exe.jpg` as `gpj.exe`.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A person's or folder's name as the other side wrote it, made fit to show on one line.
pub fn display_name(name: &str) -> String {
    let visible: String = name.chars().filter(|c| !is_invisible(*c)).collect();
    visible.trim().chars().take(60).collect()
}

/// An image address for a base64 JPEG from the other side, unless it is something else.
pub fn picture_url(base64: &str) -> Option<String> {
    let valid = !base64.is_empty()
        && base64.len() < 1 << 20
        && base64
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    valid.then(|| format!("data:image/jpeg;base64,{base64}"))
}

/// `photo.jpg` becomes `photo (2).jpg`.
pub fn numbered(name: &str, n: usize) -> String {
    let (stem, extension) = split(name);
    format!("{stem} ({n}){extension}")
}

/// Safe names, with repeats numbered. Case is ignored, as Windows and macOS folders do.
pub fn unique_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    names
        .into_iter()
        .map(|name| {
            let base = safe_name(&name);
            let mut name = base.clone();
            let mut n = 1;
            while !seen.insert(name.to_lowercase()) {
                n += 1;
                name = numbered(&base, n);
            }
            name
        })
        .collect()
}

fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

fn truncate(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_cannot_leave_the_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name("C:\\a\0b.txt"), "C__a_b.txt");
        assert_eq!(safe_name("photo\u{202e}gpj.exe"), "photo_gpj.exe");
        for empty in ["", ".", "..", " . "] {
            assert_eq!(safe_name(empty), "file");
        }
    }

    #[test]
    fn long_and_greek_names_keep_their_extension() {
        assert_eq!(safe_name("Διακοπές 2026.jpg"), "Διακοπές 2026.jpg");
        let long = safe_name(&format!("{}.mp4", "ώ".repeat(500)));
        assert!(long.len() <= MAX_BYTES && long.ends_with(".mp4"));
        assert!(safe_name(&format!("a.{}", "x".repeat(900))).len() <= MAX_BYTES);
    }

    #[test]
    fn shown_text_is_one_short_visible_line() {
        assert_eq!(display_name("  Καλοκαίρι\n\u{202e}2026 "), "Καλοκαίρι2026");
        assert_eq!(display_name(&"ώ".repeat(500)).chars().count(), 60);
        assert_eq!(display_name("\u{202e}\n"), "");
        assert_eq!(
            picture_url("/9j/4A==").unwrap(),
            "data:image/jpeg;base64,/9j/4A=="
        );
        for bad in ["", "x\" onerror=", "a,b"] {
            assert_eq!(picture_url(bad), None);
        }
    }

    #[test]
    fn repeats_are_numbered() {
        let names = ["a.jpg", "A.jpg", "a (2).jpg", "a.jpg"].map(String::from);
        assert_eq!(
            unique_names(names),
            ["a.jpg", "A (2).jpg", "a (2) (2).jpg", "a (3).jpg"]
        );
    }
}
