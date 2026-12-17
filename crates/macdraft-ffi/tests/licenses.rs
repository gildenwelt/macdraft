//! The licences of everything that is built into the app.

#[allow(dead_code)]
#[path = "../examples/licenses/packages.rs"]
mod packages;

/// Licences that were checked against that of macDraft (DEC-028).
const COMPATIBLE: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

/// Whether an SPDX expression can be fulfilled with compatible licences only.
fn is_compatible(expression: &str) -> bool {
    // Old packages separate alternatives by a slash.
    let spaced = expression.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut rest = words.as_slice();
    any(&mut rest) && rest.is_empty()
}

fn next_is(rest: &mut &[&str], word: &str) -> bool {
    let is_next = rest.first() == Some(&word);
    if is_next {
        *rest = &rest[1..];
    }
    is_next
}

fn any(rest: &mut &[&str]) -> bool {
    let mut result = all(rest);
    while next_is(rest, "OR") {
        result |= all(rest);
    }
    result
}

fn all(rest: &mut &[&str]) -> bool {
    let mut result = single(rest);
    while next_is(rest, "AND") {
        result &= single(rest);
    }
    result
}

fn single(rest: &mut &[&str]) -> bool {
    if next_is(rest, "(") {
        let result = any(rest);
        return next_is(rest, ")") && result;
    }
    let Some((name, after)) = rest.split_first() else { return false };
    *rest = after;
    if next_is(rest, "WITH") {
        let Some((exception, after)) = rest.split_first() else { return false };
        *rest = after;
        return COMPATIBLE.contains(&format!("{name} WITH {exception}").as_str());
    }
    COMPATIBLE.contains(name)
}

#[test]
fn the_list_of_licences_is_complete() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../platforms/macos/Resources/licenses.txt");
    let list = std::fs::read_to_string(file).unwrap();
    for package in packages::packages() {
        let title = package.title();
        let is_known = list.lines().any(|line| line.starts_with(&format!("{title}: ")));
        assert!(is_known, "{title} is missing, run make licenses");
    }
}

#[test]
fn all_licences_are_compatible() {
    for package in packages::packages() {
        let license = &package.license;
        assert!(is_compatible(license), "{}: \"{license}\" was not checked", package.title());
    }
}

#[test]
fn expressions_are_understood() {
    for good in [
        "MIT",
        "MIT/Apache-2.0",
        "GPL-3.0-only OR MIT",
        "(MIT OR GPL-2.0-only) AND Unicode-3.0",
        "Apache-2.0 WITH LLVM-exception",
    ] {
        assert!(is_compatible(good), "{good}");
    }
    for bad in [
        "",
        "GPL-3.0-only",
        "AGPL-3.0-or-later OR SSPL-1.0",
        "MIT AND GPL-3.0-only",
        "(MIT OR ISC) AND GPL-3.0-only",
        "MIT WITH something",
        "(MIT",
        "MIT ISC",
    ] {
        assert!(!is_compatible(bad), "{bad}");
    }
}
