// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Names that a class of a model writes as texts.

use om_struct::{
    Argument, DefinitionRef, FieldFacts, Lookup, MemberContent, MemberDefinitionRef, MethodFacts,
    ModelKind, ModelName, ModelRef, Value, Version, View,
};
use pyo3::prelude::*;
use ruff_python_ast::{Expr, ExprCall, Stmt};
use ruff_python_parser::{parse_expression, parse_module};

use crate::core::{Core, GROUPS};
use crate::domain::Place;
use crate::field;
use crate::names::{Walk, no_field, no_method, order_fields, walk};
use crate::orm;
use crate::sql;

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
        self.actions();
        self.found
    }

    /// Reports at the line where the member writes the name as a text.
    fn add(
        &mut self,
        member: &MemberDefinitionRef<'_>,
        code: &'static str,
        name: &str,
        message: String,
    ) {
        let location = member.location();
        let (line, column) =
            place_of(member, name).unwrap_or_else(|| (location.line(), location.column()));
        self.found.push(Finding {
            line,
            column,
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
                    // Two classes of a file may have the same name.
                    let is_itself = one.qualified_name() == class.qualified_name()
                        && one.location().line() == class.location().line();
                    !is_itself && model_name(&one) == Some(parent)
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
            self.add(member, code, comodel, message);
        }
        if let Some(path) = text("related") {
            self.path(member, "odoo-field", path);
        }
        if facts.kind() == "monetary"
            && let Some(name) = text("currency_field")
        {
            self.path(member, "odoo-field", name);
        }
        let groups = text("groups").unwrap_or_default().split(',');
        for id in groups.map(|id| id.trim().trim_start_matches('!')) {
            if let Some((code, message)) = self.core.missing_record(self.module, id, GROUPS) {
                self.add(member, code, id, message);
            }
        }
        self.choices(member, facts);
        for name in facts
            .arguments()
            .iter()
            .filter_map(|one| one.name.as_deref())
        {
            if let Some(message) = self.core.parameter_error(self.module, name) {
                self.add(member, "odoo-field", name, message);
            }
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
            self.add(member, "odoo-field", inverse, no_field(&comodel, inverse));
        }
        let place = Place {
            core: self.core,
            view,
            is_search: true,
        };
        let terms = match argument(facts, "domain") {
            None => Vec::new(),
            Some(Value::List(terms)) => terms.clone(),
            Some(_) => written_domain(member),
        };
        for term in &terms {
            let path = match term {
                Value::Tuple(parts) | Value::List(parts) => parts.first().and_then(Value::as_str),
                _ => None,
            };
            for message in place.check(comodel, std::slice::from_ref(term)) {
                self.add(member, "odoo-domain", path.unwrap_or_default(), message);
            }
        }
    }

    /// Checks the arguments that take one text of a few.
    fn choices(&mut self, member: &MemberDefinitionRef<'_>, facts: &FieldFacts) {
        let on_delete: &[&str] = match facts.kind() {
            "many2one" => &["cascade", "restrict", "set null"],
            "many2many" => &["cascade", "restrict"],
            _ => &[],
        };
        let checked = [
            ("ondelete", on_delete),
            ("aggregator", &orm::AGGREGATORS),
            ("group_operator", &orm::AGGREGATORS),
        ];
        for (name, known) in checked {
            if let Some(text) = argument(facts, name).and_then(Value::as_str)
                && !known.is_empty()
                && !known.contains(&text)
            {
                let known = known.join(", ");
                let message = format!("\"{text}\" is not a value of \"{name}\" ({known})");
                self.add(member, "odoo-value", text, message);
            }
        }
        if facts.kind() == "selection"
            && let Some(key) = argument(facts, "default").and_then(Value::as_str)
            && let Some(message) =
                self.core
                    .key_error(self.module, self.model.name(), member.name(), key)
        {
            self.add(member, "odoo-value", key, message);
        }
    }

    /// Checks the models that actions in the class open and the filters that they turn on.
    fn actions(&mut self) {
        let extent = self.class.extent();
        let path = extent.path().to_string_lossy().into_owned();
        let source = self.core.source(&path);
        let windows = source.windows.iter().filter_map(|spot| {
            let error = self.core.model_error(self.module, &spot.2, &path)?;
            Some((spot, error))
        });
        let searched = source.searched.iter().filter_map(|spot| {
            let error = self.core.search_error(self.module, None, &spot.2)?;
            Some((spot, ("odoo-field", error)))
        });
        for ((line, column, _), (code, message)) in windows.chain(searched) {
            let (Ok(line), Ok(column)) = (u32::try_from(*line), u32::try_from(*column)) else {
                continue;
            };
            if (extent.start_line()..=extent.end_line()).contains(&line) {
                self.found.push(Finding {
                    line,
                    column,
                    code,
                    message,
                });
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
                    self.add(member, "odoo-field", name, message);
                } else {
                    self.path(member, "odoo-field", name);
                }
            }
        }
    }

    fn attribute(&mut self, member: &MemberDefinitionRef<'_>) {
        let name = member.name();
        let text = member.extent().and_then(|extent| extent.text().ok());
        if let Some(rules) = text.as_deref().and_then(sql_rules) {
            self.declared(member, &rules);
            for column in rules.definitions().iter().flat_map(|one| sql::columns(one)) {
                self.column(member, &column);
            }
        }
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
        let Some(text) = text else {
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

    /// Checks that Odoo takes constraints and indexes that are declared in this way.
    fn declared(&mut self, member: &MemberDefinitionRef<'_>, rules: &SqlRules) {
        let name = member.name();
        if self.view.snapshot().version() < Version::V19 {
            return;
        }
        let message = match rules {
            SqlRules::Object { class, .. } if !name.starts_with('_') => format!(
                "Odoo cannot load the class: the name \"{name}\" of models.{class} must start with \
                 \"_\""
            ),
            SqlRules::List(_) => {
                format!("Odoo ignores \"{name}\" since 19.0: use models.Constraint")
            }
            SqlRules::Object { .. } => return,
        };
        self.add(member, "odoo-field", name, message);
    }

    /// Checks a column that a constraint or an index names.
    fn column(&mut self, member: &MemberDefinitionRef<'_>, name: &str) {
        let model = self.model;
        self.path(member, "odoo-field", name);
        // `res.users` has a column for a field that is not stored.
        let mut classes = model.linearization();
        let makes_columns = classes.any(|class| {
            let is_own = class.qualified_name().starts_with("odoo.addons.");
            is_own
                && ["init", "_auto_init"]
                    .iter()
                    .any(|one| class.member(one).is_some())
        });
        if let Some(field) = model.field(name).found()
            && !field::is_column(&field)
            && !makes_columns
        {
            let model = model.name();
            let message =
                format!("Field \"{name}\" of \"{model}\" is not stored: it has no column");
            self.add(member, "odoo-field", name, message);
        }
    }

    fn path(&mut self, member: &MemberDefinitionRef<'_>, code: &'static str, path: &str) {
        if let Walk::Missing(message) = walk(self.core, self.view, self.model, path) {
            self.add(member, code, path, message);
        }
    }

    fn method_name(&mut self, member: &MemberDefinitionRef<'_>, name: &str) {
        let model = self.model;
        if model.kind() != ModelKind::Abstract
            && let Lookup::Absent = model.member(name)
        {
            self.add(member, "odoo-method", name, no_method(&model, name));
        }
    }
}

/// What a statement of a class gives to the database, with the texts in SQL.
enum SqlRules {
    /// `_sql_constraints = [(name, definition, message)]`
    List(Vec<String>),
    /// `_code = models.Constraint(definition)`
    Object {
        class: String,
        definition: Option<String>,
    },
}

impl SqlRules {
    fn definitions(&self) -> &[String] {
        match self {
            Self::List(definitions) => definitions,
            Self::Object { definition, .. } => definition.as_slice(),
        }
    }
}

fn sql_rules(statement: &str) -> Option<SqlRules> {
    const LIST: &str = "_sql_constraints";
    const CLASSES: [&str; 3] = ["Constraint", "Index", "UniqueIndex"];
    if !statement.contains(LIST) && !CLASSES.iter().any(|one| statement.contains(one)) {
        return None;
    }
    let module = parse_module(statement.trim_start()).ok()?;
    let assign = module.syntax().body.first()?.as_assign_stmt()?;
    if let Expr::Call(ExprCall {
        func, arguments, ..
    }) = &*assign.value
    {
        let class = func.as_attribute_expr()?.attr.as_str();
        return CLASSES.contains(&class).then(|| SqlRules::Object {
            class: class.to_owned(),
            definition: arguments.args.first().and_then(text),
        });
    }
    let is_list = |target: &Expr| target.as_name_expr().is_some_and(|name| name.id == LIST);
    if !assign.targets.iter().any(is_list) {
        return None;
    }
    let items = match &*assign.value {
        Expr::List(list) => &list.elts[..],
        Expr::Tuple(tuple) => &tuple.elts[..],
        _ => &[],
    };
    let rows = items.iter().filter_map(Expr::as_tuple_expr);
    let definitions = rows.filter_map(|row| text(row.elts.get(1)?));
    Some(SqlRules::List(definitions.collect()))
}

fn text(expression: &Expr) -> Option<String> {
    let text = expression.as_string_literal_expr()?;
    Some(text.value.to_str().to_owned())
}

fn argument<'f>(facts: &'f FieldFacts, name: &str) -> Option<&'f Value> {
    let is_named = |argument: &&Argument| argument.name.as_deref() == Some(name);
    let found = facts.arguments().iter().find(is_named)?;
    Some(&found.value)
}

