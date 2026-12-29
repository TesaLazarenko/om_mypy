// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What methods of records get: values, domains, orders and names of fields.

use std::sync::Arc;

use om_struct::{Value, View};
use pyo3::prelude::*;

use crate::core::Core;
use crate::domain;
use crate::field::FieldType;
use crate::lines::Span;
use crate::orm;
use crate::source::Source;
use crate::written::{Id, Joint, Kind, Written};

/// Operators that compare a field with one value or with a list of them.
const LISTS: [&str; 4] = ["=", "!=", "in", "not in"];
/// Operators that compare records with ids.
const OF_IDS: [&str; 6] = ["=", "!=", "in", "not in", "child_of", "parent_of"];

/// What is wrong with a call, and what the types of its parts have to tell.
#[pyclass(frozen, get_all, module = "om_mypy._native")]
#[derive(Default)]
pub(crate) struct Checked {
    /// The codes, the messages and the places of mistakes.
    findings: Vec<(&'static str, String, Span)>,
    /// Values for fields: the place, the model, the name of the field and the field.
    values: Vec<(Span, String, String, FieldType)>,
    /// `record.id` where ids of a model are wanted: the places of the record and of the whole, the
    /// model and the code of the message.
    ids: Vec<(Span, Span, String, &'static str)>,
    /// Values that a domain compares with a field: the place, the path and the operator.
    compared: Vec<(Span, String, String)>,
}

/// The arguments of a call by the names of the parameters.
pub(crate) type Given = Vec<(Option<String>, Vec<Span>)>;

/// A call that is being checked.
pub(crate) struct Call<'c> {
    pub(crate) core: &'c Core,
    pub(crate) module: &'c str,
    pub(crate) path: &'c str,
    pub(crate) view: View,
    pub(crate) source: Arc<Source>,
    pub(crate) written: Arc<Written>,
    pub(crate) found: Checked,
}

impl Call<'_> {
    /// Checks what a method of records gets.
    pub(crate) fn check(&mut self, model: &str, method: &str, given: &Given) {
        let written = Arc::clone(&self.written);
        let ids = |spans: &[Span]| -> Vec<Id> {
            let found = spans.iter().filter_map(|span| written.at(*span));
            found.collect()
        };
        let passed = |name: &str| {
            let wanted = given.iter().find(|(one, _)| one.as_deref() == Some(name));
            wanted.map_or_else(Vec::new, |(_, spans)| ids(spans))
        };
        let nth = |at: usize| given.get(at).map_or_else(Vec::new, |(_, spans)| ids(spans));
        let first = nth(0);
        if orm::VALUES.contains(&method) {
            for id in &first {
                let line = self.line(*id);
                self.values(model, *id, line);
                self.given_values(model, *id, line);
            }
        }
        if let (Some(wanted), Some(id)) = (orm::record_wanted(method), first.first()) {
            self.reference(*id, wanted);
        }
        let is_grouping = orm::GROUPS.contains(&method);
        if is_grouping {
            for name in orm::COLUMNS {
                for id in passed(name) {
                    self.columns(model, id, name == "fields");
                }
            }
            for id in passed("order") {
                self.order(id, |call, words| call.column(model, words, id));
            }
        }
        if is_grouping || orm::DOMAINS.contains(&method) {
            for id in &first {
                self.domain(model, method, *id, self.line(*id));
            }
        }
        let orders = match method {
            "sorted" => first,
            _ if orm::DOMAINS.contains(&method) && !method.ends_with("read_group") => {
                passed("order")
            }
            _ => Vec::new(),
        };
        for id in orders {
            self.order(id, |call, words| {
                let path = words.split(':').next().unwrap_or_default();
                call.path(model, path, id);
            });
        }
        let lists = orm::field_list(method).map_or_else(Vec::new, nth);
        for id in lists {
            self.paths(model, id);
        }
    }

    fn line(&self, id: Id) -> usize {
        self.written.node(id).span.0
    }

    fn fail(&mut self, code: &'static str, message: String, id: Id) {
        let place = self.written.node(id).span;
        self.found.findings.push((code, message, place));
    }

