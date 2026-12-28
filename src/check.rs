// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Names that a class of a model writes as texts.

use om_struct::{
    Argument, DefinitionRef, FieldFacts, Lookup, MemberContent, MemberDefinitionRef, MethodFacts,
    ModelKind, ModelName, ModelRef, Value, View,
};
use pyo3::prelude::*;
use ruff_python_ast::{Expr, Stmt};
use ruff_python_parser::parse_module;

use crate::core::Core;
use crate::domain::Place;
use crate::field;
use crate::names::{Walk, no_field, no_method, order_fields, walk};

/// One mistake in a class.
#[pyclass(frozen, get_all, module = "om_mypy._native")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

pub(crate) struct Check<'v> {
    pub(crate) core: &'v Core,
    pub(crate) view: &'v View,
    pub(crate) module: &'v str,
    pub(crate) model: ModelRef<'v>,
    pub(crate) class: DefinitionRef<'v>,
    pub(crate) found: Vec<Finding>,
}

impl Check<'_> {
    pub(crate) fn run(mut self) -> Vec<Finding> {
        self.parents();
        let class = self.class;
        for member in class.members().filter(|member| !member.is_implicit()) {
            match member.content() {
                MemberContent::Field(facts) => self.field(&member, facts),
                MemberContent::Method(facts) => self.method(&member, facts),
                MemberContent::Attribute => self.attribute(&member),
            }
        }
        self.found
    }

    fn add(&mut self, member: &MemberDefinitionRef<'_>, code: &'static str, message: String) {
        let location = member.location();
        self.found.push(Finding {
            line: location.line(),
            column: location.column(),
            code,
            message,
        });
    }

    fn parents(&mut self) {
        let class = self.class;
        let inherit = class.inherit().unwrap_or_default();
        let delegated = class.inherits().unwrap_or_default();
        let order = self.model.linearization_after(&class);
        let is_loaded = |parent: &str| {
            order.as_ref().is_none_or(|order| {
                let mut classes = order.classes.iter().map(om_struct::Definition::get);
                classes.any(|one| {
                    one.qualified_name() != class.qualified_name()
                        && model_name(&one) == Some(parent)
                })
            })
        };
        for name in &inherit {
            let is_declared = self
                .view
                .model(name)
                .found()
                .is_some_and(|model| model.declared_by().next().is_some());
            if is_declared && !is_loaded(name) {
                let location = class.location();
                self.found.push(Finding {
                    line: location.line(),
                    column: location.column(),
                    code: "odoo-model",
                    message: format!(
                        "Odoo model \"{name}\" is not loaded yet: the class that creates it must be \
                         imported earlier"
                    ),
                });
            }
        }
        let parents = inherit.iter().copied();
        for name in parents.chain(delegated.iter().map(|(model, _)| *model)) {
            let is_declared = match self.view.model(name) {
                Lookup::Found(model) => model.declared_by().next().is_some(),
                Lookup::Absent => false,
                Lookup::Unknown(_) => true,
            };
            if !is_declared
                && let Some((code, message)) = self.core.missing_model(self.module, name)
            {
                let location = class.location();
                self.found.push(Finding {
                    line: location.line(),
                    column: location.column(),
                    code,
                    message,
                });
            }
        }
    }

    fn field(&mut self, member: &MemberDefinitionRef<'_>, facts: &FieldFacts) {
        let text = |name| argument(facts, name).and_then(Value::as_str);
        if matches!(facts.kind(), "many2one" | "one2many" | "many2many")
            && let Some(comodel) = text("comodel_name")
            && let Some((code, message)) = self.core.missing_model(self.module, comodel)
        {
            self.add(member, code, message);
        }
        if let Some(path) = text("related") {
            self.path(member, "odoo-field", path);
        }
        if facts.kind() == "monetary"
            && let Some(name) = text("currency_field")
        {
            self.path(member, "odoo-field", name);
        }
        let methods = ["compute", "inverse", "search", "group_expand", "selection"];
        for name in methods.into_iter().filter_map(text) {
            self.method_name(member, name);
        }
        let view = self.view;
        let model = self.model;
        let Some(field) = model.field(member.name()).found() else {
            return;
        };
        let comodel = field::comodel(&field).and_then(|name| view.model(&name).found());
        let Some(comodel) = comodel else {
            return;
        };
        if facts.kind() == "one2many"
            && let Some(inverse) = text("inverse_name")
            && let Lookup::Absent = comodel.field(inverse)
        {
            self.add(member, "odoo-field", no_field(&comodel, inverse));
        }
        if let Some(Value::List(terms)) = argument(facts, "domain") {
            let place = Place {
                core: self.core,
                view,
                is_search: true,
            };
            for message in place.check(comodel, terms) {
                self.add(member, "odoo-domain", message);
            }
        }
    }

    fn method(&mut self, member: &MemberDefinitionRef<'_>, facts: &MethodFacts) {
        for decorator in facts.decorators() {
            let kind = decorator.name.rsplit('.').next().unwrap_or_default();
            if !matches!(kind, "depends" | "constrains" | "onchange") {
                continue;
            }
            for name in decorator
                .arguments
                .iter()
                .filter_map(|item| item.value.as_str())
            {
                if kind != "depends" && name.contains('.') {
                    let message = format!("Odoo ignores the dotted name \"{name}\" in api.{kind}");
                    self.add(member, "odoo-field", message);
                } else {
                    self.path(member, "odoo-field", name);
                }
            }
        }
    }

    fn attribute(&mut self, member: &MemberDefinitionRef<'_>) {
        let name = member.name();
        if !matches!(
            name,
            "_order"
                | "_rec_name"
                | "_parent_name"
                | "_fold_name"
                | "_active_name"
                | "_rec_names_search"
        ) {
            return;
        }
        let Some(text) = member.extent().and_then(|extent| extent.text().ok()) else {
            return;
        };
        for value in texts(text.trim_start()) {
            if name == "_order" {
                for field in order_fields(&value) {
                    self.path(member, "odoo-field", field);
                }
            } else {
                self.path(member, "odoo-field", &value);
            }
        }
    }

    fn path(&mut self, member: &MemberDefinitionRef<'_>, code: &'static str, path: &str) {
        if let Walk::Missing(message) = walk(self.core, self.view, self.model, path) {
            self.add(member, code, message);
        }
    }

    fn method_name(&mut self, member: &MemberDefinitionRef<'_>, name: &str) {
        let model = self.model;
        if model.kind() != ModelKind::Abstract
            && let Lookup::Absent = model.member(name)
        {
            self.add(member, "odoo-method", no_method(&model, name));
        }
    }
}