/// The line and the column in bytes where a member writes a text, alone or in a longer one.
fn place_of(member: &MemberDefinitionRef<'_>, text: &str) -> Option<(u32, u32)> {
    let extent = member.extent()?;
    let written = extent.text().ok()?;
    let find = |quoted: &str| {
        (extent.start_line()..)
            .zip(written.lines())
            .filter(|(_, line)| !line.trim_start().starts_with('#'))
            .find_map(|(number, line)| Some((number, line.find(quoted)?)))
    };
    let (line, column) = find(&format!("\"{text}\""))
        .or_else(|| find(&format!("'{text}'")))
        .or_else(|| find(text))?;
    Some((line, u32::try_from(column).ok()?))
}

/// The terms of `domain="[…]"` and `domain=lambda self: […]`.
fn written_domain(member: &MemberDefinitionRef<'_>) -> Vec<Value> {
    let text = member.extent().and_then(|extent| extent.text().ok());
    let text = text.unwrap_or_default();
    let Ok(module) = parse_module(text.trim_start()) else {
        return Vec::new();
    };
    let call = match module.syntax().body.first() {
        Some(Stmt::Assign(assign)) => assign.value.as_call_expr(),
        Some(Stmt::AnnAssign(assign)) => assign.value.as_deref().and_then(Expr::as_call_expr),
        _ => None,
    };
    let domain = call.and_then(|call| call.arguments.find_keyword("domain"));
    let terms = match domain.map(|keyword| &keyword.value) {
        Some(Expr::Lambda(function)) => literal(&function.body),
        Some(Expr::StringLiteral(text)) => return domain_terms(text.value.to_str()),
        _ => Value::None,
    };
    match terms {
        Value::List(terms) => terms,
        _ => Vec::new(),
    }
}

/// The terms of a domain in a text.
pub(crate) fn domain_terms(text: &str) -> Vec<Value> {
    match parse_expression(text.trim()).map(|found| literal(&found.syntax().body)) {
        Ok(Value::List(terms)) => terms,
        _ => Vec::new(),
    }
}

/// The value of a literal; anything else is computed.
fn literal(expression: &Expr) -> Value {
    match expression {
        Expr::StringLiteral(text) => Value::Str(text.value.to_str().into()),
        Expr::BooleanLiteral(flag) => Value::Bool(flag.value),
        Expr::NoneLiteral(_) => Value::None,
        Expr::List(list) => Value::List(list.elts.iter().map(literal).collect()),
        Expr::Tuple(tuple) => Value::Tuple(tuple.elts.iter().map(literal).collect()),
        _ => Value::Computed("…".into()),
    }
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
    items.iter().filter_map(text).collect()
}

/// The name of the model that a class builds or extends.
pub(crate) fn model_name<'v>(class: &DefinitionRef<'v>) -> Option<&'v str> {
    match class.model() {
        ModelName::Literal(name) => Some(name),
        _ => None,
    }
}
