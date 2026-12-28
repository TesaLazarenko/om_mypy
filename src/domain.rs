// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Terms of domains.

use om_struct::{ModelRef, Value, Version, View};

use crate::core::Core;
use crate::field::{FieldType, is_set};
use crate::names::{Walk, hint, walk};

const COMMON: [&str; 19] = [
    "=",
    "!=",
    "<=",
    "<",
    ">",
    ">=",
    "=?",
    "=like",
    "=ilike",
    "like",
    "not like",
    "ilike",
    "not ilike",
    "in",
    "not in",
    "child_of",
    "parent_of",
    "any",
    "not any",
];
const SINCE_19: [&str; 4] = ["not =like", "not =ilike", "any!", "not any!"];

/// What is wrong with the terms of one domain. A term is a tuple; other items join terms.
pub(crate) fn check(core: &Core, view: &View, model: ModelRef<'_>, terms: &[Value]) -> Vec<String> {
    terms
        .iter()
        .filter_map(|term| match term {
            Value::Tuple(parts) | Value::List(parts) => Some(parts),
            _ => None,
        })
        .flat_map(|parts| check_term(core, view, model, parts))
        .collect()
}

fn check_term(core: &Core, view: &View, model: ModelRef<'_>, parts: &[Value]) -> Vec<String> {
    let [path, operator, value] = parts else {
        return vec![format!(
            "A term of a domain has 3 items, not {}",
            parts.len()
        )];
    };
    let (Some(path), Some(operator)) = (path.as_str(), operator.as_str()) else {
        return Vec::new();
    };
    let version = view.snapshot().version();
    let mut found: Vec<_> = wrong_operator(version, operator).into_iter().collect();
    match walk(core, view, model, path) {
        Walk::Missing(message) => found.push(message),
        Walk::Unknown => {}
        Walk::Field(field) => {
            let kind = FieldType::new(&field, version);
            if matches!(operator, "any" | "not any" | "any!" | "not any!")
                && let Value::List(terms) = value
                && let Some(comodel) = kind.comodel.as_deref()
                && let Some(comodel) = view.model(comodel).found()
            {
                found.extend(check(core, view, comodel, terms));
            }
            if kind.kind == "selection"
                && let Some(keys) = &kind.keys
            {
                found.extend(wrong_keys(path, keys, operator, value));
            }
            let is_searchable = is_set(&field, "store")
                || field.argument("store").is_none()
                || ["search", "related", "compute_sql", "company_dependent"]
                    .iter()
                    .any(|name| field.argument(name).is_some())
                || field.delegation().is_some()
                || field.has_unpack();
            if !is_searchable {
                found.push(format!(
                    "Field \"{path}\" of Odoo model \"{}\" cannot be searched: it is not stored \
                     and has no search method",
                    model.name()
                ));
            }
        }
    }
    found
}

fn wrong_operator(version: Version, operator: &str) -> Option<String> {
    let is_known = |known: &str| {
        COMMON.contains(&known)
            || (version >= Version::V19 && SINCE_19.contains(&known))
            || match known {
                "<>" => version < Version::V20,
                "==" => version == Version::V19,
                "access" => version == Version::V20,
                "inselect" | "not inselect" => version == Version::V17,
                _ => false,
            }
    };
    let lowered = operator.to_lowercase();
    if is_known(operator) || (version == Version::V19 && is_known(&lowered)) {
        return None;
    }
    let hint = hint(operator, COMMON.into_iter());
    Some(format!("Unknown operator \"{operator}\" in a domain{hint}"))
}

fn wrong_keys(field: &str, keys: &[String], operator: &str, value: &Value) -> Option<String> {
    let values = match (operator, value) {
        ("=" | "!=" | "=?" | "==" | "<>", Value::Str(_)) => std::slice::from_ref(value),
        ("=" | "!=" | "in" | "not in", Value::List(items) | Value::Tuple(items)) => &items[..],
        _ => return None,
    };
    let known = |value: &str| keys.iter().any(|key| key == value);
    let wrong = values
        .iter()
        .filter_map(Value::as_str)
        .find(|value| !known(value))?;
    Some(wrong_key(field, keys, wrong))
}

pub(crate) fn wrong_key(field: &str, keys: &[String], key: &str) -> String {
    format!(
        "\"{key}\" is not a key of the selection \"{field}\" ({})",
        keys.join(", ")
    )
}
