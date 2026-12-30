// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What the text of one file tells and mypy does not pass on.

use std::collections::{BTreeSet, HashMap, HashSet};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{CmpOp, Expr, ExprCall, ExprCompare, ExprDict, ExprName, Stmt, UnaryOp};
use ruff_python_parser::parse_module;
use ruff_text_size::{Ranged, TextSize};

use crate::lines::Lines;
use crate::opened::{Opened, opened};
use crate::passed::{is_dict_call, is_written};
use crate::written::Start;

/// An attribute in a file: the line, the column and the name.
pub(crate) type Spot = (usize, usize, String);

/// Facts about a file.
#[derive(Default)]
pub(crate) struct Source {
    /// The texts with which the file asks whether a model, a field or a module is there:
    /// `"sale.order" in self.env`, `hasattr(record, "x")`. It expects that they may be absent.
    pub(crate) asked: HashSet<String>,
    /// The names that the file looks for in `super()`: `hasattr(super(), "_compute_city")`.
    pub(crate) parents: BTreeSet<String>,
    /// The texts that attributes are set to or compared with: `order.state = "draft"`,
    /// `order.state in ("draft", "sent")`.
    pub(crate) keys: HashMap<Spot, Vec<String>>,
    /// The attributes that are only compared with texts.
    pub(crate) compared: HashSet<Spot>,
    /// Where the file reads what only the id of a new record has: `record.id.origin`.
    pub(crate) new_ids: HashSet<Spot>,
    /// The XML ids that the file refers to.
    pub(crate) ids: HashSet<String>,
    /// The modules whose records may be absent: `env.ref("sale.x", raise_if_not_found=False)`.
    pub(crate) optional: HashSet<String>,
    /// The modules that the file looks for by name: `env["ir.module.module"]._get("sale")`,
    /// `….search([("name", "=", "sale")])`, `env.ref("base.module_sale")`.
    pub(crate) modules: HashSet<String>,
    /// Where functions fill variables with a dict that nothing else can change: each `values = {…}`
    /// whose name is only read or written by key, asked for a method of a dict or returned before
    /// the second place, with that place.
    pub(crate) closed: HashMap<Start, Start>,
    /// Where actions that open a window name their models, and the names:
    /// `{"type": "ir.actions.act_window", "res_model": "sale.order"}`.
    pub(crate) windows: Vec<Spot>,
    /// Where contexts turn on filters, and the names of these: `{"search_default_mine": 1}`,
    /// `context["search_default_mine"] = 1`, `with_context(search_default_mine=1)`.
    pub(crate) searched: Vec<Spot>,
    /// The assignments in methods that mypy has to read in another way, by the names of the
    /// classes and the lines where these end.
    pub(crate) opened: HashMap<(String, usize), Vec<Opened>>,
}

impl Source {
    pub(crate) fn new(text: &str) -> Self {
        let mut reader = Reader {
            lines: Lines::new(text),
            found: Self::default(),
        };
        if let Ok(module) = parse_module(text) {
            reader.visit_body(&module.syntax().body);
        }
        reader.found
    }
}

struct Reader<'t> {
    lines: Lines<'t>,
    found: Source,
}

/// Calls that always ask.
const QUESTIONS: [&str; 5] = [
    "hasattr",
    "getattr",
    "_get",
    "ensure_installed",
    "fields_get",
];

/// Calls whose first argument is an XML id or a list of groups.
pub(crate) const REFERENCES: [&str; 6] = [
    "ref",
    "browse_ref",
    "has_group",
    "has_groups",
    "user_has_groups",
    "_for_xml_id",
];

/// The last name of the expression: `fields` of `self.fields`, `env` of `self.env["x"]`.
fn last_name(expression: &Expr) -> Option<&str> {
    match expression {
        Expr::Name(name) => Some(&name.id),
        Expr::Attribute(attribute) => Some(&attribute.attr),
        Expr::Call(call) => last_name(&call.func),
        Expr::Subscript(subscript) => last_name(&subscript.value),
        _ => None,
    }
}

/// Whether the expression starts with the model of modules, as `env["ir.module.module"].sudo()`.
fn holds_modules(expression: &Expr) -> bool {
    match expression {
        Expr::Attribute(attribute) => holds_modules(&attribute.value),
        Expr::Call(call) => holds_modules(&call.func),
        Expr::Subscript(subscript) => matches!(
            &*subscript.slice,
            Expr::StringLiteral(text) if text.value.to_str() == "ir.module.module"
        ),
        _ => false,
    }
}

