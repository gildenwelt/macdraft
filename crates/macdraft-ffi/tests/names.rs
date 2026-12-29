//! Parameter names end up in the C header. Keywords of C break the build of the app, which is not
//! built on every system that runs the tests.

/// Of C and Objective-C. UniFFI escapes those of Swift itself.
const KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else",
    "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register",
    "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef",
    "union", "unsigned", "void", "volatile", "while", "bool", "id", "self", "nil", "YES", "NO",
];

#[test]
fn parameter_names_are_no_keywords() {
    let source = include_str!("../src/lib.rs");
    let mut found = Vec::new();
    for (at, _) in source.match_indices("pub fn ") {
        let rest = &source[at..];
        let Some(open) = rest.find('(') else { continue };
        let Some(close) = rest[open..].find(')') else { continue };
        let name = rest[7..open].trim();
        for parameter in rest[open + 1..open + close].split(',') {
            let Some((parameter, _)) = parameter.split_once(':') else { continue };
            let parameter = parameter.trim().trim_start_matches("mut ").trim();
            if KEYWORDS.contains(&parameter) {
                found.push(format!("{name}({parameter})"));
            }
        }
    }
    assert!(found.is_empty(), "keywords as parameter names: {found:?}");
}
