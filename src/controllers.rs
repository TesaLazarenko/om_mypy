// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The classes among which Odoo looks for controllers.

use std::fs;
use std::path::Path;

use ruff_python_ast::Stmt;
use ruff_python_parser::parse_module;
use ruff_text_size::Ranged;

use crate::core::sources_of;

/// A class in a file of controllers.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) struct Class {
    /// The full name.
    pub(crate) name: String,
    /// The bases as the file writes them.
    bases: String,
}

/// The classes of a module that may be controllers: those of `controllers`, however the module
/// spells the name, and of the files next to its manifest.
pub(crate) fn read(module: &str, path: &Path) -> Vec<Class> {
    let mut files = sources_of(path, &["py"]);
    files.sort_unstable();
    let mut found = Vec::new();
    for file in files {
        let Some(inside) = file.strip_prefix(path).ok().and_then(Path::to_str) else {
            continue;
        };
        if inside.contains('/') && !inside.starts_with("control") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        let inside = inside.trim_end_matches(".py");
        let inside = inside.trim_end_matches("__init__").trim_end_matches('/');
        let mut package = format!("odoo.addons.{module}");
        for part in inside.split('/').filter(|part| !part.is_empty()) {
            package.push('.');
            package.push_str(part);
        }
        found.extend(classes(&package, &text));
    }
    found
}

fn classes(package: &str, text: &str) -> Vec<Class> {
    let Ok(module) = parse_module(text) else {
        return Vec::new();
    };
    let statements = module.syntax().body.iter();
    let classes = statements.filter_map(Stmt::as_class_def_stmt);
    let classes = classes.map(|class| {
        let bases = class.arguments.as_deref();
        let bases = bases.and_then(|bases| text.get(bases.range().to_std_range()));
        Class {
            name: format!("{package}.{}", class.name),
            bases: bases.unwrap_or_default().to_owned(),
        }
    });
    classes.collect()
}

#[cfg(test)]
mod tests {
    use super::classes;

    #[test]
    fn classes_have_full_names_and_bases() {
        let text = "class A(main.Shop, Mixin):\n    class Inner: pass\nclass B: pass\n";
        let found = classes("odoo.addons.shop.controllers.main", text);
        let found: Vec<_> = found.iter().map(|one| (&*one.name, &*one.bases)).collect();
        let package = "odoo.addons.shop.controllers.main";
        assert_eq!(found[0], (&*format!("{package}.A"), "(main.Shop, Mixin)"));
        assert_eq!(found[1], (&*format!("{package}.B"), ""));
    }
}
