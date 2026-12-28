// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! A quick look at whether any source has changed.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::core::{files_with, in_parallel};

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
        let mut files = files_with(root.clone(), &ends);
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

fn modules(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| path.join("__manifest__.py").is_file())
        .collect()
}