fn argument<'f>(facts: &'f FieldFacts, name: &str) -> Option<&'f Value> {
    let is_named = |argument: &&Argument| argument.name.as_deref() == Some(name);
    let found = facts.arguments().iter().find(is_named)?;
    Some(&found.value)
}

/// The texts that a statement such as `_rec_names_search = ["name", "code"]` assigns.
fn texts(statement: &str) -> Vec<String> {
    let Ok(module) = parse_module(statement) else {
        return Vec::new();
    };
    let value = match module.syntax().body.first() {
        Some(Stmt::Assign(assign)) => Some(&*assign.value),
        Some(Stmt::AnnAssign(assign)) => assign.value.as_deref(),
        _ => None,
    };
    let items = match value {
        Some(Expr::List(list)) => &list.elts[..],
        Some(Expr::Tuple(tuple)) => &tuple.elts[..],
        Some(single) => std::slice::from_ref(single),
        None => &[],
    };
    let text = |item: &Expr| match item {
        Expr::StringLiteral(text) => Some(text.value.to_str().to_owned()),
        _ => None,
    };
    items.iter().filter_map(text).collect()
}

/// The name of the model that a class builds or extends.
pub(crate) fn model_name<'v>(class: &DefinitionRef<'v>) -> Option<&'v str> {
    match class.model() {
        ModelName::Literal(name) => Some(name),
        _ => None,
    }
}