/// The texts of a literal or of a list of them.
fn texts(expression: &Expr) -> Vec<String> {
    match expression {
        Expr::StringLiteral(text) => vec![text.value.to_str().to_owned()],
        Expr::List(list) => list.elts.iter().flat_map(texts).collect(),
        Expr::Tuple(tuple) => tuple.elts.iter().flat_map(texts).collect(),
        _ => Vec::new(),
    }
}

fn has_part(name: &str, parts: &[&str]) -> bool {
    parts.iter().any(|part| name.contains(part))
}

/// Whether `….get("x")` looks among the models, the fields or the modules that there are.
fn holds_names(expression: &Expr) -> bool {
    last_name(expression).is_some_and(|name| {
        matches!(name, "env" | "registry" | "pool" | "_fields" | "fields_get")
            || has_part(name, &["module", "installed", "model"])
    })
}

/// Whether `"x" in …` looks into a dict with values, as in `"x" in vals`, and tells nothing about
/// fields. Of a record it does: `"x" in record`.
fn holds_values(expression: &Expr) -> bool {
    const PARTS: [&str; 9] = [
        "val", "data", "context", "ctx", "kwargs", "param", "post", "default", "result",
    ];
    last_name(expression).is_none_or(|name| has_part(name, &PARTS))
}

impl Reader<'_> {
    fn ask(&mut self, expression: &Expr) {
        self.found.asked.extend(texts(expression));
    }

    /// Remembers what a call asks for: `hasattr(super(), "x")`, `self.env.get("x")`.
    fn question(&mut self, name: &str, call: &ExprCall) {
        if matches!(name, "hasattr" | "getattr")
            && let [Expr::Call(owner), key, ..] = &call.arguments.args[..]
            && last_name(&owner.func) == Some("super")
        {
            self.found.parents.extend(texts(key));
        }
        let is_lookup = matches!(
            &*call.func,
            Expr::Attribute(method) if name == "get" && holds_names(&method.value)
        );
        if is_lookup || QUESTIONS.contains(&name) {
            call.arguments.args.iter().for_each(|item| self.ask(item));
        }
    }

    /// Remembers the modules that a call looks for.
    fn look_for_modules(&mut self, name: &str, call: &ExprCall) {
        let Some(first) = call.arguments.args.first() else {
            return;
        };
        let is_of_modules =
            matches!(&*call.func, Expr::Attribute(method) if holds_modules(&method.value));
        match name {
            "ensure_installed" => self.found.modules.extend(texts(first)),
            "_get" if is_of_modules => self.found.modules.extend(texts(first)),
            "ref" => {
                let ids = texts(first).into_iter();
                let names = ids.filter_map(|id| Some(id.strip_prefix("base.module_")?.to_owned()));
                self.found.modules.extend(names);
            }
            "search" | "search_count" if is_of_modules => {
                let Expr::List(domain) = first else {
                    return;
                };
                for condition in &domain.elts {
                    if let Expr::Tuple(condition) = condition
                        && let [Expr::StringLiteral(field), _, value] = &condition.elts[..]
                        && field.value.to_str() == "name"
                    {
                        self.found.modules.extend(texts(value));
                    }
                }
            }
            _ => {}
        }
    }

    fn compare_keys(&mut self, field: &Expr, keys: &Expr) {
        if let Expr::Attribute(attribute) = field {
            let spot = self.spot(attribute.range.start(), attribute.attr.as_str());
            self.found.compared.insert(spot);
        }
        self.add_keys(field, keys);
    }

    /// Remembers the texts of `keys` for `field` when it is an attribute.
    fn add_keys(&mut self, field: &Expr, keys: &Expr) {
        let Expr::Attribute(attribute) = field else {
            return;
        };
        let items = match keys {
            Expr::List(list) => &list.elts[..],
            Expr::Tuple(tuple) => &tuple.elts[..],
            Expr::Set(set) => &set.elts[..],
            single => std::slice::from_ref(single),
        };
        let texts = items.iter().filter_map(|item| match item {
            Expr::StringLiteral(text) => Some(text.value.to_str().to_owned()),
            _ => None,
        });
        let spot = self.spot(attribute.range.start(), attribute.attr.as_str());
        self.found.keys.entry(spot).or_default().extend(texts);
    }

    fn spot(&self, start: TextSize, name: &str) -> Spot {
        let (line, column) = self.lines.place(start);
        (line, column, name.to_owned())
    }

    fn turn_on(&mut self, start: TextSize, key: &str) {
        if let Some(name) = key
            .strip_prefix("search_default_")
            .filter(|name| !name.is_empty())
        {
            let spot = self.spot(start, name);
            self.found.searched.push(spot);
        }
    }

    fn open_window(&mut self, action: &ExprDict) {
        for key in action.items.iter().filter_map(|item| item.key.as_ref()) {
            if let Expr::StringLiteral(key) = key {
                self.turn_on(key.range.start(), key.value.to_str());
            }
        }
        let text = |name: &str| {
            action
                .items
                .iter()
                .find_map(|item| match (&item.key, &item.value) {
                    (Some(Expr::StringLiteral(key)), Expr::StringLiteral(value))
                        if key.value.to_str() == name =>
                    {
                        Some(value)
                    }
                    _ => None,
                })
        };
        if let (Some(kind), Some(model)) = (text("type"), text("res_model"))
            && kind.value.to_str() == "ir.actions.act_window"
        {
            let spot = self.spot(model.range.start(), model.value.to_str());
            self.found.windows.push(spot);
        }
    }

    fn refer(&mut self, call: &ExprCall) {
        let raises = call.arguments.find_argument_value("raise_if_not_found", 1);
        if let Some(Expr::StringLiteral(id)) = call.arguments.args.first()
            && let Some(Expr::BooleanLiteral(raises)) = raises
            && !raises.value
            && let Some((module, _)) = id.value.to_str().split_once('.')
        {
            self.found.optional.insert(module.to_owned());
        }
    }

    fn compare(&mut self, compare: &ExprCompare) {
        let sides = compare.operands.iter().zip(compare.operands.iter().skip(1));
        for (operator, (left, right)) in compare.ops.iter().zip(sides) {
            match operator {
                CmpOp::In | CmpOp::NotIn => {
                    if !holds_values(right) {
                        self.ask(left);
                    }
                    self.compare_keys(left, right);
                }
                CmpOp::Eq | CmpOp::NotEq => {
                    self.compare_keys(left, right);
                    self.compare_keys(right, left);
                }
                _ => {}
            }
        }
    }
}

