//! The words people read, in their language. The English ones are in the code, and are the keys of
//! the files in `lang/`. A test finds what a file lacks.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Language {
    pub code: &'static str,
    /// As its speakers write it.
    pub name: &'static str,
    file: &'static str,
    /// Which of the forms between the bars of a text goes with a number.
    form: fn(usize) -> usize,
}

macro_rules! language {
    ($code:literal, $name:literal, $form:expr) => {
        Language {
            code: $code,
            name: $name,
            file: include_str!(concat!("../lang/", $code, ".json")),
            form: $form,
        }
    };
}

/// English first, because it is what remains when nothing else fits.
pub static LANGUAGES: [Language; 14] = [
    Language {
        code: "en",
        name: "English",
        file: "{}",
        form: one_or_more,
    },
    language!("sq", "Shqip", one_or_more),
    language!("bg", "Български", one_or_more),
    language!("de", "Deutsch", one_or_more),
    language!("el", "Ελληνικά", one_or_more),
    language!("es", "Español", one_or_more),
    language!("fr", "Français", |n| usize::from(n > 1)),
    language!("it", "Italiano", one_or_more),
    language!("nl", "Nederlands", one_or_more),
    language!("pl", "Polski", |n| match (n, n % 10, n % 100) {
        (1, ..) => 0,
        (_, 2..=4, tens) if !(12..=14).contains(&tens) => 1,
        _ => 2,
    }),
    language!("pt", "Português", one_or_more),
    language!("ro", "Română", |n| match (n, n % 100) {
        (1, _) => 0,
        (0, _) | (_, 1..=19) => 1,
        _ => 2,
    }),
    language!("tr", "Türkçe", one_or_more),
    language!("uk", "Українська", |n| match (n % 10, n % 100) {
        (_, 11..=14) => 2,
        (1, _) => 0,
        (2..=4, _) => 1,
        _ => 2,
    }),
];

fn one_or_more(n: usize) -> usize {
    usize::from(n != 1)
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn current() -> &'static Language {
    &LANGUAGES[CURRENT.load(Ordering::Relaxed)]
}

/// Uses the chosen language, or else the first of the system's that there is.
pub fn speak(chosen: Option<&str>, system: &[String]) {
    let wanted = chosen.into_iter().chain(system.iter().map(String::as_str));
    CURRENT.store(find(wanted), Ordering::Relaxed);
}

fn find<'a>(mut tags: impl Iterator<Item = &'a str>) -> usize {
    let known = |tag: &str| {
        let code = tag.split(['-', '_', '.', '@']).next()?.to_ascii_lowercase();
        LANGUAGES.iter().position(|language| language.code == code)
    };
    tags.find_map(known).unwrap_or(0)
}

type Words = HashMap<String, String>;

fn words(n: usize) -> &'static Words {
    static WORDS: [OnceLock<Words>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    WORDS[n].get_or_init(|| serde_json::from_str(LANGUAGES[n].file).unwrap_or_default())
}

/// The text in the current language.
pub fn t(text: &'static str) -> &'static str {
    let words = words(CURRENT.load(Ordering::Relaxed));
    words.get(text).map_or(text, String::as_str)
}

/// A text the Android side asks for. With bars it has forms for the number.
#[cfg(target_os = "android")]
pub fn say(text: &str, n: usize) -> String {
    let words = words(CURRENT.load(Ordering::Relaxed));
    count(words.get(text).map_or(text, String::as_str), n)
}

/// Marks a text that is shown with [`t`] somewhere else.
pub const fn k(text: &'static str) -> &'static str {
    text
}

/// A text with names in braces, and what goes there. What other people wrote goes last, so that
/// braces in it stay as they are.
pub fn tf(text: &'static str, parts: &[(&str, &str)]) -> String {
    fill(t(text), parts)
}

fn fill(text: &str, parts: &[(&str, &str)]) -> String {
    parts.iter().fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), value)
    })
}

/// A text with a number, from forms like `1 file|{n} files`.
pub fn n_of(n: usize, text: &'static str) -> String {
    count(t(text), n)
}

