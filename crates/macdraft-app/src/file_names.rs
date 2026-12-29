//! Names of the files when several levels are exported at once (REQ-015).

use std::collections::HashSet;

/// Bytes of a name without its number and extension. Most systems allow 255.
const MAX_LENGTH: usize = 200;

/// One name for each level, made from the name of the map and of the level. All are different, also
/// for systems that ignore upper and lower case.
pub fn file_names(map: &str, levels: &[String], extension: &str) -> Vec<String> {
    let mut used = HashSet::new();
    let name = |level: &String| {
        let name = clean(&format!("{map} – {level}"));
        let numbered = (2..).map(|number| format!("{name} {number}"));
        let mut candidates = std::iter::once(name.clone()).chain(numbered);
        let free = candidates.find(|name| used.insert(name.to_lowercase()));
        format!("{}.{extension}", free.unwrap_or(name))
    };
    levels.iter().map(name).collect()
}

fn clean(name: &str) -> String {
    let replace = |c: char| if c.is_control() || "/\\:".contains(c) { '-' } else { c };
    let mut name: String = name.trim().chars().map(replace).collect();
    while name.len() > MAX_LENGTH {
        name.pop();
    }
    // Files that begin with a dot are invisible.
    if name.starts_with('.') {
        name.replace_range(..1, "-");
    }
    name.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_valid_and_different() {
        let levels = ["Cellar", "a/b:c\n", "cellar", "Cellar 2", "Cellar"].map(String::from);
        let names = file_names("Inn", &levels, "png");
        let expected =
            ["Inn – Cellar", "Inn – a-b-c", "Inn – cellar 2", "Inn – Cellar 2 2", "Inn – Cellar 3"];
        assert_eq!(names, expected.map(|name| format!("{name}.png")));
        let long = file_names(".x", &["ü".repeat(500), "ü".repeat(501)], "webp");
        assert!(long.iter().all(|name| name.len() < 255 && name.starts_with('-')));
        assert_ne!(long[0], long[1]);
    }
}
