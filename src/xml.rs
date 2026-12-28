// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Names in data files: models, fields, methods and XML ids.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use om_struct::{FieldRef, Lookup, ModelRef, View};
use pyo3::prelude::*;
use roxmltree::{Document, Node};
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, ExprContext};
use ruff_python_parser::parse_expression;

use crate::check::domain_terms;
use crate::core::{Core, GROUPS};
use crate::data::{self, options};
use crate::domain::{Place, wrong_key};
use crate::field::{self, FieldType};
use crate::names::{Walk, no_method, order_fields, walk};

/// One mistake in a data file.
#[pyclass(frozen, get_all, module = "om_mypy._native")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DataFinding {
    /// The path from the directory of the module.
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

/// Attributes of elements in views with a condition on the record.
const CONDITIONS: [&str; 4] = ["invisible", "readonly", "required", "column_invisible"];

/// What conditions may name besides fields.
const GIVEN: [&str; 34] = [
    "abs",
    "active_id",
    "active_ids",
    "active_model",
    "all",
    "allowed_company_ids",
    "any",
    "bool",
    "companies",
    "context",
    "context_today",
    "current_company_id",
    "current_date",
    "datetime",
    "dict",
    "false",
    "float",
    "id",
    "int",
    "len",
    "list",
    "max",
    "min",
    "now",
    "parent",
    "relativedelta",
    "round",
    "set",
    "str",
    "time",
    "today",
    "true",
    "tuple",
    "uid",
];

/// The models that a part of a view may show. The part of an inherited view may stand among the
/// fields of the lines, and only the whole view tells where.
type Shown<'v> = Vec<ModelRef<'v>>;

pub(crate) fn check(core: &Core, module: &str, directory: &Path) -> Vec<DataFinding> {
    let Some(view) = core.view(module) else {
        return Vec::new();
    };
    let files = data::listed(directory).into_iter().map(|file| {
        let text = fs::read_to_string(directory.join(&file)).ok();
        (file, text)
    });
    let files: Vec<_> = files.collect();
    let mut check = Check {
        core,
        view: &view,
        module,
        file: "",
        text: "",
        found: Vec::new(),
        comodels: HashMap::new(),
    };
    for (file, text) in &files {
        check.file = file;
        check.text = text.as_deref().unwrap_or_default();
        match Path::new(file).extension().and_then(|end| end.to_str()) {
            _ if text.is_none() => {
                if !directory.join(file).exists() {
                    let message = "The manifest lists this file, but there is none".to_owned();
                    check.add(1, "odoo-data", message);
                }
            }
            Some("xml") => check.xml(),
            Some("csv") => check.csv(),
            _ => {}
        }
    }
    check.found
}

struct Check<'v> {
    core: &'v Core,
    view: &'v View,
    module: &'v str,
    file: &'v str,
    text: &'v str,
    found: Vec<DataFinding>,
    /// The models to which the fields of a model lead.
    comodels: HashMap<&'v str, Vec<ModelRef<'v>>>,
}

impl<'v> Check<'v> {
    fn add(&mut self, line: u32, code: &'static str, message: String) {
        let at = usize::try_from(line).unwrap_or(1).saturating_sub(1);
        let is_ignored = |text: &str| text.contains("type: ignore");
        if !self.text.lines().nth(at).is_some_and(is_ignored) {
            self.found.push(DataFinding {
                file: self.file.to_owned(),
                line,
                code,
                message,
            });
        }
    }

    fn at(&mut self, node: Node<'_, '_>, code: &'static str, message: String) {
        let line = node.document().text_pos_at(node.range().start).row;
        self.add(line, code, message);
    }

    /// Reports at the line of an attribute.
    fn on(&mut self, node: Node<'_, '_>, attribute: &str, (code, message): (&'static str, String)) {
        let place = node.attribute_node(attribute).map(|one| one.range().start);
        let start = place.unwrap_or(node.range().start);
        let line = node.document().text_pos_at(start).row;
        self.add(line, code, message);
    }

    fn model(&self, name: &str) -> Option<ModelRef<'v>> {
        self.view.model(name).found()
    }