impl<'a> Visitor<'a> for Reader<'_> {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        if let Stmt::FunctionDef(function) = statement {
            let mut uses = Uses::default();
            uses.visit_body(&function.body);
            for (name, loops) in &uses.dicts {
                let until = uses.opened(name, loops, function.range.end());
                if name.range.start() < until {
                    let place = self.lines.place(name.range.start());
                    self.found.closed.insert(place, self.lines.place(until));
                }
            }
        }
        if let Stmt::ClassDef(class) = statement {
            let methods = class.body.iter().filter_map(Stmt::as_function_def_stmt);
            let found: Vec<_> = methods.flat_map(|one| opened(one, &self.lines)).collect();
            if !found.is_empty() {
                let key = (class.name.to_string(), self.lines.line(class.range.end()));
                self.found.opened.insert(key, found);
            }
        }
        if let Stmt::Assign(assign) = statement
            && assign.value.is_string_literal_expr()
        {
            for target in &assign.targets {
                self.add_keys(target, &assign.value);
            }
        }
        visitor::walk_stmt(self, statement);
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Compare(compare) => self.compare(compare),
            Expr::Dict(action) => self.open_window(action),
            Expr::Attribute(part) if matches!(part.attr.as_str(), "origin" | "ref") => {
                if let Expr::Attribute(id) = &*part.value
                    && id.attr.as_str() == "id"
                {
                    let spot = self.spot(id.range.start(), "id");
                    self.found.new_ids.insert(spot);
                }
            }
            Expr::Subscript(item) if item.ctx.is_store() => {
                if let Expr::StringLiteral(key) = &*item.slice {
                    self.turn_on(key.range.start(), key.value.to_str());
                }
            }
            Expr::Call(call) => {
                for keyword in &call.arguments.keywords {
                    if let Some(key) = &keyword.arg {
                        self.turn_on(keyword.range.start(), key.as_str());
                    }
                }
                let name = match &*call.func {
                    Expr::Name(name) => name.id.as_str(),
                    Expr::Attribute(attribute) => attribute.attr.as_str(),
                    _ => "",
                };
                self.look_for_modules(name, call);
                if name == "ref" {
                    self.refer(call);
                }
                let first = call.arguments.args.first();
                let id = first.filter(|_| REFERENCES.contains(&name));
                let groups = call.arguments.find_keyword("groups").map(|one| &one.value);
                for text in id.into_iter().chain(groups) {
                    if let Expr::StringLiteral(text) = text {
                        let ids = text.value.to_str().split(',');
                        let ids = ids.map(|id| id.trim().trim_start_matches('!').to_owned());
                        self.found.ids.extend(ids);
                    }
                }
                self.question(name, call);
            }
            _ => {}
        }
        visitor::walk_expr(self, expression);
    }
}