    /// Checks the names and the values in `{"name": value}` and in lists of such dicts, as they
    /// are at a line.
    pub(crate) fn values(&mut self, model: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        let removed = written.variable(id).map(|one| &one.removed);
        let is_kept = |key: Id| {
            let name = written.text(key);
            name.is_some_and(|name| removed.is_none_or(|all| !all.contains(name)))
        };
        for (key, value) in written.items(id, line) {
            if is_kept(key) {
                self.item(model, key, value);
            }
        }
        for (part, seen) in written.parts(id, line) {
            match &written.node(part).kind {
                Kind::List(items) => {
                    for item in items {
                        self.values(model, *item, seen);
                    }
                }
                Kind::Made(item) => self.values(model, *item, seen),
                Kind::Dict(items) => {
                    let named = items
                        .iter()
                        .filter_map(|(key, value)| Some(((*key)?, *value)));
                    for (key, value) in named.filter(|(key, _)| is_kept(*key)) {
                        self.item(model, key, value);
                    }
                }
                _ => {}
            }
        }
    }

    /// Checks what the function itself puts into a dict that it gets.
    fn given_values(&mut self, model: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        for (key, value) in written.given_items(id, line) {
            let name = written.text(key);
            let field = name.and_then(|name| self.core.field(self.module, model, name));
            if field.is_some() {
                self.item(model, key, value);
            }
        }
    }

    /// Checks one key of values and what is under it.
    fn item(&mut self, model: &str, key: Id, value: Id) {
        let written = Arc::clone(&self.written);
        let Some(name) = written.text(key) else {
            return;
        };
        if let Some(field) = self.core.field(self.module, model, name) {
            self.field_value(model, (name, field), value);
        } else if let Some(error) = self.core.field_error(self.module, model, name, self.path) {
            self.fail("odoo-field", error, key);
        }
    }

    /// Checks a value for a field.
    pub(crate) fn field_value(&mut self, model: &str, field: (&str, FieldType), value: Id) {
        let (name, field) = field;
        let written = Arc::clone(&self.written);
        if let (Some(keys), Some(key)) = (&field.keys, written.text(value))
            && let Some(error) = domain::unknown_key(name, keys, key)
        {
            self.fail("odoo-value", error, value);
        }
        self.related(&field, value);
        if !takes(&field, &written.node(value).kind) {
            let place = written.node(value).span;
            let question = (place, model.to_owned(), name.to_owned(), field);
            self.found.values.push(question);
        }
    }

    /// Checks the commands or the ids for a field with records.
    pub(crate) fn related(&mut self, field: &FieldType, value: Id) {
        let Some(comodel) = &field.comodel else {
            return;
        };
        if matches!(field.kind.as_str(), "one2many" | "many2many") {
            self.commands(comodel, value, self.line(value));
        } else {
            self.ids(comodel, value, "odoo-value");
        }
    }

    /// Checks the values inside of `(0, 0, {…})` and `Command.create({…})`.
    fn commands(&mut self, model: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        for (part, seen) in written.parts(id, line) {
            match &written.node(part).kind {
                Kind::List(items) | Kind::Tuple(items) => {
                    for item in items {
                        self.command(model, *item, seen);
                    }
                }
                Kind::Made(item) => self.command(model, *item, seen),
                _ => {}
            }
        }
    }

    /// Checks one command, or all that `*commands` puts into the list.
    fn command(&mut self, model: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        let (given, values) = match &written.node(id).kind {
            Kind::Star(all) => return self.commands(model, *all, line),
            Kind::Tuple(parts) => {
                let values = parts.get(2).filter(|_| parts.len() == 3);
                (parts.get(1..).unwrap_or_default(), values)
            }
            Kind::Call(_, true, given) => (&given[..], given.last()),
            _ => return,
        };
        for one in given {
            self.ids(model, *one, "odoo-value");
        }
        if let Some(values) = values {
            self.values(model, *values, line);
        }
    }

    /// Asks whether `record.id` and `records.ids` are of the model that is wanted.
    fn ids(&mut self, model: &str, id: Id, code: &'static str) {
        let written = Arc::clone(&self.written);
        let node = written.node(id);
        match &node.kind {
            Kind::List(items)
            | Kind::Tuple(items)
            | Kind::Joined(Joint::Add | Joint::Either, items) => {
                for item in items {
                    self.ids(model, *item, code);
                }
            }
            Kind::Made(item) | Kind::Star(item) | Kind::Last(item) => self.ids(model, *item, code),
            Kind::Attribute(name, owner) if matches!(name.as_str(), "id" | "ids") => {
                let owner = written.node(*owner).span;
                let question = (owner, node.span, model.to_owned(), code);
                self.found.ids.push(question);
            }
            _ => {}
        }
    }