    fn xml(&mut self) {
        let text = self.text;
        let document = match Document::parse_with_options(text, options()) {
            Ok(document) => document,
            Err(error) => {
                self.add(error.pos().row, "odoo-data", format!("Broken XML: {error}"));
                return;
            }
        };
        for node in document.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                "record" if node.has_attribute("model") => self.record(node),
                "menuitem" => {
                    self.id(node, "action", "ir.actions.");
                    self.id(node, "parent", "ir.ui.menu");
                    self.groups(node);
                }
                "template" => {
                    self.id(node, "inherit_id", "ir.ui.view");
                    self.groups(node);
                }
                "function" => self.function(node),
                _ => {}
            }
            self.mentioned(node);
        }
    }

    fn full(&self, id: &str) -> String {
        if id.contains('.') {
            id.to_owned()
        } else {
            format!("{}.{id}", self.module)
        }
    }

    /// An attribute with an XML id of a record whose model begins with `wanted`.
    fn id(&mut self, node: Node<'_, '_>, attribute: &str, wanted: &str) {
        if let Some(id) = node.attribute(attribute).filter(|id| !id.is_empty()) {
            let id = self.full(id.trim());
            if let Some(error) = self.core.missing_record(self.module, &id, wanted) {
                self.on(node, attribute, error);
            }
        }
    }

    fn groups(&mut self, node: Node<'_, '_>) {
        let groups = node.attribute("groups").unwrap_or_default().split(',');
        for id in groups.map(|id| id.trim().trim_start_matches(['!', '-'])) {
            if id.contains('.')
                && let Some(error) = self.core.missing_record(self.module, id, GROUPS)
            {
                self.on(node, "groups", error);
            }
        }
    }

    /// `eval="[(4, ref('base.group_user'))]"` and `name="%(sale.action_orders)d"`.
    fn mentioned(&mut self, node: Node<'_, '_>) {
        let attributes: Vec<_> = node.attributes().collect();
        for attribute in attributes {
            let text = attribute.value();
            let mut ids: BTreeSet<_> = between(text, "%(", ")d").collect();
            if attribute.name() == "eval" {
                ids.extend(referred(text));
            }
            for id in ids {
                let id = self.full(id);
                if let Some(error) = self.core.missing_record(self.module, &id, "") {
                    self.on(node, attribute.name(), error);
                }
            }
        }
    }

    fn function(&mut self, node: Node<'_, '_>) {
        let (Some(name), Some(method)) = (node.attribute("model"), node.attribute("name")) else {
            return;
        };
        if let Some(error) = self.core.missing_model(self.module, name) {
            self.on(node, "model", error);
        } else if let Some(model) = self.model(name)
            && let Lookup::Absent = model.member(method)
        {
            self.on(node, "name", ("odoo-method", no_method(&model, method)));
        }
    }

    fn record(&mut self, node: Node<'_, '_>) {
        let name = node.attribute("model").unwrap_or_default();
        if let Some(error) = self.core.missing_model(self.module, name) {
            self.on(node, "model", error);
        }
        let Some(model) = self.model(name) else {
            return;
        };
        let fields: Vec<_> = node
            .children()
            .filter(|one| one.has_tag_name("field"))
            .collect();
        for field in &fields {
            self.value(*field, model);
        }
        let text = |name: &str| {
            let is_named = |one: &&Node<'_, '_>| one.attribute("name") == Some(name);
            let found = fields.iter().find(is_named)?;
            let text = found.text()?.trim();
            (!found.has_attribute("eval") && !text.is_empty()).then(|| text.to_owned())
        };
        let field = |name: &str| {
            let mut found = fields.iter();
            found
                .find(|one| one.attribute("name") == Some(name))
                .copied()
        };
        match name {
            "ir.ui.view" => {
                let shown = text("model");
                let is_part = field("inherit_id").is_some();
                if let (Some(name), Some(place)) = (&shown, field("model")) {
                    self.named_model(place, name);
                }
                let shown = shown.and_then(|name| self.view.model(&name).found());
                if let Some(arch) = field("arch") {
                    let models = match shown {
                        Some(model) if is_part => self.with_lines(model),
                        Some(model) => vec![model],
                        None => Vec::new(),
                    };
                    for part in arch.children().filter(Node::is_element) {
                        self.arch(part, &models);
                    }
                }
            }
            "ir.actions.act_window" => {
                if let (Some(name), Some(place)) = (text("res_model"), field("res_model")) {
                    self.named_model(place, &name);
                    if let (Some(domain), Some(place)) = (text("domain"), field("domain"))
                        && let Some(model) = self.view.model(&name).found()
                    {
                        self.domain(place, None, model, &domain);
                    }
                }
            }
            "ir.rule" => {
                let id = field("model_id").and_then(|one| one.attribute("ref"));
                let model = id.and_then(|id| self.reflected_model(id));
                if let (Some(model), Some(domain), Some(place)) =
                    (model, text("domain_force"), field("domain_force"))
                {
                    self.domain(place, None, model, &domain);
                }
            }
            _ => {}
        }
    }

    fn named_model(&mut self, place: Node<'_, '_>, name: &str) {
        if let Some((code, message)) = self.core.missing_model(self.module, name) {
            self.at(place, code, message);
        }
    }

    /// The model that `sale.model_sale_order` stands for.
    fn reflected_model(&self, id: &str) -> Option<ModelRef<'v>> {
        let name = id.rsplit('.').next()?.strip_prefix("model_")?;
        let mut models = self.view.models();
        models.find(|model| model.name().replace('.', "_") == name)
    }

    /// `<field name="…">` of a record.
    fn value(&mut self, node: Node<'_, '_>, model: ModelRef<'v>) {
        // `name@fr` is a translation.
        let name = node
            .attribute("name")
            .and_then(|name| name.split('@').next());
        let Some(name) = name else {
            return;
        };
        let field = match walk(self.core, self.view, model, name) {
            Walk::Field(field) => field,
            Walk::Missing(_) if self.core.is_taken_out(&model, name) => return,
            Walk::Missing(message) => {
                self.on(node, "name", ("odoo-field", message));
                return;
            }
            Walk::Unknown => return,
        };
        let kind = FieldType::new(&field, self.view.snapshot().version());
        if let Some(id) = node.attribute("ref").filter(|id| !id.is_empty()) {
            let id = self.full(id.trim());
            if let Some(error) = self.reference(&id, &kind) {
                self.on(node, "ref", error);
            }
        }
        if let (Some(domain), Some(comodel)) = (node.attribute("search"), &kind.comodel)
            && let Some(comodel) = self.view.model(comodel).found()
        {
            self.domain(node, Some("search"), comodel, domain);
        }
        let is_plain = ["eval", "ref", "search", "type", "file"]
            .iter()
            .all(|name| !node.has_attribute(*name));
        let text = node.text().unwrap_or_default().trim();
        if let Some(keys) = &kind.keys
            && is_plain
            && !text.is_empty()
            && !keys.iter().any(|key| key == text)
        {
            self.at(node, "odoo-value", wrong_key(name, keys, text));
        }
    }

    /// What is wrong with an XML id for a field.
    fn reference(&self, id: &str, field: &FieldType) -> Option<(&'static str, String)> {
        if let Some(error) = self.core.missing_record(self.module, id, "") {
            return Some(error);
        }
        let comodel = field.comodel.as_deref()?;
        let name = id.rsplit('.').next().unwrap_or_default();
        if comodel == "ir.model" && name.starts_with("model_") {
            return self.core.missing_reflected(self.module, id);
        }
        let (_, owner) = self.core.record(id)?;
        let message = self.core.ids_error(self.module, comodel, &owner)?;
        Some(("odoo-xmlid", message))
    }

    fn domain(
        &mut self,
        node: Node<'_, '_>,
        attribute: Option<&str>,
        model: ModelRef<'v>,
        text: &str,
    ) {
        let place = Place {
            core: self.core,
            view: self.view,
            is_search: true,
        };
        for message in place.check(model, &domain_terms(text)) {
            self.on(
                node,
                attribute.unwrap_or_default(),
                ("odoo-domain", message),
            );
        }
    }

    /// The model with those of its lines, and with the lines of these.
    fn with_lines(&mut self, model: ModelRef<'v>) -> Shown<'v> {
        let mut names = BTreeSet::from([model.name()]);
        let lines = self.comodels(model);
        let further: Vec<_> = lines.iter().flat_map(|one| self.comodels(*one)).collect();
        let mut found = vec![model];
        found.extend(
            lines
                .into_iter()
                .chain(further)
                .filter(|one| names.insert(one.name())),
        );
        found
    }

    fn comodels(&mut self, model: ModelRef<'v>) -> Vec<ModelRef<'v>> {
        if let Some(known) = self.comodels.get(model.name()) {
            return known.clone();
        }
        let fields = model.fields();
        let lines =
            fields.filter(|field| matches!(field.kind(), "one2many" | "many2many" | "many2one"));
        let mut names = HashSet::new();
        let found = lines.filter_map(|field| self.comodel(&field));
        let found: Vec<_> = found.filter(|one| names.insert(one.name())).collect();
        self.comodels.insert(model.name(), found.clone());
        found
    }

    fn comodel(&self, field: &FieldRef<'_>) -> Option<ModelRef<'v>> {
        self.model(&field::comodel(field)?)
    }

    /// An element of a view and all below; without models only XML ids are known.
    fn arch(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>]) {
        self.groups(node);
        self.attributes(node, models);
        let name = node.attribute("name").unwrap_or_default();
        let inner = match node.tag_name().name() {
            "attribute" => return,
            "field" | "groupby" if !name.is_empty() && !name.starts_with("__") => {
                self.shown_field(node, models, name)
            }
            "button" if node.attribute("type") == Some("object") => {
                self.button(node, models, name);
                models.to_vec()
            }
            "filter" => {
                self.filter(node, models);
                models.to_vec()
            }
            _ => models.to_vec(),
        };
        for part in node.children().filter(Node::is_element) {
            self.arch(part, &inner);
        }
    }

    /// Checks a field in a view and gives the models of what is inside.
    fn shown_field(
        &mut self,
        node: Node<'_, '_>,
        models: &[ModelRef<'v>],
        name: &str,
    ) -> Shown<'v> {
        self.path(node, "name", models, name);
        let fields = models.iter().filter_map(|model| model.field(name).found());
        let inner: Vec<_> = fields.filter_map(|field| self.comodel(&field)).collect();
        if let (Some(domain), [comodel]) = (node.attribute("domain"), &inner[..]) {
            self.domain(node, Some("domain"), *comodel, domain);
        }
        match node.attribute("position") {
            Some("after" | "before" | "replace") => models.to_vec(),
            _ => inner,
        }
    }

    fn button(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>], name: &str) {
        let is_absent = |model: &ModelRef<'_>| matches!(model.member(name), Lookup::Absent);
        if let Some(first) = models.first()
            && !name.is_empty()
            && models.iter().all(is_absent)
        {
            self.on(node, "name", ("odoo-method", no_method(first, name)));
        }
    }

    fn filter(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>]) {
        if let (Some(domain), [model]) = (node.attribute("domain"), models) {
            self.domain(node, Some("domain"), *model, domain);
        }
        if let Some(field) = node.attribute("date") {
            self.path(node, "date", models, field);
        }
        if let Some(path) = node.attribute("context").and_then(group_by) {
            let path = path.split(':').next().unwrap_or_default();
            self.path(node, "context", models, path);
        }
    }

    /// The fields in attributes of any element.
    fn attributes(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>]) {
        let order = node.attribute("default_order").unwrap_or_default();
        for field in order_fields(order) {
            self.path(node, "default_order", models, field);
        }
        if node.has_tag_name("calendar") {
            for name in ["date_start", "date_stop", "date_delay", "all_day"] {
                if let Some(field) = node.attribute(name) {
                    self.path(node, name, models, field);
                }
            }
        }
        for condition in CONDITIONS {
            let names = node.attribute(condition).map(free_names);
            for name in names.unwrap_or_default() {
                self.path(node, condition, models, &name);
            }
        }
    }

    /// Reports a path that suits none of the models.
    fn path(&mut self, node: Node<'_, '_>, attribute: &str, models: &[ModelRef<'v>], path: &str) {
        let mut first = None;
        for model in models {
            match walk(self.core, self.view, *model, path) {
                Walk::Missing(message) => {
                    first.get_or_insert(message);
                }
                _ => return,
            }
        }
        if let Some(message) = first {
            self.on(node, attribute, ("odoo-field", message));
        }
    }

    fn csv(&mut self) {
        let name = Path::new(self.file)
            .file_stem()
            .and_then(|name| name.to_str());
        let name = name
            .unwrap_or_default()
            .split('-')
            .next()
            .unwrap_or_default();
        if let Some((code, message)) = self.core.missing_model(self.module, name) {
            self.add(1, code, message);
        }
        let Some(model) = self.model(name) else {
            return;
        };
        let mut rows = data::rows(self.text).into_iter();
        let Some((_, header)) = rows.next() else {
            return;
        };
        let mut ids = Vec::new();
        for (at, column) in header.iter().enumerate() {
            let parts = column.trim().split(['/', ':']).collect::<Vec<_>>();
            let (path, is_id) = match &parts[..] {
                [path @ .., "id"] => (path, true),
                [path @ .., ".id"] | path => (path, false),
            };
            let path = path.join(".");
            let path = path.split('@').next().unwrap_or_default().to_owned();
            if path.is_empty() {
                continue;
            }
            match walk(self.core, self.view, model, &path) {
                Walk::Missing(message) => self.add(1, "odoo-field", message),
                Walk::Field(field) if is_id => {
                    ids.push((at, FieldType::new(&field, self.view.snapshot().version())));
                }
                _ => {}
            }
        }
        for (line, row) in rows {
            for (at, field) in &ids {
                let cell = row.get(*at).map_or("", String::as_str);
                let cell = cell.split(',').map(str::trim).filter(|id| !id.is_empty());
                let errors = cell.filter_map(|id| self.reference(&self.full(id), field));
                for (code, message) in errors.collect::<Vec<_>>() {
                    self.add(line, code, message);
                }
            }
        }
    }
}

