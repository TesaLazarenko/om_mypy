// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Names of models, fields and methods: whether they exist and what to say when they do not.

use om_struct::{FieldRef, Lookup, ModelRef, View};

use crate::core::Core;
use crate::field;

/// A step after which the sources do not tell the way any more.
pub(crate) enum Walk<'v> {
    /// The last field of the path.
    Field(FieldRef<'v>),
    /// Only running code knows the rest.
    Unknown,
    /// The sources surely lack a name.
    Missing(String),
}

/// Follows `partner_id.country_id.code` from a model.
pub(crate) fn walk<'v>(core: &Core, view: &'v View, model: ModelRef<'v>, path: &str) -> Walk<'v> {
    let mut model = model;
    let mut steps = path.split('.').peekable();
    while let Some(step) = steps.next() {
        let field = match model.field(step) {
            Lookup::Found(field) => field,
            Lookup::Absent if !core.has_field(&model, step) => {
                return Walk::Missing(no_field(&model, step));
            }
            _ => return Walk::Unknown,
        };
        if steps.peek().is_none() {
            return Walk::Field(field);
        }
        if field.kind().starts_with("properties") {
            return Walk::Unknown;
        }
        if !matches!(field.kind(), "many2one" | "one2many" | "many2many") {
            return match field.kind() {
                "reference" | "many2one_reference" | "date" | "datetime" | "binary" | "image"
                | "json" | "serialized" => Walk::Unknown,
                kind => Walk::Missing(format!(
                    "Field \"{step}\" of Odoo model \"{}\" is {kind} and leads to no records",
                    model.name()
                )),
            };
        }
        let next = field::comodel(&field).and_then(|name| view.model(&name).found());
        match next {
            Some(next) => model = next,
            None => return Walk::Unknown,
        }
    }
    Walk::Unknown
}

pub(crate) fn no_field(model: &ModelRef<'_>, name: &str) -> String {
    let fields: Vec<_> = model.fields().map(|field| field.name()).collect();
    absent(model.name(), "field", name, fields.into_iter())
}

pub(crate) fn no_method(model: &ModelRef<'_>, name: &str) -> String {
    let methods: Vec<_> = model.methods().map(|method| method.name()).collect();
    absent(model.name(), "method", name, methods.into_iter())
}

fn absent<'n>(
    model: &str,
    what: &str,
    name: &str,
    others: impl Iterator<Item = &'n str>,
) -> String {
    let hint = hint(name, others);
    format!("Odoo model \"{model}\" has no {what} \"{name}\"{hint}")
}

/// The nearest of other names as the end of a message.
pub(crate) fn hint<'n>(name: &str, others: impl Iterator<Item = &'n str>) -> String {
    let limit = (name.chars().count() / 3).max(1);
    let near = others
        .filter(|other| *other != name)
        .map(|other| (distance(name, other), other))
        .filter(|(distance, _)| *distance <= limit)
        .min();
    near.map_or_else(String::new, |(_, other)| {
        format!("; did you mean \"{other}\"?")
    })
}

/// Whether two swapped characters make one name of the other: `nmae`, `name`.
fn is_swapped(left: &str, right: &str) -> bool {
    let differ: Vec<_> = left
        .chars()
        .zip(right.chars())
        .filter(|(one, other)| one != other)
        .collect();
    matches!(differ[..], [(one, other), (two, another)] if one == another && other == two)
        && left.len() == right.len()
}

/// The number of inserted, removed and replaced characters between two names; a swap is one.
fn distance(left: &str, right: &str) -> usize {
    if is_swapped(left, right) {
        return 1;
    }
    let mut row: Vec<usize> = (0..=right.chars().count()).collect();
    for (line, character) in left.chars().enumerate() {
        let mut diagonal = line;
        let mut previous = line + 1;
        for (cell, other) in row.iter_mut().skip(1).zip(right.chars()) {
            let above = *cell;
            let replaced = diagonal + usize::from(character != other);
            *cell = replaced.min(above + 1).min(previous + 1);
            diagonal = above;
            previous = *cell;
        }
        if let Some(first) = row.first_mut() {
            *first = line + 1;
        }
    }
    row.last().copied().unwrap_or(0)
}

/// The fields that an order such as `date desc, partner_id nulls last` names.
pub(crate) fn order_fields(order: &str) -> impl Iterator<Item = &str> {
    order
        .split(',')
        .filter_map(|term| term.split_whitespace().next())
        .map(|name| name.split(':').next().unwrap_or(name).trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use super::{distance, hint, order_fields};

    #[test]
    fn distance_counts_changed_characters() {
        assert_eq!(distance("citty", "city"), 1);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("name", "name"), 0);
        assert_eq!(distance("nmae", "name"), 1);
    }

    #[test]
    fn a_far_name_is_no_hint() {
        assert_eq!(hint("amount", ["partner_id"].into_iter()), "");
        assert_eq!(hint("nema", ["date"].into_iter()), "");
        assert_eq!(
            hint("partnr_id", ["partner_id", "date"].into_iter()),
            "; did you mean \"partner_id\"?"
        );
    }

    #[test]
    fn an_order_names_its_fields() {
        let fields: Vec<_> = order_fields("date desc, partner_id nulls last,id").collect();
        assert_eq!(fields, ["date", "partner_id", "id"]);
    }
}