/// Methods that leave the values of a dict as they are.
const READING: [&str; 6] = ["copy", "get", "items", "keys", "pop", "values"];

/// How a function uses its variables.
#[derive(Default)]
struct Uses<'a> {
    /// The targets of `values = {…}` with the loops around them.
    dicts: Vec<(&'a ExprName, Vec<TextSize>)>,
    /// The variables whose dict other code may change, with the places and the loops around them.
    open: Vec<(&'a str, TextSize, Vec<TextSize>)>,
    /// The starts of the loops around the statement.
    loops: Vec<TextSize>,
}

impl<'a> Visitor<'a> for Uses<'a> {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        match statement {
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                for target in &assign.targets {
                    match target {
                        Expr::Name(name) if is_written(&assign.value) => {
                            self.dicts.push((name, self.loops.clone()));
                        }
                        Expr::Subscript(item) if item.slice.is_string_literal_expr() => {
                            self.visit_expr(target);
                        }
                        Expr::Subscript(item) => {
                            self.visit_expr(&item.slice);
                            visitor::walk_expr(self, &item.value);
                            self.open(&item.value);
                        }
                        _ => self.visit_expr(target),
                    }
                }
            }
            Stmt::AugAssign(assign) => {
                if let Expr::Subscript(item) = &*assign.target
                    && !item.slice.is_string_literal_expr()
                {
                    self.open(&item.value);
                }
                visitor::walk_stmt(self, statement);
            }
            Stmt::Return(result) if result.value.as_ref().is_some_and(|one| one.is_name_expr()) => {
            }
            Stmt::Expr(one) if let Some(call) = filling(&one.value) => {
                self.visit_arguments(&call.arguments);
            }
            Stmt::If(one) => {
                self.test(&one.test);
                self.visit_body(&one.body);
                for clause in &one.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        self.test(test);
                    }
                    self.visit_body(&clause.body);
                }
            }
            Stmt::For(_) | Stmt::While(_) => {
                self.loops.push(statement.start());
                visitor::walk_stmt(self, statement);
                self.loops.pop();
            }
            _ => visitor::walk_stmt(self, statement),
        }
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Name(_) => self.open(expression),
            Expr::Subscript(item) if item.value.is_name_expr() => self.visit_expr(&item.slice),
            Expr::UnaryOp(one) if one.op == UnaryOp::Not => self.test(&one.operand),
            Expr::Dict(dict) => {
                for item in &dict.items {
                    match &item.key {
                        Some(key) => {
                            self.visit_expr(key);
                            self.visit_expr(&item.value);
                        }
                        None => self.test(&item.value),
                    }
                }
            }
            Expr::Call(call) if is_dict_call(call) => {
                for base in &call.arguments.args {
                    self.test(base);
                }
                for one in &call.arguments.keywords {
                    self.visit_expr(&one.value);
                }
            }
            Expr::Call(call) => {
                if let Expr::Attribute(method) = &*call.func
                    && method.value.is_name_expr()
                    && READING.contains(&method.attr.as_str())
                {
                    self.visit_arguments(&call.arguments);
                } else {
                    visitor::walk_expr(self, expression);
                }
            }
            Expr::Compare(compare)
                if matches!(*compare.ops, [CmpOp::In | CmpOp::NotIn])
                    && compare.operands.last().is_some_and(Expr::is_name_expr) =>
            {
                compare
                    .operands
                    .first()
                    .into_iter()
                    .for_each(|one| self.visit_expr(one));
            }
            _ => visitor::walk_expr(self, expression),
        }
    }
}

impl<'a> Uses<'a> {
    /// Visits an expression that gives nobody the dict itself: `if values`, `{**values}`.
    fn test(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Name(_) => {}
            Expr::BoolOp(one) => one.values.iter().for_each(|value| self.test(value)),
            _ => self.visit_expr(expression),
        }
    }

    fn open(&mut self, owner: &'a Expr) {
        if let Expr::Name(name) = owner {
            let place = name.range.start();
            self.open
                .push((name.id.as_str(), place, self.loops.clone()));
        }
    }

    /// The place from which on other code may change a dict: the first use that gives it away, or
    /// the start of the loop that comes to this use again with the same dict.
    fn opened(&self, dict: &ExprName, around: &[TextSize], end: TextSize) -> TextSize {
        let own = self
            .open
            .iter()
            .filter(|(name, ..)| *name == dict.id.as_str());
        let places = own.filter_map(|(_, place, loops)| {
            // What was given away before is another dict, unless a loop comes there again.
            let is_met =
                *place > dict.range.start() || loops.iter().any(|one| around.contains(one));
            let mut outer = loops.iter().filter(|one| !around.contains(one));
            is_met.then(|| outer.next().copied().unwrap_or(*place))
        });
        places.min().unwrap_or(end)
    }
}