/// The ids in `[(4, ref('base.group_user'))]`.
fn referred(code: &str) -> Vec<&str> {
    // `obj().env['account.chart.template'].ref('…')` takes ids of its own.
    let is_call = |before: &str| {
        before.ends_with("env.")
            || !before.ends_with(|one: char| one.is_alphanumeric() || matches!(one, '_' | '.'))
    };
    let calls = code.match_indices("ref(");
    let calls = calls.filter(|(at, _)| is_call(&code[..*at]));
    let ids = calls.filter_map(|(at, start)| {
        let rest = &code[at + start.len()..];
        let quote = rest
            .chars()
            .next()
            .filter(|one| matches!(one, '\'' | '"'))?;
        let (id, rest) = rest[1..].split_once(quote)?;
        rest.trim_start().starts_with(')').then_some(id)
    });
    ids.collect()
}

/// The texts between two marks.
fn between<'t>(text: &'t str, start: &'t str, end: &'t str) -> impl Iterator<Item = &'t str> {
    text.split(start)
        .skip(1)
        .filter_map(move |rest| Some(rest.split_once(end)?.0))
        .filter(|id| {
            let is_part = |one: char| one.is_alphanumeric() || matches!(one, '_' | '.' | '-');
            !id.is_empty() && id.chars().all(is_part)
        })
}

