// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! A quick look at whether any source has changed.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::core::{in_parallel, sources_of};
use crate::data;

/// A number that differs when a file that the core may read appears, goes away or changes.
pub(crate) fn stamp(odoo: &Path, addons: Vec<PathBuf>, ends: &[String]) -> u64 {
    let standard = [odoo.join("addons"), odoo.join("odoo").join("addons")];
    let directories = standard.into_iter().chain(addons);
    let mut roots: Vec<_> = directories.flat_map(|path| modules(&path)).collect();
    let package = odoo.join("odoo");
    let entries = fs::read_dir(&package).into_iter().flatten().flatten();
    roots.extend(
        entries
            .map(|entry| entry.path())
            .filter(|path| !path.ends_with("addons")),
    );
    roots.sort_unstable();
    let ends: Vec<_> = ends.iter().map(String::as_str).collect();
    let parts = in_parallel(&roots, |root| {
        let mut files = sources_of(root, &ends);
        files.extend(listed_among_assets(root, &ends));
        if root.is_file() {
            files.push(root.clone());
        }
        files.sort_unstable();
        let mut hasher = DefaultHasher::new();
        for file in files {
            if let Ok(found) = fs::metadata(&file) {
                let changed = (found.ctime(), found.ctime_nsec(), found.mtime());
                (file, found.ino(), found.size(), changed).hash(&mut hasher);
            }
        }
        hasher.finish()
    });
    let mut hasher = DefaultHasher::new();
    (env!("CARGO_PKG_VERSION"), roots, parts).hash(&mut hasher);
    hasher.finish()
}

/// The data files that the manifest of a module lists among those for browsers.
fn listed_among_assets(module: &Path, ends: &[&str]) -> Vec<PathBuf> {
    let files = data::listed(module).into_iter().map(PathBuf::from);
    files
        .filter(|file| file.iter().any(|part| part == "static"))
        .filter(|file| {
            file.extension()
                .is_some_and(|end| ends.iter().any(|one| end == *one))
        })
        .map(|file| module.join(file))
        .collect()
}

fn modules(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| path.join("__manifest__.py").is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::stamp;

    #[test]
    fn files_for_browsers_count_only_when_the_manifest_lists_them() {
        let root = tempfile::tempdir().unwrap();
        let module = root.path().join("addons").join("shop");
        fs::create_dir_all(module.join("static").join("src")).unwrap();
        let find = || {
            stamp(
                root.path(),
                Vec::new(),
                &["py".to_owned(), "xml".to_owned()],
            )
        };
        let changes = |file: &str, text: &str| {
            let before = find();
            fs::write(module.join(file), text).unwrap();
            before != find()
        };
        assert!(changes("__manifest__.py", "{'data': ['data/one.xml']}"));
        assert!(!changes("static/src/one.xml", "<odoo/>"));
        assert!(changes("one.xml", "<odoo/>"));
        assert!(changes("static/one.xml", "<odoo/>"));
        assert!(changes(
            "__manifest__.py",
            "{'data': ['./static/src/one.xml']}"
        ));
        assert!(changes("static/src/one.xml", "<odoo></odoo>"));
    }
}