fn count(text: &str, n: usize) -> String {
    let forms: Vec<&str> = text.split('|').collect();
    let form = (current().form)(n).min(forms.len() - 1);
    fill(forms[form], &[("n", &n.to_string())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    /// Every text the code asks for, found by the functions that take one.
    fn asked(folder: &Path, texts: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                asked(&path, texts);
                continue;
            }
            if path.ends_with("words.rs") {
                continue;
            }
            let Ok(code) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (at, _) in code.match_indices('"') {
                let before = code[..at].trim_end();
                let calls = ["t(", "tf(", "k(", "n_of(", "say("];
                let called = calls.iter().any(|call| {
                    let rest = before.strip_suffix(call);
                    rest.is_some_and(|rest| {
                        !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_')
                    })
                });
                // The text is the second thing that `n_of` takes.
                let counted = before.ends_with(',')
                    && before
                        .rfind("n_of(")
                        .is_some_and(|from| !before[from..].contains(['"', ';']));
                if called || counted {
                    let text = &code[at + 1..];
                    let end = text.find('"').unwrap();
                    texts.insert(text[..end].to_owned());
                }
            }
        }
    }

    fn gaps(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|part| part.split('}').next())
            .collect()
    }

    #[test]
    fn every_language_has_every_text() {
        let home = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut texts = BTreeSet::new();
        asked(&home.join("src"), &mut texts);
        asked(&home.join("android"), &mut texts);
        assert!(texts.len() > 100, "only {} texts found", texts.len());
        if let Ok(list) = std::env::var("LIST_TEXTS") {
            std::fs::write(list, serde_json::to_string_pretty(&texts).unwrap()).unwrap();
        }
        let mut wrong = Vec::new();
        for (n, language) in LANGUAGES.iter().enumerate().skip(1) {
            let words: Words = serde_json::from_str(language.file).unwrap();
            assert_eq!(words.len(), super::words(n).len());
            for text in &texts {
                match words.get(text) {
                    None => wrong.push(format!("{} lacks: {text}", language.code)),
                    Some(said) => {
                        if gaps(said) != gaps(text) {
                            wrong.push(format!("{} has other gaps: {said}", language.code));
                        }
                        let forms = (0..200).map(language.form).max().unwrap() + 1;
                        if text.contains('|') && said.split('|').count() != forms {
                            wrong.push(format!("{} needs {forms} forms: {said}", language.code));
                        }
                    }
                }
            }
            let unused = words.keys().filter(|text| !texts.contains(*text));
            wrong.extend(unused.map(|text| format!("{} has unused: {text}", language.code)));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_language_is_found_by_how_systems_name_it() {
        let of = |tags: &[&str]| LANGUAGES[find(tags.iter().copied())].code;
        assert_eq!(of(&["el_GR.UTF-8"]), "el");
        assert_eq!(of(&["pt-BR", "en-US"]), "pt");
        assert_eq!(of(&["ja-JP", "fr-FR"]), "fr");
        assert_eq!(of(&["en-GB", "el-GR"]), "en");
        assert_eq!(of(&["C.UTF-8"]), "en");
        assert_eq!(of(&[]), "en");
    }

    #[test]
    fn numbers_choose_their_form() {
        let of = |code: &str, n| {
            let language = LANGUAGES.iter().find(|l| l.code == code).unwrap();
            (language.form)(n)
        };
        assert_eq!([0, 1, 2].map(|n| of("fr", n)), [0, 0, 1]);
        assert_eq!(
            [1, 2, 5, 12, 22, 25].map(|n| of("pl", n)),
            [0, 1, 2, 2, 1, 2]
        );
        assert_eq!([1, 0, 19, 20, 101].map(|n| of("ro", n)), [0, 1, 1, 2, 1]);
        assert_eq!(
            [1, 21, 11, 3, 13, 40].map(|n| of("uk", n)),
            [0, 0, 2, 1, 2, 2]
        );
    }

    #[test]
    fn gaps_are_filled() {
        assert_eq!(
            fill("{a} and {b}", &[("a", "1"), ("b", "{a}")]),
            "1 and {a}"
        );
        assert_eq!(n_of(1, "1 file|{n} files"), "1 file");
        assert_eq!(n_of(3, "1 file|{n} files"), "3 files");
    }
}
