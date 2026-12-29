//! Writes the licences of everything that is built into the app into the file given as argument.

mod packages;

fn main() {
    let file = std::env::args().nth(1).expect("the file to write");
    let packages = packages::packages();
    std::fs::write(&file, packages::list(&packages)).expect("the file can be written");
    println!("Wrote the licences of {} packages to {file}", packages.len());
}
