// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! A directory in which mypy finds every module as `odoo.addons.<name>`.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process;

use om_struct::{Problem, Snapshot};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use ruff_python_ast::{Expr, Stmt};
use ruff_python_parser::parse_module;

use crate::stub::MODELS;

/// Lies in a directory that this module made, so it may be replaced.
const MARK: &str = ".om_mypy";

/// How the names of entries begin that are not in their place yet.
const TEMPORARY: &str = ".new-";

/// What Python gets: the names of the modules that `addons` hold, messages about manifests that
/// cannot be read, and why Odoo does not load some modules.
pub(crate) type Laid = (Vec<String>, Vec<String>, HashMap<String, String>);

/// What editors read in such a directory.
pub(crate) struct Stubs {
    /// The stub of the models.
    pub(crate) models: String,
    /// Changed files of the package `odoo`, by their paths in it.
    pub(crate) files: HashMap<PathBuf, String>,
}

/// Makes the directory. What is already right stays as it is, so that commands that run at the same
/// time do not disturb each other.
pub(crate) fn lay_out(
    snapshot: &Snapshot,
    odoo: &Path,
    addons: &[PathBuf],
    root: &Path,
    stubs: Option<&Stubs>,
) -> PyResult<Laid> {
    let package = root.join("odoo");
    if package.exists() && !root.join(MARK).exists() {
        let message = format!("{} was not made by om_mypy", root.display());
        return Err(PyValueError::new_err(message));
    }
    // The mark comes first: another command that sees the package looks for it.
    fs::create_dir_all(root)?;
    Directory::new(root).write(MARK, "")?;
    let modules = package.join("addons");
    fs::create_dir_all(&modules)?;

    let changed = stubs.map(|stubs| &stubs.files);
    let mut top = Directory::new(&package);
    top.names.insert("addons".into());
    for entry in fs::read_dir(odoo.join("odoo"))? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(files) =
            changed.filter(|files| files.keys().any(|path| path.starts_with(&name)))
        {
            write_changed(&entry.path(), &package, Path::new(&name), files)?;
            top.names.insert(name);
        } else if name != "addons" && name != "__pycache__" {
            top.link(name, &fs::canonicalize(entry.path())?)?;
        }
    }
    if let Some(stubs) = stubs {
        Directory::new(root).write(&format!("{MODELS}.pyi"), &stubs.models)?;
    }
    if !top.names.contains(OsStr::new("__init__.py")) {
        top.write("__init__.pyi", &package_names(odoo)?)?;
        top.names.insert("__init__.pyi".into());
    }
    top.remove_others()?;

    let mut inner = Directory::new(&modules);
    inner.write("__init__.py", "")?;
    inner.names.insert("__init__.py".into());
    let mut names = Vec::new();
    for module in snapshot.modules() {
        inner.link(module.name().into(), &fs::canonicalize(module.path())?)?;
        let is_own = Path::new(module.path())
            .parent()
            .and_then(|parent| fs::canonicalize(parent).ok())
            .is_some_and(|parent| addons.contains(&parent));
        if is_own {
            names.push(module.name().to_owned());
        }
    }
    inner.remove_others()?;
    Ok((names, unreadable(snapshot, addons), unavailable(snapshot)))
}

/// Writes a changed file in the place of a link; a directory with such files gets links to others.
fn write_changed(
    source: &Path,
    package: &Path,
    inside: &Path,
    files: &HashMap<PathBuf, String>,
) -> io::Result<()> {
    let place = package.join(inside);
    if let Some(text) = files.get(inside) {
        let name = inside.to_string_lossy();
        return Directory::new(package).write(&name, text);
    }
    fs::create_dir_all(&place)?;
    let mut directory = Directory::new(&place);
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(text) = files.get(&inside.join(&name)) {
            directory.write(&name.to_string_lossy(), text)?;
            directory.names.insert(name);
        } else if name != "__pycache__" {
            directory.link(name, &fs::canonicalize(entry.path())?)?;
        }
    }
    directory.remove_others()
}

