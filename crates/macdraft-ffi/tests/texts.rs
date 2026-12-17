//! Every text of the app exists in all languages. The Swift code cannot be built everywhere, but it
//! can be read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../platforms/macos")
}

/// String literals with every inserted value replaced by a placeholder.
fn literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.lines().filter(|line| !line.trim_start().starts_with("//")) {
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut text = String::new();
            while let Some(c) = chars.next().filter(|c| *c != '"') {
                if c != '\\' {
                    text.push(c);
                    continue;
                }
                if chars.next_if_eq(&'(').is_none() {
                    text.extend(chars.next());
                    continue;
                }
                let (mut depth, mut inner) = (1, String::new());
                for c in chars.by_ref() {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    if depth == 0 {
                        break;
                    }
                    inner.push(c);
                }
                // By convention, inserted numbers are converted or counted on the spot.
                let is_number = inner.starts_with("Int(") || inner.ends_with("ount");
                text.push_str(if is_number { "%lld" } else { "%@" });
            }
            found.push(text);
        }
    }
    found
}

fn translations(language: &str) -> BTreeMap<String, String> {
    let file = app().join(format!("Resources/{language}.lproj/Localizable.strings"));
    let text = std::fs::read_to_string(file).unwrap();
    let pair = |line: &str| {
        let (key, value) = line.strip_prefix('"')?.strip_suffix("\";")?.split_once("\" = \"")?;
        Some((key.to_owned(), value.to_owned()))
    };
    text.lines().filter_map(pair).collect()
}

#[test]
fn every_text_is_translated() {
    let mut used = BTreeSet::new();
    for file in std::fs::read_dir(app().join("Sources/macDraft")).unwrap() {
        let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
        // Texts for users start with a capital letter or a number. Others are names.
        let is_text = |t: &String| {
            t.starts_with(char::is_uppercase) || (t.starts_with("%lld ") && t.len() >= 12)
        };
        used.extend(literals(&source).into_iter().filter(is_text));
    }
    let (english, german) = (translations("en"), translations("de"));
    assert!(english.keys().eq(german.keys()), "both languages have the same keys");
    let known: BTreeSet<_> =
        english.keys().filter(|key| !key.starts_with("kind.")).cloned().collect();
    assert_eq!(used, known);
    for (key, value) in english.iter().chain(&german) {
        if !key.starts_with("kind.") {
            let count = |text: &str, what| text.matches(what).count();
            assert_eq!(count(key, "%lld"), count(value, "%lld"), "{key}");
            assert_eq!(count(key, "%@"), count(value, "%@"), "{key}");
        }
    }
}
