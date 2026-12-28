// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What the text of one file tells and mypy does not pass on.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{CmpOp, Expr, ExprCall, ExprCompare, ExprName, Stmt};
use ruff_python_parser::parse_module;
use ruff_text_size::TextSize;

/// An attribute in a file: the line, the column in bytes and the name.
pub(crate) type Spot = (usize, usize, String);

/// Facts about a file.
#[derive(Default)]
pub(crate) struct Source {
    /// The texts with which the file asks whether a model, a field or a module is there:
    /// `"sale.order" in self.env`, `hasattr(record, "x")`. It expects that they may be absent.
    pub(crate) asked: HashSet<String>,
    /// The texts that attributes are set to or compared with: `order.state = "draft"`,
    /// `order.state in ("draft", "sent")`.
    pub(crate) keys: HashMap<Spot, Vec<String>>,
    /// Where a key leaves the variable of a dict, and the key: `vals.pop("name")`.
    pub(crate) popped: Vec<Spot>,
    /// The XML ids that the file refers to.
    pub(crate) ids: HashSet<String>,
    /// The variables of functions with a dict that nothing else can change: each `values = {…}`
    /// whose name is then only read or written by key, asked for a method of a dict or returned.
    pub(crate) closed: Vec<Spot>,
}

impl Source {
    pub(crate) fn new(text: &str) -> Self {
        let mut reader = Reader {
            ends: text.match_indices('\n').map(|(at, _)| at).collect(),
            found: Self::default(),
        };
        if let Ok(module) = parse_module(text) {
            reader.visit_body(&module.syntax().body);
        }
        reader.found
    }
}

struct Reader {
    /// The ends of lines.
    ends: Vec<usize>,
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
const REFERENCES: [&str; 6] = [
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

impl Reader {
    fn ask(&mut self, expression: &Expr) {
        match expression {
            Expr::StringLiteral(text) => {
                self.found.asked.insert(text.value.to_str().to_owned());
            }
            Expr::List(list) => list.elts.iter().for_each(|item| self.ask(item)),
            Expr::Tuple(tuple) => tuple.elts.iter().for_each(|item| self.ask(item)),
            _ => {}
        }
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
        let offset = start.to_usize();
        let line = self.ends.partition_point(|end| *end < offset);
        let start = line
            .checked_sub(1)
            .and_then(|before| self.ends.get(before))
            .map_or(0, |end| end + 1);
        (line + 1, offset - start, name.to_owned())
    }

    fn pop(&mut self, call: &ExprCall) {
        if let Expr::Attribute(function) = &*call.func
            && function.attr.as_str() == "pop"
            && let Expr::Name(owner) = &*function.value
            && let Some(Expr::StringLiteral(key)) = call.arguments.args.first()
        {
            let spot = self.spot(owner.range.start(), key.value.to_str());
            self.found.popped.push(spot);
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
                    self.add_keys(left, right);
                }
                CmpOp::Eq | CmpOp::NotEq => {
                    self.add_keys(left, right);
                    self.add_keys(right, left);
                }
                _ => {}
            }
        }
    }
}

impl<'a> Visitor<'a> for Reader {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        if let Stmt::FunctionDef(function) = statement {
            let mut uses = Uses::default();
            uses.visit_body(&function.body);
            for name in uses.dicts {
                if !uses.open.contains(name.id.as_str()) {
                    let spot = self.spot(name.range.start(), name.id.as_str());
                    self.found.closed.push(spot);
                }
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
            Expr::Call(call) => {
                self.pop(call);
                let name = match &*call.func {
                    Expr::Name(name) => name.id.as_str(),
                    Expr::Attribute(attribute) => attribute.attr.as_str(),
                    _ => "",
                };
                let is_lookup = |function: &Expr| match function {
                    Expr::Attribute(attribute) => holds_names(&attribute.value),
                    _ => false,
                };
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
                if QUESTIONS.contains(&name) || (name == "get" && is_lookup(&call.func)) {
                    call.arguments.args.iter().for_each(|item| self.ask(item));
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expression);
    }
}

/// Methods that leave the values of a dict as they are.
const READING: [&str; 5] = ["copy", "get", "items", "keys", "values"];

/// How a function uses its variables.
#[derive(Default)]
struct Uses<'a> {
    /// The targets of `values = {…}`.
    dicts: Vec<&'a ExprName>,
    /// The names of variables whose dict other code may change.
    open: HashSet<&'a str>,
}

impl<'a> Visitor<'a> for Uses<'a> {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        match statement {
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                for target in &assign.targets {
                    match target {
                        Expr::Name(name) if assign.value.is_dict_expr() => self.dicts.push(name),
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
                if let Expr::Subscript(item) = &*assign.target {
                    self.open(&item.value);
                }
                visitor::walk_stmt(self, statement);
            }
            Stmt::Return(result) if result.value.as_ref().is_some_and(|one| one.is_name_expr()) => {
            }
            _ => visitor::walk_stmt(self, statement),
        }
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Name(name) => {
                self.open.insert(name.id.as_str());
            }
            Expr::Subscript(item) if item.value.is_name_expr() => self.visit_expr(&item.slice),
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
    fn open(&mut self, owner: &'a Expr) {
        if let Expr::Name(name) = owner {
            self.open.insert(name.id.as_str());
        }
    }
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
        let names: Vec<_> = found.iter().map(|(_, _, name)| name.as_str()).collect();
        assert_eq!(names, ["kept"]);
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