/// The call that puts known keys into a dict: `values.update(name=1)`,
/// `values.setdefault("name", 1)`.
fn filling(value: &Expr) -> Option<&ExprCall> {
    let call = value.as_call_expr()?;
    let method = call.func.as_attribute_expr()?;
    let is_text = |key: Option<&Expr>| key.is_some_and(Expr::is_string_literal_expr);
    let is_known = |value: &Expr| {
        let dict = value.as_dict_expr();
        dict.is_some_and(|dict| dict.items.iter().all(|one| is_text(one.key.as_ref())))
    };
    let is_filling = match method.attr.as_str() {
        "update" => {
            let mut named = call.arguments.keywords.iter();
            call.arguments.args.iter().all(is_known) && named.all(|one| one.arg.is_some())
        }
        "setdefault" => call.arguments.args.len() == 2 && is_text(call.arguments.args.first()),
        _ => false,
    };
    (is_filling && method.value.is_name_expr()).then_some(call)
}

#[cfg(test)]
mod tests {
    use super::Source;

    const TEXT: &str = "
def f(self):
    if \"sale.order\" in self.env:
        self.env[\"stock.move\"]
    if hasattr(self, \"x_flag\"):
        self.state = \"draft\"
    self.modules._get(\"sale\")
    if vals.get(\"price\") or \"day\" in vals:
        self.env.get(\"purchase.order\")
";

    #[test]
    fn questions_are_found_and_uses_are_not() {
        let asked = Source::new(TEXT).asked;
        assert!(
            ["sale.order", "x_flag", "sale", "purchase.order"]
                .iter()
                .all(|name| asked.contains(*name))
        );
        assert_eq!(asked.len(), 4);
    }

    #[test]
    fn modules_are_found_in_all_ways_to_look_for_them() {
        let text = "
def f(self):
    self.env['ir.module.module']._get('one')
    self.env['ir.module.module'].sudo().search([('name', '=', 'two'), ('state', '=', 'installed')])
    self.env['ir.module.module'].search_count([('name', 'in', ['three', 'four'])])
    self.env.ref('base.module_five').state
    self.ensure_installed('six')
    self.env['ir.model']._get('res.partner')
    self.env['product.product'].search([('name', '=', 'Desk')])
";
        let modules = Source::new(text).modules;
        assert!(
            ["one", "two", "three", "four", "five", "six"]
                .iter()
                .all(|name| modules.contains(*name))
        );
        assert_eq!(modules.len(), 6);
    }

    #[test]
    fn dicts_that_nothing_changes_are_found() {
        let text = "
def f(self, key):
    kept = {'a': 1}
    kept['b'] = 2
    given = {'a': 1}
    self.change(given)
    counted = {'a': 1}
    counted['a'] += 1
    unclear = {'a': 1}
    unclear[key] = 1
    if 'a' in kept:
        return kept
    return kept.get('a')
";
        let found = Source::new(text).closed;
        let mut lines: Vec<_> = found.into_iter().map(|(from, to)| (from.0, to.0)).collect();
        lines.sort_unstable();
        assert_eq!(lines, [(3, 13), (5, 6), (7, 13), (9, 10)]);
    }

    #[test]
    fn a_loop_comes_to_a_dict_again() {
        let text = "
def f(self):
    outer = {'a': 1}
    for one in self:
        one.write(outer)
        inner = {'a': 1}
        one.write(inner)
";
        let found = Source::new(text).closed;
        assert_eq!(found.get(&(3, 4)), Some(&(4, 4)));
        assert_eq!(found.get(&(6, 8)), Some(&(7, 18)));
    }

    #[test]
    fn keys_are_found_by_place() {
        let text = "a.state = 'x'\nif 'y' == a.state or a.b.state in ('z', 'w'): pass\n";
        let keys = Source::new(text).keys;
        let at = |line, column| keys.get(&(line, column, "state".to_owned())).cloned();
        assert_eq!(at(1, 0), Some(vec!["x".to_owned()]));
        assert_eq!(at(2, 10), Some(vec!["y".to_owned()]));
        assert_eq!(at(2, 21), Some(vec!["z".to_owned(), "w".to_owned()]));
    }
}