/// The modules that depend on something that is not here, each with the reason.
pub(crate) fn unavailable(snapshot: &Snapshot) -> HashMap<String, String> {
    let reason = |problem| match problem {
        Problem::UnavailableModule { module, reason, .. } => {
            Some((module.to_string(), reason.to_string()))
        }
        _ => None,
    };
    snapshot.problems().into_iter().filter_map(reason).collect()
}

/// Messages about modules in the directories that Odoo cannot load for their manifests.
fn unreadable(snapshot: &Snapshot, addons: &[PathBuf]) -> Vec<String> {
    let is_own = |manifest: &Path| {
        let directory = manifest.parent().and_then(Path::parent);
        let directory = directory.and_then(|path| fs::canonicalize(path).ok());
        directory.is_some_and(|path| addons.contains(&path))
    };
    let message = |problem| match problem {
        Problem::UnreadableManifest {
            path,
            line,
            message,
            ..
        } if is_own(&path) => Some(format!(
            "{}:{line}: error: Odoo cannot read the manifest: {message}  [syntax]",
            path.display()
        )),
        _ => None,
    };
    snapshot
        .problems()
        .into_iter()
        .filter_map(message)
        .collect()
}

/// A directory and the names that belong into it.
struct Directory<'p> {
    path: &'p Path,
    names: HashSet<OsString>,
}

impl<'p> Directory<'p> {
    fn new(path: &'p Path) -> Self {
        Self {
            path,
            names: HashSet::new(),
        }
    }

    fn link(&mut self, name: OsString, target: &Path) -> io::Result<()> {
        let link = self.path.join(&name);
        self.names.insert(name);
        if fs::read_link(&link).is_ok_and(|current| current == target) {
            return Ok(());
        }
        self.replace(&link, |new| symlink(target, new))
    }

    fn write(&self, name: &str, text: &str) -> io::Result<()> {
        let file = self.path.join(name);
        if fs::read_to_string(&file).is_ok_and(|current| current == text) {
            return Ok(());
        }
        self.replace(&file, |new| fs::write(new, text))
    }

    /// Puts a new entry in the place of the old one in one step.
    fn replace(&self, at: &Path, make: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
        let new = self.path.join(format!("{TEMPORARY}{}", process::id()));
        make(&new)?;
        fs::rename(&new, at)
    }

    /// Removes the links that an older run left.
    fn remove_others(&self) -> io::Result<()> {
        for entry in fs::read_dir(self.path)? {
            let entry = entry?;
            let name = entry.file_name();
            let is_temporary = name.to_string_lossy().starts_with(TEMPORARY);
            if self.names.contains(&name) || is_temporary || entry.file_type()?.is_dir() {
                continue;
            }
            match fs::remove_file(entry.path()) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Since 19.0 `odoo` has no `__init__.py`: `odoo/init.py` puts names on it with
/// `odoo.Command = Command`. The text of a stub with the same names.
fn package_names(odoo: &Path) -> io::Result<String> {
    let source = fs::read_to_string(odoo.join("odoo").join("init.py"))?;
    let Ok(module) = parse_module(&source) else {
        return Ok(String::new());
    };
    let body = &module.syntax().body;
    let bound: Vec<_> = body.iter().filter_map(bound_name).collect();
    let mut stub = String::new();
    for statement in body {
        let Stmt::ImportFrom(import) = statement else {
            continue;
        };
        let from = import.module.as_ref().map_or("", |name| name.as_str());
        let dots = ".".repeat(usize::try_from(import.level).unwrap_or(0));
        for alias in &import.names {
            let name = alias.name.as_str();
            if bound.contains(&name) {
                for part in ["from ", &dots, from, " import ", name, " as ", name, "\n"] {
                    stub.push_str(part);
                }
            }
        }
    }
    Ok(stub)
}

/// The name in `odoo.name = …`.
fn bound_name(statement: &Stmt) -> Option<&str> {
    let Stmt::Assign(assign) = statement else {
        return None;
    };
    match assign.targets.first()? {
        Expr::Attribute(target) => Some(target.attr.as_str()),
        _ => None,
    }
}