    /// Checks the XML ids that a method gets; `wanted` begins the name of the model.
    fn reference(&mut self, id: Id, wanted: &str) {
        let written = Arc::clone(&self.written);
        let Some(text) = written.text(id) else {
            return;
        };
        let several = wanted == "res.groups";
        let names = text.split(|letter| several && letter == ',');
        for name in names.map(clean_id) {
            let error = self.core.record_error(self.module, name, wanted, self.path);
            if let Some((code, message)) = error {
                self.fail(code, message, id);
            }
        }
    }

    /// Checks the columns that groups and aggregates name; `is_old` for the ones of `read_group`:
    /// `amount`, `amount:sum`, `total:sum(amount)`.
    fn columns(&mut self, model: &str, id: Id, is_old: bool) {
        let written = Arc::clone(&self.written);
        match &written.node(id).kind {
            Kind::List(items) | Kind::Tuple(items) => {
                for item in items {
                    self.columns(model, *item, is_old);
                }
            }
            Kind::Literal(Value::Str(column)) => {
                let column = if is_old { old_column(column) } else { column };
                self.column(model, column, id);
            }
            _ => {}
        }
    }

    fn column(&mut self, model: &str, column: &str, id: Id) {
        if self.source.asked.contains(column) {
            return;
        }
        let answers = self.core.group(self.module, model, vec![column.to_owned()]);
        for (code, message) in answers.into_iter().filter_map(|(_, _, error)| error) {
            self.fail(code, message, id);
        }
    }

    /// Goes over the terms of `"date desc, id"`.
    fn order(&mut self, id: Id, mut check: impl FnMut(&mut Self, &str)) {
        let written = Arc::clone(&self.written);
        let terms = written.text(id).unwrap_or_default().split(',');
        for name in terms.filter_map(|term| term.split_whitespace().next()) {
            check(self, name);
        }
    }

    /// Checks a path or a list of them.
    fn paths(&mut self, model: &str, id: Id) {
        let written = Arc::clone(&self.written);
        let items = match &written.node(id).kind {
            Kind::List(items) | Kind::Tuple(items) => &items[..],
            _ => std::slice::from_ref(&id),
        };
        for item in items {
            if let Some(path) = written.text(*item).filter(|path| !path.is_empty()) {
                self.path(model, path, *item);
            }
        }
    }

    fn path(&mut self, model: &str, path: &str, id: Id) {
        let is_asked = path.split('.').any(|name| self.source.asked.contains(name));
        let (_, error) = self.core.path(self.module, model, path);
        if let Some(error) = error.filter(|_| !is_asked) {
            self.fail("odoo-field", error, id);
        }
    }

