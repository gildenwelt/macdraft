//! Lists the licences of everything that is built into the app. `make licenses` writes the list,
//! a test checks that it is complete.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The app is built for this system only (DEC-012).
const TARGET: &str = "aarch64-apple-darwin";
const START: &[&str] = &["license", "licence", "copying", "notice", "unlicense"];
/// Libraries in C lie in folders of the packages that use them.
const DEPTH: usize = 3;
/// For packages that name this licence but do not contain its text.
const MIT: &str = "\
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and \
associated documentation files (the \"Software\"), to deal in the Software without restriction, \
including without limitation the rights to use, copy, modify, merge, publish, distribute, \
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is \
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or \
substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT \
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND \
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, \
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT \
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.";
const MPL: &str = "\
This software is subject to the terms of the Mozilla Public License, v. 2.0. A copy of the licence \
is available at https://mozilla.org/MPL/2.0/. The source code is available at the address given \
above. macDraft uses it without changes.";
const APACHE: &str = "\
Licensed under the Apache License, Version 2.0. A copy of the licence is available at \
https://www.apache.org/licenses/LICENSE-2.0.";

pub struct Package {
    pub name: String,
    pub version: String,
    pub license: String,
    repository: String,
    authors: String,
    folder: PathBuf,
}

/// Packages that end up in the app: no tools for building or testing.
pub fn packages() -> Vec<Package> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo can be run");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("cargo writes JSON");
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let packages: BTreeMap<String, Value> =
        list(&metadata["packages"]).into_iter().map(|p| (text(&p["id"]), p)).collect();
    let nodes: BTreeMap<String, Value> =
        list(&metadata["resolve"]["nodes"]).into_iter().map(|n| (text(&n["id"]), n)).collect();

    let is_macro = |id: &str| {
        let targets = list(&packages[id]["targets"]);
        targets.iter().any(|t| list(&t["kind"]).contains(&"proc-macro".into()))
    };
    let root = packages.iter().find(|(_, p)| p["name"] == env!("CARGO_PKG_NAME"));
    let mut open = vec![root.expect("this package").0.clone()];
    let mut found = BTreeSet::new();
    while let Some(id) = open.pop() {
        if is_macro(&id) || !found.insert(id.clone()) {
            continue;
        }
        for dependency in list(&nodes[&id]["deps"]) {
            if list(&dependency["dep_kinds"]).iter().any(|kind| kind["kind"].is_null()) {
                open.push(text(&dependency["pkg"]));
            }
        }
    }
    let mut packages: Vec<Package> = found
        .iter()
        .map(|id| &packages[id])
        .filter(|package| !package["source"].is_null())
        .map(|package| Package {
            name: text(&package["name"]),
            version: text(&package["version"]),
            license: text(&package["license"]),
            repository: text(&package["repository"]),
            authors: list(&package["authors"]).iter().map(text).collect::<Vec<_>>().join(", "),
            folder: Path::new(&text(&package["manifest_path"])).parent().unwrap().to_owned(),
        })
        .collect();
    packages.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    packages
}

impl Package {
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

fn texts(folder: &Path, depth: usize, found: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if path.is_dir() {
            // Test data of a package is not part of the app.
            if depth > 0 && !["tests", "examples", "benches"].contains(&name.as_str()) {
                texts(&path, depth - 1, found);
            }
        } else if START.iter().any(|start| name.starts_with(start)) && !name.ends_with(".rs") {
            if let Ok(text) = fs::read_to_string(&path) {
                let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
                found.insert(lines.join("\n").trim_matches('\n').to_owned());
            }
        }
    }
}

pub fn list(packages: &[Package]) -> String {
    let mut out = String::from(
        "macDraft uses the following free software. The complete licence texts follow below.\n\n",
    );
    let mut users: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in packages {
        out += &format!("{}: {}\n{}\n", package.title(), package.license, package.repository);
        let mut found = BTreeSet::new();
        texts(&package.folder, DEPTH, &mut found);
        if found.is_empty() {
            let text = match package.license.as_str() {
                license if license.contains("MIT") => format!("The MIT License\n\n{MIT}"),
                license if license.contains("MPL-2.0") => MPL.to_owned(),
                license if license.contains("Apache-2.0") => APACHE.to_owned(),
                license => panic!("{}: no text for {license}", package.title()),
            };
            let authors = match package.authors.as_str() {
                "" => format!("the authors of {}", package.name),
                authors => authors.to_owned(),
            };
            found.insert(format!("Copyright (c) {authors}\n\n{text}"));
        }
        for text in found {
            users.entry(text).or_default().push(package.title());
        }
    }
    for (text, packages) in users {
        out += &format!("\n{}\n{}\n\n{text}\n", "-".repeat(60), packages.join(", "));
    }
    out
}
