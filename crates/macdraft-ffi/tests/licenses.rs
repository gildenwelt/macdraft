//! The list of licences in the app names everything that is built in.

#[allow(dead_code)]
#[path = "../examples/licenses/packages.rs"]
mod packages;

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