    /// Checks the terms of a domain as they are at a line.
    fn domain(&mut self, model: &str, method: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        for (part, seen) in written.parts(id, line) {
            let node = &written.node(part).kind;
            match node {
                Kind::List(items) | Kind::Tuple(items) => {
                    for item in items {
                        self.term(model, method, *item, seen);
                    }
                }
                Kind::Made(item) => self.term(model, method, *item, seen),
                Kind::Unary(item) => self.domain(model, method, *item, seen),
                Kind::Call(name, _, given) => match (name.as_str(), &given[..]) {
                    ("Domain", [_, _, _]) => {
                        let term = given.iter().map(|one| written.value(*one)).collect();
                        self.checked_term(model, method, (part, given), term);
                    }
                    ("Domain", [one]) => self.domain(model, method, *one, seen),
                    ("AND" | "OR", [first, ..]) => {
                        let Kind::List(domains) = &written.node(*first).kind else {
                            continue;
                        };
                        for one in domains {
                            self.domain(model, method, *one, seen);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Checks one item of a domain: a term, or all that `*domain` puts there.
    fn term(&mut self, model: &str, method: &str, id: Id, line: usize) {
        let written = Arc::clone(&self.written);
        match &written.node(id).kind {
            Kind::Star(domain) => self.domain(model, method, *domain, line),
            Kind::List(parts) | Kind::Tuple(parts) => {
                let term = parts.iter().map(|part| written.value(*part)).collect();
                self.checked_term(model, method, (id, parts), term);
            }
            _ => {}
        }
    }

    fn checked_term(&mut self, model: &str, method: &str, term: (Id, &[Id]), value: Vec<Value>) {
        let written = Arc::clone(&self.written);
        let (id, parts) = term;
        let path = parts.first().and_then(|path| written.text(*path));
        if path.is_some_and(|path| self.source.asked.contains(path)) {
            return;
        }
        let view = self.view.clone();
        if let Some(found) = view.model(model).found() {
            let place = domain::Place {
                core: self.core,
                view: &view,
                is_search: method != "filtered_domain",
            };
            for message in place.check(found, &[Value::Tuple(value)]) {
                self.fail("odoo-domain", message, id);
            }
        }
        let (Some(path), [_, operator, value]) = (path, parts) else {
            return;
        };
        let Some(operator) = written.text(*operator) else {
            return;
        };
        if OF_IDS.contains(&operator)
            && let Some(wanted) = self.compared_model(model, path)
        {
            self.ids(&wanted, *value, "odoo-domain");
        }
        self.compare((path, operator), *value);
    }

    /// The model whose ids a term compares with.
    fn compared_model(&self, model: &str, path: &str) -> Option<String> {
        let name = match path.rsplit_once('.') {
            Some((before, "id")) => before,
            None if path == "id" => return Some(model.to_owned()),
            _ => path,
        };
        self.core.path(self.module, model, name).0?.comodel
    }

    /// Asks for the type of a computed value in `("size", "=", value)`.
    fn compare(&mut self, term: (&str, &str), id: Id) {
        let written = Arc::clone(&self.written);
        let node = written.node(id);
        match &node.kind {
            Kind::Literal(_) => {}
            Kind::List(items) | Kind::Tuple(items) => {
                let is_one = |item: &&Id| {
                    let kind = &written.node(**item).kind;
                    !matches!(kind, Kind::List(_) | Kind::Tuple(_) | Kind::Star(_))
                };
                let items = items.iter().filter(is_one);
                for item in items.filter(|_| LISTS.contains(&term.1)) {
                    self.compare((term.0, "="), *item);
                }
            }
            // Of a variable with several values mypy knows the type of the first one only.
            Kind::Name(_)
                if written
                    .variable(id)
                    .is_some_and(|one| one.assigned.len() > 1) => {}
            _ => {
                let (path, operator) = (term.0.to_owned(), term.1.to_owned());
                self.found.compared.push((node.span, path, operator));
            }
        }
    }
}

/// An XML id without the sign that turns a group off: `!base.group_user`.
pub(crate) fn clean_id(id: &str) -> &str {
    id.trim().trim_start_matches('!')
}

/// Whether the written value surely suits the field, whatever mypy makes of it.
fn takes(field: &FieldType, value: &Kind) -> bool {
    let names: &[&str] = match value {
        Kind::Literal(Value::Str(text)) => {
            // Odoo converts the text to a number.
            let is_number = matches!(field.value, "int" | "float");
            if is_number && text.trim().parse::<f64>().is_ok() {
                return true;
            }
            &["str"]
        }
        Kind::Literal(Value::Bool(_)) => &["bool", "int", "float"],
        Kind::Literal(Value::Int(_)) => &["int", "float"],
        Kind::Literal(Value::None) => &["none"],
        Kind::List(_) | Kind::Made(_) => &["list"],
        Kind::Tuple(_) => &["tuple"],
        _ => &[],
    };
    let mut accepts = field.accepts.iter();
    accepts.any(|name| *name == "any" || names.contains(name))
}

/// The field behind `amount`, `amount:sum` or `total:sum(amount)`; `id`, which every model has,
/// when it is none of them.
fn old_column(column: &str) -> &str {
    let is_word = |text: &str| {
        let mut letters = text.chars();
        !text.is_empty() && letters.all(|one| one.is_alphanumeric() || one == '_')
    };
    let (name, function) = column.split_once(':').unwrap_or((column, "none"));
    let (function, field) = match function.split_once('(') {
        Some((function, rest)) => (function, rest.strip_suffix(')').unwrap_or_default()),
        None => (function, name),
    };
    if [name, function, field].into_iter().all(is_word) {
        field
    } else {
        "id"
    }
}

#[cfg(test)]
mod tests {
    use super::old_column;

    #[test]
    fn fields_are_found_in_old_columns() {
        assert_eq!(old_column("amount"), "amount");
        assert_eq!(old_column("amount:sum"), "amount");
        assert_eq!(old_column("total:sum(amount)"), "amount");
        assert_eq!(old_column("total:sum(amount"), "id");
        assert_eq!(old_column("amount sum"), "id");
    }
}
