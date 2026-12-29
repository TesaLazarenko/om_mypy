// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What a field holds.

use om_struct::{FieldRef, Value, Version};
use pyo3::prelude::*;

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
pub(crate) fn is_set(field: &FieldRef<'_>, flag: &str) -> bool {
    field.argument(flag) == Some(Value::Bool(true))
}

fn keys(field: &FieldRef<'_>) -> Option<Vec<String>> {
    if field.kind() != "selection" {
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
