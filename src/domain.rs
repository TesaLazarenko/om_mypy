// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Terms of domains.

use om_struct::{FieldRef, ModelRef, Value, Version, View};

use crate::compared::{Compared, Kinds};
use crate::core::Core;
use crate::field::FieldType;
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

/// Where a domain is used.
pub(crate) struct Place<'v> {
    pub(crate) core: &'v Core,
    pub(crate) view: &'v View,
    /// Whether the database evaluates the domain, not a loop over records.
    pub(crate) is_search: bool,
}

impl Place<'_> {
    /// What is wrong with the terms of one domain. A term is a tuple; other items join terms.
    pub(crate) fn check(&self, model: ModelRef<'_>, terms: &[Value]) -> Vec<String> {
        terms
            .iter()
            .filter_map(|term| match term {
                Value::Tuple(parts) | Value::List(parts) => Some(parts),
                _ => None,
            })
            .flat_map(|parts| self.check_term(model, parts))
            .collect()
    }

    /// What is wrong with the type of the value in a term.
    pub(crate) fn check_kinds(
        &self,
        model: ModelRef<'_>,
        (path, operator): (&str, &str),
        kinds: &Kinds,
    ) -> Option<String> {
        let Walk::Field(field) = walk(self.core, self.view, model, path) else {
            return None;
        };
        let version = self.view.snapshot().version();
        Compared::new(&field, operator, version, self.is_search)?.kind_error(kinds)
    }

    fn check_term(&self, model: ModelRef<'_>, parts: &[Value]) -> Vec<String> {
        let view = self.view;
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
        match walk(self.core, view, model, path) {
            Walk::Missing(message) => found.push(message),
            Walk::Unknown => {}
            Walk::Field(field) => {
                let kind = FieldType::new(&field, version);
                if matches!(operator, "any" | "not any" | "any!" | "not any!")
                    && let Value::List(terms) = value
                    && let Some(comodel) = kind.comodel.as_deref()
                    && let Some(comodel) = view.model(comodel).found()
                {
                    found.extend(self.check(comodel, terms));
                }
                if let Some(keys) = &kind.keys {
                    let others = self.core.other_keys(field.model().name(), field.name());
                    found.extend(wrong_keys(path, (keys, &others), operator, value));
                }
                if self.is_search {
                    found.extend(self.not_searchable(model, path));
                }
                let compared = Compared::new(&field, operator, version, self.is_search);
                found.extend(compared.and_then(|compared| compared.literal_error(value)));
            }
        }
        found
    }

    /// The first field on the way that the database does not know.
    fn not_searchable(&self, model: ModelRef<'_>, path: &str) -> Option<String> {
        let ends = path.match_indices('.').map(|(end, _)| end);
        let parts = ends.chain([path.len()]).filter_map(|end| path.get(..end));
        let part = parts.into_iter().find(|part| {
            matches!(walk(self.core, self.view, model, part), Walk::Field(field) if !is_searchable(&field))
        })?;
        let model = model.name();
        Some(format!(
            "Field \"{part}\" of Odoo model \"{model}\" cannot be searched: it is not stored and \
             has no search method"
        ))
    }
}

fn is_searchable(field: &FieldRef<'_>) -> bool {
    let is_on = |flag| !matches!(field.argument(flag), None | Some(Value::Bool(false)));
    is_on("store")
        || is_on("company_dependent")
        || ["search", "related", "compute_sql"]
            .iter()
            .any(|name| field.argument(name).is_some())
        || field.delegation().is_some()
        || field.has_unpack()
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

/// `others` are the keys that modules outside of the dependencies add: a domain may name them, as
/// it finds nothing until such a module is installed.
fn wrong_keys(
    field: &str,
    (keys, others): (&[String], &[String]),
    operator: &str,
    value: &Value,
) -> Option<String> {
    let values = match (operator, value) {
        ("=" | "!=" | "=?" | "==" | "<>", Value::Str(_)) => std::slice::from_ref(value),
        ("=" | "!=" | "in" | "not in", Value::List(items) | Value::Tuple(items)) => &items[..],
        _ => return None,
    };
    let known = |value: &str| keys.iter().chain(others).any(|key| key == value);
    let wrong = values
        .iter()
        .filter_map(Value::as_str)
        .find(|value| !known(value))?;
    Some(wrong_key(field, keys, wrong))
}

/// Why a selection has no such key.
pub(crate) fn unknown_key(field: &str, keys: &[String], key: &str) -> Option<String> {
    let is_known = keys.is_empty() || key.is_empty() || keys.iter().any(|known| known == key);
    (!is_known).then(|| wrong_key(field, keys, key))
}

pub(crate) fn wrong_key(field: &str, keys: &[String], key: &str) -> String {
    format!(
        "\"{key}\" is not a key of the selection \"{field}\" ({})",
        keys.join(", ")
    )
}
