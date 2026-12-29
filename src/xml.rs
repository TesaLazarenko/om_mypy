// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Names in data files: models, fields, methods and XML ids.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use om_struct::{FieldRef, Lookup, ModelRef, View};
use pyo3::prelude::*;
use roxmltree::{Attribute, Document, Node};
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{CmpOp, Expr, ExprContext};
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
                }
                "template" => self.id(node, "inherit_id", "ir.ui.view"),
                "function" => self.function(node),
                _ => {}
            }
            self.mentioned(node);
            if let Some(groups) = node.attribute("groups") {
                self.groups(node, "groups", groups);
            } else if node.has_tag_name("attribute") && node.attribute("name") == Some("groups") {
                self.groups(node, "name", node.text().unwrap_or_default());
            }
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

    fn groups(&mut self, node: Node<'_, '_>, attribute: &str, groups: &str) {
        for id in groups
            .split(',')
            .map(|id| id.trim().trim_start_matches(['!', '-']))
        {
            if id.contains('.')
                && let Some(error) = self.core.missing_record(self.module, id, GROUPS)
            {
                self.on(node, attribute, error);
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
            if attribute.name() == "t-call"
                && text.contains('.')
                && !text.contains('{')
                && let Some(error) = self.core.missing_record(self.module, text, "ir.ui.view")
            {
                self.on(node, "t-call", error);
            }
            if attribute.name() == "context" {
                for error in self.context_errors(None, text) {
                    self.on(node, "context", ("odoo-field", error));
                }
            }
            for id in ids {
                let id = self.full(id);
                if let Some(error) = self.core.missing_record(self.module, &id, "") {
                    self.on(node, attribute.name(), error);
                }
            }
        }
    }

    /// What is wrong with the keys `default_…` and `search_default_…` of a context for a model.
    fn context_errors(&self, model: Option<&str>, context: &str) -> Vec<String> {
        let parts = context.split(['"', '\'']);
        let keys = parts.clone().zip(parts.skip(1));
        let keys = keys.filter(|(_, after)| after.trim_start().starts_with(':'));
        keys.filter_map(|(key, _)| {
            if let Some(name) = key.strip_prefix("search_default_") {
                self.core.search_error(self.module, model, name)
            } else {
                let name = key.strip_prefix("default_")?;
                self.core.default_error(self.module, name)
            }
        })
        .collect()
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
                let shown = shown.and_then(|name| self.view.model(&name).found());
                if let Some(arch) = field("arch") {
                    let models = match shown {
                        Some(model) if is_part => self.with_lines(model),
                        Some(model) => vec![model],
                        None => Vec::new(),
                    };
                    // Nobody tells where a whole view is shown, and a part may stand in the lines.
                    let around = if is_part { &models[..] } else { &[] };
                    for part in arch.children().filter(Node::is_element) {
                        self.arch(part, &models, around);
                    }
                }
            }
            "ir.actions.act_window" => {
                let name = text("res_model");
                let shown = name.and_then(|name| self.view.model(&name).found());
                if let (Some(model), Some(domain), Some(place)) =
                    (shown, text("domain"), field("domain"))
                {
                    self.domain(place, None, &[model], &domain);
                }
            }
            "ir.rule" => {
                let id = field("model_id").and_then(|one| one.attribute("ref"));
                let model = id.and_then(|id| self.reflected_model(id));
                if let (Some(model), Some(domain), Some(place)) =
                    (model, text("domain_force"), field("domain_force"))
                {
                    self.domain(place, None, &[model], &domain);
                }
            }
            "ir.actions.report" => {
                let is_page = text("report_type").is_none_or(|kind| kind.starts_with("qweb"));
                if let (Some(id), Some(place)) = (text("report_name"), field("report_name"))
                    && is_page
                    && id.contains('.')
                    && let Some((code, message)) =
                        self.core.missing_record(self.module, &id, "ir.ui.view")
                {
                    self.at(place, code, message);
                }
            }
            "ir.cron" | "ir.actions.server" => {
                let id = field("model_id").and_then(|one| one.attribute("ref"));
                let model = id.and_then(|id| self.reflected_model(id));
                if let (Some(code), Some(place)) = (text("code"), field("code")) {
                    self.code(place, model, &code);
                }
            }
            _ => {}
        }
    }

    /// The code of a server action, whose `model` is an empty record.
    fn code(&mut self, place: Node<'_, '_>, model: Option<ModelRef<'v>>, code: &str) {
        let methods: BTreeSet<_> = attributes_of(code, "model").collect();
        for name in methods {
            if let Some(model) = model
                && let Lookup::Absent = model.member(name)
            {
                self.at(place, "odoo-method", no_method(&model, name));
            }
        }
        let single = between(code, "env['", "']");
        let names: BTreeSet<_> = single.chain(between(code, "env[\"", "\"]")).collect();
        for name in names {
            self.named_model(place, name);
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
            self.domain(node, Some("search"), &[comodel], domain);
        }
        let is_plain = ["eval", "ref", "search", "type", "file"]
            .iter()
            .all(|name| !node.has_attribute(*name));
        let text = node.text().unwrap_or_default().trim();
        if name == "context" && is_plain {
            let mut around = node
                .parent()
                .into_iter()
                .flat_map(|record| record.children());
            let shown = around.find(|one| one.attribute("name") == Some("res_model"));
            let shown = shown.and_then(|one| one.text()).map(str::trim);
            for error in self.context_errors(shown, text) {
                self.at(node, "odoo-field", error);
            }
        }
        let is_name = matches!(name, "model" | "res_model") && kind.keys.is_none();
        if is_name
            && is_plain
            && !text.is_empty()
            && (text.contains('.') || model.name().starts_with("ir."))
        {
            self.named_model(node, text);
        }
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
        models: &[ModelRef<'v>],
        text: &str,
    ) {
        let place = Place {
            core: self.core,
            view: self.view,
            is_search: true,
        };
        let terms = domain_terms(text);
        let mut errors = models.iter().map(|model| place.check(*model, &terms));
        let first = errors.next().unwrap_or_default();
        if errors.any(|other| other.is_empty()) {
            return; // It suits another of the models that the part may show.
        }
        for message in first {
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
    /// `around` has the models of the lines' `parent`.
    fn arch(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>], around: &[ModelRef<'v>]) {
        self.attributes(node, models, around);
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
        let is_inside = matches!(node.tag_name().name(), "field" | "groupby")
            && !matches!(
                node.attribute("position"),
                Some("after" | "before" | "replace")
            );
        let around = if is_inside { models } else { around };
        for part in node.children().filter(Node::is_element) {
            self.arch(part, &inner, around);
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
        if let Some(domain) = node.attribute("domain") {
            self.domain(node, Some("domain"), &inner, domain);
            for name in Condition::read(domain).fields {
                self.path(node, "domain", models, &name);
            }
        }
        let everywhere = [models, &inner].concat();
        for name in node.attribute("options").into_iter().flat_map(named_fields) {
            self.path(node, "options", &everywhere, &name);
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
        if let Some(domain) = node.attribute("domain") {
            self.domain(node, Some("domain"), models, domain);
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
    fn attributes(&mut self, node: Node<'_, '_>, models: &[ModelRef<'v>], around: &[ModelRef<'v>]) {
        let place = node.attribute("expr").unwrap_or_default();
        let single = between(place, "field[@name='", "'");
        for name in single.chain(between(place, "field[@name=\"", "\"")) {
            self.path(node, "expr", models, name);
        }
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
        let attributes: Vec<_> = node.attributes().collect();
        for attribute in attributes {
            let condition = attribute.name();
            if CONDITIONS.contains(&condition) || condition.starts_with("decoration-") {
                self.condition(node, attribute, models, around);
            }
            if condition.starts_with("t-") {
                for name in attributes_of(attribute.value(), "record") {
                    self.path(node, condition, models, name);
                }
            }
        }
    }

    fn condition(
        &mut self,
        node: Node<'_, '_>,
        attribute: Attribute<'_, '_>,
        models: &[ModelRef<'v>],
        around: &[ModelRef<'v>],
    ) {
        let read = Condition::read(attribute.value());
        for name in &read.fields {
            self.path(node, attribute.name(), models, name);
        }
        for name in &read.fields_around {
            self.path(node, attribute.name(), around, name);
        }
        for (is_around, name, key) in &read.keys {
            let models = if *is_around { around } else { models };
            self.key(node, attribute.name(), models, (name, key));
        }
    }

    /// Reports a text that no module makes a key of the selection.
    fn key(
        &mut self,
        node: Node<'_, '_>,
        attribute: &str,
        models: &[ModelRef<'v>],
        (name, key): (&str, &str),
    ) {
        if self.core.is_partial(self.module) {
            return;
        }
        let whole = self.core.whole_view();
        let version = whole.snapshot().version();
        let models = models
            .iter()
            .filter_map(|model| whole.model(model.name()).found());
        let fields = models.filter_map(|model| model.field(name).found());
        let keys = fields.map(|field| FieldType::new(&field, version).keys.unwrap_or_default());
        let keys: Vec<_> = keys.collect();
        let is_wrong = |keys: &Vec<String>| !keys.is_empty() && !keys.iter().any(|one| one == key);
        if let Some(first) = keys.first()
            && !key.is_empty()
            && keys.iter().all(is_wrong)
        {
            self.on(node, attribute, ("odoo-value", wrong_key(name, first, key)));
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

/// The names in `{'color_field': 'color'}`.
fn named_fields(options: &str) -> Vec<String> {
    let parsed = parse_expression(options.trim());
    let Ok(Expr::Dict(options)) = parsed.map(|one| *one.into_syntax().body) else {
        return Vec::new();
    };
    let named = options
        .items
        .iter()
        .filter_map(|item| match (&item.key, &item.value) {
            (Some(Expr::StringLiteral(key)), Expr::StringLiteral(name)) => {
                let is_field = key.value.to_str().ends_with("_field") && !name.value.is_empty();
                is_field.then(|| name.value.to_str().to_owned())
            }
            _ => None,
        });
    named.collect()
}

/// The names after `owner.` in code.
fn attributes_of<'t>(code: &'t str, owner: &'t str) -> impl Iterator<Item = &'t str> {
    let is_part = |one: char| one.is_alphanumeric() || one == '_';
    code.match_indices(owner).filter_map(move |(at, _)| {
        let is_whole = !code[..at].ends_with(|one| is_part(one) || matches!(one, '.' | '\'' | '"'));
        let rest = code[at + owner.len()..].strip_prefix('.')?;
        let end = rest.find(|one| !is_part(one)).unwrap_or(rest.len());
        (is_whole && end > 0).then(|| &rest[..end])
    })
}

/// What a condition of a view reads.
#[derive(Default)]
struct Condition {
    /// The names that only the record can give.
    fields: BTreeSet<String>,
    /// The names after `parent.`.
    fields_around: BTreeSet<String>,
    /// The texts that a field is compared with, and whether it is one of `parent`.
    keys: Vec<(bool, String, String)>,
    bound: BTreeSet<String>,
}

impl Condition {
    fn read(text: &str) -> Self {
        let mut found = Self::default();
        if let Ok(parsed) = parse_expression(text.trim()) {
            found.visit_expr(&parsed.syntax().body);
        }
        let bound = std::mem::take(&mut found.bound);
        let is_given = |name: &str| bound.contains(name) || GIVEN.contains(&name);
        found.fields.retain(|name| !is_given(name));
        found
            .keys
            .retain(|(is_around, name, _)| *is_around || !is_given(name));
        found
    }

    fn compare(&mut self, field: &Expr, with: &Expr) {
        let (is_around, name) = match field {
            Expr::Name(name) => (false, name.id.to_string()),
            Expr::Attribute(part) if is_parent(&part.value) => (true, part.attr.to_string()),
            _ => return,
        };
        let texts = match with {
            Expr::List(list) => &list.elts[..],
            Expr::Tuple(tuple) => &tuple.elts[..],
            Expr::Set(set) => &set.elts[..],
            single => std::slice::from_ref(single),
        };
        for text in texts.iter().filter_map(Expr::as_string_literal_expr) {
            let key = text.value.to_str().to_owned();
            self.keys.push((is_around, name.clone(), key));
        }
    }
}

fn is_parent(expression: &Expr) -> bool {
    matches!(expression, Expr::Name(name) if name.id.as_str() == "parent")
}

impl<'a> Visitor<'a> for Condition {
    fn visit_expr(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Name(name) => {
                let names = match name.ctx {
                    ExprContext::Load => &mut self.fields,
                    _ => &mut self.bound,
                };
                names.insert(name.id.to_string());
            }
            Expr::Attribute(part) if is_parent(&part.value) => {
                self.fields_around.insert(part.attr.to_string());
            }
            Expr::Compare(compare) => {
                if let ([operator], [left, right]) = (&compare.ops[..], &compare.operands[..]) {
                    match operator {
                        CmpOp::Eq | CmpOp::NotEq => {
                            self.compare(left, right);
                            self.compare(right, left);
                        }
                        CmpOp::In | CmpOp::NotIn => self.compare(left, right),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expression);
    }
}

#[cfg(test)]
mod tests {
    use super::{Condition, attributes_of, between, group_by, named_fields, referred};

    #[test]
    fn conditions_name_fields() {
        let read = Condition::read(
            "state != 'done' or parent.kind in ('a', uid) or any(x for x in line_ids)",
        );
        assert_eq!(
            read.fields.into_iter().collect::<Vec<_>>(),
            ["line_ids", "state"]
        );
        assert_eq!(read.fields_around.into_iter().collect::<Vec<_>>(), ["kind"]);
        let key = |around, name: &str, key: &str| (around, name.to_owned(), key.to_owned());
        assert_eq!(
            read.keys,
            [key(false, "state", "done"), key(true, "kind", "a")]
        );
        assert!(Condition::read("1").fields.is_empty());
    }

    #[test]
    fn code_names_attributes() {
        let code = "record.a.raw_value and my_record.b or x.record.c or !record.d";
        assert_eq!(
            attributes_of(code, "record").collect::<Vec<_>>(),
            ["a", "d"]
        );
        assert_eq!(
            named_fields("{'color_field': 'color', 'x': 'y'}"),
            ["color"]
        );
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
