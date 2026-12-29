// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What a field holds.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use om_struct::{FieldRef, Gap, Snapshot, Value, Version, View};
use pyo3::prelude::*;
use ruff_python_ast::{Expr, Stmt};
use ruff_python_parser::parse_module;

/// The type of a field, apart from the classes of mypy.
#[pyclass(frozen, get_all, module = "om_mypy._native")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldType {
    /// The kind as Odoo names it.
    pub(crate) kind: String,
    /// What a read gives: the name of a type of Python, `records`, `reference` or `any`.
    pub(crate) value: &'static str,
    /// Whether an empty field reads as `False`.
    pub(crate) is_optional: bool,
    /// The model of the records, or none when only code knows it.
    pub(crate) comodel: Option<String>,
    /// The keys of a selection, written as literals.
    pub(crate) keys: Option<Vec<String>>,
    /// The types that an assignment and `create` take; `any` for everything.
    pub(crate) accepts: Vec<&'static str>,
}

/// Fields that Odoo fills on every record itself.
const ALWAYS_FILLED: [&str; 3] = ["create_date", "write_date", "display_name"];

impl FieldType {
    pub(crate) fn new(field: &FieldRef<'_>, version: Version) -> Self {
        let value = match field.kind() {
            "binary" | "image" if version >= Version::V20 => "BinaryValue",
            _ => value_of(field),
        };
        let has_empty_value = !matches!(
            value,
            "int" | "float" | "bool" | "records" | "BinaryValue" | "any"
        );
        Self {
            kind: field.kind().to_owned(),
            value,
            is_optional: has_empty_value
                && !is_set(field, "required")
                && !ALWAYS_FILLED.contains(&field.name()),
            comodel: comodel(field),
            keys: keys(field),
            accepts: if value == "BinaryValue" && field.name() == "raw" {
                vec!["BinaryValue", "bytes", "str", "bool", "none"]
            } else if field.kind() == "many2one_reference" {
                vec!["int", "model", "empty", "none"]
            } else {
                accepts(value)
            },
        }
    }
}

impl FieldType {
    /// The types that `read` gives. An empty many2one gives `False`, but code mostly knows that it
    /// is not empty, so there `any` stands for it.
    pub(crate) fn read(&self, load: &str) -> Vec<&'static str> {
        let value = match (self.kind.as_str(), self.value) {
            ("many2one", _) => match load {
                "names" => return vec!["pair", "any"],
                "ids" => return vec!["int", "any"],
                _ => "any",
            },
            ("one2many" | "many2many", _) => "ids",
            ("reference", _) => "str",
            // The context decides whether it is the content or its size.
            (_, "bytes" | "BinaryValue") => "any",
            (_, value) => value,
        };
        if self.is_optional && value != "any" {
            vec![value, "false"]
        } else {
            vec![value]
        }
    }
}

/// What Odoo converts to the value of the field.
fn accepts(value: &str) -> Vec<&'static str> {
    match value {
        "str" => vec![
            "str",
            "LazyGettext",
            "float",
            "date",
            "UUID",
            "list",
            "dict",
            "bool",
            "none",
        ],
        // `bool` is a kind of `int`, and in a list of its own it misleads `sum`.
        "int" => vec!["int", "empty", "none"],
        "float" => vec!["float", "empty", "none"],
        "date" | "datetime" => vec!["date", "str", "bool", "none"],
        "BinaryValue" => vec!["BinaryValue", "str", "dict", "bool", "none"],
        "bytes" => vec!["bytes", "str", "bool", "none"],
        "records" => vec!["records", "int", "list", "tuple", "bool", "none"],
        "reference" => vec!["model", "str", "bool", "none"],
        _ => vec!["any"],
    }
}