/// The path of `{'group_by': 'date:month'}`.
fn group_by(context: &str) -> Option<String> {
    let parsed = parse_expression(context.trim()).ok()?;
    let Expr::Dict(items) = &*parsed.syntax().body else {
        return None;
    };
    items
        .items
        .iter()
        .find_map(|item| match (&item.key, &item.value) {
            (Some(Expr::StringLiteral(key)), Expr::StringLiteral(path))
                if key.value.to_str() == "group_by" =>
            {
                Some(path.value.to_str().to_owned()).filter(|path| !path.is_empty())
            }
            _ => None,
        })
}

/// The names in a condition that only the record can give.
fn free_names(condition: &str) -> BTreeSet<String> {
    let mut names = Names::default();
    if let Ok(parsed) = parse_expression(condition.trim()) {
        names.visit_expr(&parsed.syntax().body);
    }
    let is_given = |name: &String| names.bound.contains(name) || GIVEN.contains(&name.as_str());
    names
        .read
        .iter()
        .filter(|name| !is_given(name))
        .cloned()
        .collect()
}

#[derive(Default)]
struct Names {
    read: BTreeSet<String>,
    bound: BTreeSet<String>,
}

impl<'a> Visitor<'a> for Names {
    fn visit_expr(&mut self, expression: &'a Expr) {
        if let Expr::Name(name) = expression {
            let names = match name.ctx {
                ExprContext::Load => &mut self.read,
                _ => &mut self.bound,
            };
            names.insert(name.id.to_string());
        }
        visitor::walk_expr(self, expression);
    }
}

#[cfg(test)]
mod tests {
    use super::{between, free_names, group_by, referred};

    #[test]
    fn conditions_name_fields() {
        let names = free_names("state != 'done' or parent.kind == uid or any(x for x in line_ids)");
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["line_ids", "state"]);
        assert!(free_names("1").is_empty());
    }

    #[test]
    fn a_filter_groups_by_a_path() {
        assert_eq!(
            group_by("{'group_by': 'day:month'}").as_deref(),
            Some("day:month")
        );
        assert_eq!(group_by("{'a': 1}"), None);
    }

    #[test]
    fn references_are_found_in_code() {
        let code =
            "[(4, ref('base.a')), (4, ref(\"b\" )), href('c'), ref('d' + x), chart.ref('e')]";
        assert_eq!(referred(code), ["base.a", "b"]);
    }

    #[test]
    fn actions_are_found_in_texts() {
        let ids: Vec<_> = between("{'a': %(shop.open)d, 'b': '%(x y)d'}", "%(", ")d").collect();
        assert_eq!(ids, ["shop.open"]);
    }
}