fn value_of(field: &FieldRef<'_>) -> &'static str {
    match field.kind() {
        "char" | "text" | "html" | "selection" => "str",
        "integer" | "many2one_reference" => "int",
        "float" | "monetary" => "float",
        "boolean" => "bool",
        "date" => "date",
        "datetime" => "datetime",
        // A computed one that is not stored carries any data of a widget.
        "binary" | "image" if is_set(field, "store") => "bytes",
        "many2one" | "one2many" | "many2many" => "records",
        "reference" => "reference",
        _ => "any",
    }
}

/// The comodel of a relational field when the sources tell it.
pub(crate) fn comodel(field: &FieldRef<'_>) -> Option<String> {
    let model = field.comodel()?;
    (value_of(field) == "records")
        .then(|| model.as_str().map(str::to_owned))
        .flatten()
}

/// Whether a flag of the field is surely on.
/// Whether the table of the model has a column for the field.
pub(crate) fn is_column(field: &FieldRef<'_>) -> bool {
    let is_stored = !matches!(field.argument("store"), None | Some(Value::Bool(false)));
    let is_apart = matches!(field.kind(), "one2many" | "many2many");
    field.has_unpack() || (is_stored && !is_apart)
}

pub(crate) fn is_set(field: &FieldRef<'_>, flag: &str) -> bool {
    field.argument(flag) == Some(Value::Bool(true))
}

fn keys(field: &FieldRef<'_>) -> Option<Vec<String>> {
    let is_partial = |gap: &Gap| matches!(gap, Gap::UnavailableModule { .. });
    if field.kind() != "selection" || field.model().gaps().iter().any(is_partial) {
        return None;
    }
    let (Value::List(items) | Value::Tuple(items)) = field.argument("selection")? else {
        return None;
    };
    let key = |item: &Value| match item {
        Value::List(pair) | Value::Tuple(pair) => pair.first()?.as_str().map(str::to_owned),
        _ => None,
    };
    items.iter().map(key).collect()
}

/// The files in which modules write classes of fields.
pub(crate) fn written_in(snapshot: &Snapshot) -> impl Iterator<Item = String> {
    let files = snapshot.modules().flat_map(|module| {
        ["fields.py", "models/fields.py"].map(|file| Path::new(module.path()).join(file))
    });
    files.filter_map(|file| fs::read_to_string(file).ok())
}

/// The names that fields take as parameters: the attributes of their classes, those of modules
/// too, and what methods `_valid_field_parameter` of models let in.
pub(crate) fn parameters(odoo: &Path, whole: &View) -> BTreeSet<String> {
    const VALID: &str = "_valid_field_parameter";
    let package = odoo.join("odoo");
    let mut files = vec![package.join("fields.py")];
    let parts = fs::read_dir(package.join("orm")).into_iter().flatten();
    files.extend(parts.flatten().map(|part| part.path()).filter(|path| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("fields"))
    }));
    let mut found = BTreeSet::new();
    for text in files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok())
    {
        add_classes(&text, &mut found);
        // Some parameters live only in methods: `attrs.pop("selection_add")`.
        found.extend(quoted_names(&text));
    }
    if found.is_empty() {
        return found;
    }
    for text in written_in(whole.snapshot()) {
        add_classes(&text, &mut found);
    }
    let mut seen = HashSet::new();
    for class in whole.models().flat_map(|model| model.linearization()) {
        if seen.insert(class.qualified_name())
            && let Some(extent) = class.member(VALID).and_then(|method| method.extent())
        {
            let text = extent.text().unwrap_or_default();
            found.extend(quoted_names(&text));
        }
    }
    found
}

/// What the classes of a file take as parameters.
fn add_classes(text: &str, found: &mut BTreeSet<String>) {
    let Ok(module) = parse_module(text) else {
        return;
    };
    let classes = module.syntax().body.iter();
    for class in classes.filter_map(Stmt::as_class_def_stmt) {
        class.body.iter().for_each(|one| add_names(one, found));
    }
}

fn quoted_names(text: &str) -> impl Iterator<Item = String> {
    let is_part = |one: char| one.is_alphanumeric() || one == '_';
    let words = text.split(['"', '\'']);
    let names = words.filter(move |word| !word.is_empty() && word.chars().all(is_part));
    names.map(str::to_owned)
}

/// The attributes that a statement of a class declares, and the parameters of `__init__`.
fn add_names(statement: &Stmt, found: &mut BTreeSet<String>) {
    let mut add = |target: &Expr| {
        if let Expr::Name(name) = target {
            found.insert(name.id.to_string());
        }
    };
    match statement {
        Stmt::Assign(assign) => assign.targets.iter().for_each(add),
        Stmt::AnnAssign(assign) => add(&assign.target),
        Stmt::FunctionDef(function) if function.name.as_str() == "__init__" => {
            let names = function.parameters.iter_non_variadic_params();
            found.extend(names.map(|one| one.name().to_string()));
        }
        _ => {}
    }
}
