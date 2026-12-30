// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Assignments in methods whose first value tells mypy too little about the variable.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{BoolOp, Expr, Stmt, StmtFunctionDef, UnaryOp};
use ruff_text_size::{Ranged, TextRange};

use crate::lines::{Lines, Span};
use crate::passed::{passed, shape};

/// An assignment that mypy has to read in another way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Opened {
    pub(crate) statement: Span,
    /// Whether the variable may hold anything: `domain = [("name", "=", "x")]` may get
    /// `("id", "=", 1)` later.
    pub(crate) is_open: bool,
    /// Parts of the value that stand for another type: `any`, `false`, `dict`, `list`
    /// or `rows`.
    pub(crate) parts: Vec<(Span, &'static str)>,
}

/// What a method gives to a variable; there is no value when only running code knows it.
struct Given<'a> {
    name: &'a str,
    value: Option<&'a Expr>,
    is_declared: bool,
    statement: &'a Stmt,
}

/// The assignments of one method.
pub(crate) fn opened(function: &StmtFunctionDef, lines: &Lines<'_>) -> Vec<Opened> {
    let mut all = Vec::new();
    add_statements(&function.body, &mut all);
    let mut found = Found {
        lines,
        statements: Vec::new(),
        parts: HashMap::new(),
        open: domains(function, &all),
    };
    let given: Vec<_> = all.iter().flat_map(|one| given(one)).collect();
    found.keep_false(&all, &given);
    found.open_empty(&all, &given);
    found.open_passed(function, &given);
    found.finish()
}

struct Found<'a, 't> {
    lines: &'a Lines<'t>,
    /// The assignments with parts, in the order of their finding.
    statements: Vec<TextRange>,
    parts: HashMap<TextRange, Vec<(Span, &'static str)>>,
    open: Vec<TextRange>,
}

impl Found<'_, '_> {
    fn add(&mut self, statement: &Stmt, part: &Expr, kind: &'static str) {
        let span = self.lines.span(part);
        let range = statement.range();
        if !self.parts.contains_key(&range) {
            self.statements.push(range);
        }
        self.parts.entry(range).or_default().push((span, kind));
    }

    /// `partner if … else False` is a record or `False`. mypy would widen `False` to `bool`, and
    /// `if partner:` would leave `True` there. A variable that had a value before keeps its type.
    fn keep_false(&mut self, all: &[&Stmt], given: &[Given<'_>]) {
        let mut set_before = HashSet::new();
        for one in given {
            if let Some(value) = one.value {
                let is_first = !set_before.contains(one.name);
                self.keep(one.statement, value, if is_first { "false" } else { "any" });
            }
            set_before.insert(one.name);
        }
        for statement in all {
            let (target, value) = match statement {
                Stmt::Assign(assign) => (assign.targets.first(), Some(&*assign.value)),
                Stmt::AnnAssign(assign) => (Some(&*assign.target), assign.value.as_deref()),
                _ => continue,
            };
            if let (Some(Expr::Attribute(_) | Expr::Subscript(_)), Some(value)) = (target, value) {
                self.keep(statement, value, "false");
            }
        }
    }

    /// Gives a type to the `False` that a condition or `or` may end with.
    fn keep(&mut self, statement: &Stmt, value: &Expr, kind: &'static str) {
        if is_flag(value) {
            return;
        }
        match value {
            Expr::If(condition) => {
                for end in [&*condition.body, &*condition.orelse] {
                    if is_false(end) {
                        self.add(statement, end, kind);
                    } else {
                        self.keep(statement, end, kind);
                    }
                }
            }
            Expr::BoolOp(either) if either.op == BoolOp::Or => {
                if let Some(last) = either.values.last().filter(|last| is_false(last)) {
                    self.add(statement, last, kind);
                }
            }
            _ => {}
        }
    }

    /// `False` stands for a missing value: after `partner = False` a variable may get a record,
    /// and one with a record may lose it. mypy would take the first value for the type of all.
    fn open_empty(&mut self, all: &[&Stmt], given: &[Given<'_>]) {
        let declared: HashSet<_> = names(given, |one| one.is_declared);
        let filled = names(given, |one| !one.value.is_some_and(is_flag));
        let dicts = filled_dicts(all);
        for one in given.iter().filter(|one| !declared.contains(one.name)) {
            let Some(value) = one.value else {
                continue;
            };
            if filled.contains(one.name) && is_false(value) {
                self.add(one.statement, value, "any");
            } else if dicts.contains(one.name) {
                self.open_items(one.statement, value);
            }
        }
    }

    /// Opens the values of a dict that starts with nothing but flags.
    fn open_items(&mut self, statement: &Stmt, value: &Expr) {
        match value {
            Expr::Dict(dict) if dict.items.iter().all(|item| is_flag(&item.value)) => {
                for item in dict.items.iter().filter(|item| is_false(&item.value)) {
                    self.add(statement, &item.value, "any");
                }
            }
            Expr::DictComp(made) if is_false(&made.value) => {
                self.add(statement, &made.value, "any");
            }
            Expr::Call(call) => {
                let is_maker = matches!(
                    &*call.func,
                    Expr::Attribute(method) if method.attr.as_str() == "fromkeys"
                );
                if is_maker && call.arguments.args.last().is_some_and(is_false) {
                    self.add(statement, value, "dict");
                }
            }
            _ => {}
        }
    }

    /// Values of records are of different types, while mypy takes the first ones for the type of
    /// all: `values = {"name": "x"}` could not get `values["price"] = 1`.
    fn open_passed(&mut self, function: &StmtFunctionDef, given: &[Given<'_>]) {
        let passed = passed(function);
        let declared = names(given, |one| one.is_declared);
        for one in given.iter().filter(|one| !declared.contains(one.name)) {
            let Some(value) = one.value else {
                continue;
            };
            let kind = shape(value);
            if passed.values.contains(one.name)
                && let Some(kind) = kind
            {
                self.add(one.statement, value, kind);
            } else if passed.commands.contains(one.name) && kind == Some("rows") {
                self.add(one.statement, value, "list");
            }
        }
    }

    fn finish(mut self) -> Vec<Opened> {
        let open = self.open.clone();
        for range in open.iter().filter(|one| !self.parts.contains_key(one)) {
            self.statements.push(*range);
        }
        let ranges = self.statements.iter();
        ranges
            .map(|range| Opened {
                statement: self.lines.span(range),
                is_open: open.contains(range),
                parts: self.parts.get(range).cloned().unwrap_or_default(),
            })
            .collect()
    }
}

fn names<'a>(given: &[Given<'a>], suits: impl Fn(&Given<'a>) -> bool) -> HashSet<&'a str> {
    let found = given.iter().filter(|one| suits(one));
    found.map(|one| one.name).collect()
}

/// The statements of a function in their order, without those of functions and classes in it.
fn add_statements<'a>(body: &'a [Stmt], found: &mut Vec<&'a Stmt>) {
    for statement in body {
        found.push(statement);
        match statement {
            Stmt::If(one) => {
                add_statements(&one.body, found);
                for clause in &one.elif_else_clauses {
                    add_statements(&clause.body, found);
                }
            }
            Stmt::For(one) => {
                add_statements(&one.body, found);
                add_statements(&one.orelse, found);
            }
            Stmt::While(one) => {
                add_statements(&one.body, found);
                add_statements(&one.orelse, found);
            }
            Stmt::With(one) => add_statements(&one.body, found),
            Stmt::Match(one) => {
                for case in &one.cases {
                    add_statements(&case.body, found);
                }
            }
            Stmt::Try(one) => {
                add_statements(&one.body, found);
                for handler in &one.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    add_statements(&handler.body, found);
                }
                add_statements(&one.orelse, found);
                add_statements(&one.finalbody, found);
            }
            _ => {}
        }
    }
}

/// The variables that a statement sets.
fn given(statement: &Stmt) -> Vec<Given<'_>> {
    let one = |name, value, is_declared| Given {
        name,
        value,
        is_declared,
        statement,
    };
    let unclear = |target| {
        let names = names_in(target).into_iter();
        names.map(|name| one(name, None, false)).collect()
    };
    match statement {
        Stmt::Assign(assign) => {
            let targets = assign.targets.iter();
            let pairs = targets.flat_map(|target| pairs(target, &assign.value));
            pairs.map(|(name, value)| one(name, value, false)).collect()
        }
        Stmt::AnnAssign(assign) => match &*assign.target {
            Expr::Name(name) => vec![one(name.id.as_str(), assign.value.as_deref(), true)],
            _ => Vec::new(),
        },
        Stmt::For(each) => unclear(&each.target),
        Stmt::With(with) => {
            let targets = with.items.iter().filter_map(|item| {
                let target = item.optional_vars.as_deref()?;
                Some(names_in(target))
            });
            targets
                .flatten()
                .map(|name| one(name, None, false))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The names in a target with their values: `partner, lines = False, []`.
fn pairs<'a>(target: &'a Expr, value: &'a Expr) -> Vec<(&'a str, Option<&'a Expr>)> {
    if let Expr::Name(name) = target {
        return vec![(name.id.as_str(), Some(value))];
    }
    if let (Some(targets), Some(values)) = (items(target), items(value))
        && targets.len() == values.len()
        && !targets.iter().chain(values).any(Expr::is_starred_expr)
    {
        let pairs = targets.iter().zip(values);
        return pairs
            .flat_map(|(target, value)| match target {
                Expr::Name(name) => vec![(name.id.as_str(), Some(value))],
                _ => without_values(target),
            })
            .collect();
    }
    without_values(target)
}

fn without_values(target: &Expr) -> Vec<(&str, Option<&Expr>)> {
    let names = names_in(target).into_iter();
    names.map(|name| (name, None)).collect()
}

fn items(expression: &Expr) -> Option<&[Expr]> {
    match expression {
        Expr::Tuple(tuple) => Some(&tuple.elts),
        Expr::List(list) => Some(&list.elts),
        _ => None,
    }
}

fn names_in(target: &Expr) -> Vec<&str> {
    if let Expr::Name(name) = target {
        return vec![name.id.as_str()];
    }
    let parts = items(target).unwrap_or_default();
    parts.iter().flat_map(names_in).collect()
}

/// The variables with dicts that get something else than flags: `result[key] = record`.
fn filled_dicts<'a>(all: &[&'a Stmt]) -> HashSet<&'a str> {
    let mut found = HashSet::new();
    for assign in all.iter().filter_map(|one| one.as_assign_stmt()) {
        if is_flag(&assign.value) {
            continue;
        }
        for target in &assign.targets {
            if let Expr::Subscript(item) = target
                && let Expr::Name(owner) = &*item.value
            {
                found.insert(owner.id.as_str());
            }
        }
    }
    found
}

fn is_false(value: &Expr) -> bool {
    matches!(value, Expr::BooleanLiteral(flag) if !flag.value)
}

/// Whether the expression can give nothing but `True` and `False`.
fn is_flag(value: &Expr) -> bool {
    match value {
        Expr::BoolOp(joined) => joined.values.iter().all(is_flag),
        Expr::If(condition) => is_flag(&condition.body) && is_flag(&condition.orelse),
        Expr::UnaryOp(unary) => unary.op == UnaryOp::Not,
        Expr::BooleanLiteral(_) | Expr::Compare(_) => true,
        _ => false,
    }
}

/// The first assignments of variables that ever get a domain, when nothing reads them before.
fn domains(function: &StmtFunctionDef, all: &[&Stmt]) -> Vec<TextRange> {
    let parameters = function.parameters.iter().map(|one| one.name().as_str());
    let parameters: HashSet<_> = parameters.collect();
    let mut first: HashMap<&str, &Stmt> = HashMap::new();
    let mut wanted = Vec::new();
    for statement in all {
        let (targets, value) = match statement {
            Stmt::Assign(assign) => (&assign.targets[..], Some(&*assign.value)),
            Stmt::AnnAssign(assign) => (
                std::slice::from_ref(&*assign.target),
                assign.value.as_deref(),
            ),
            _ => continue,
        };
        for name in targets.iter().filter_map(Expr::as_name_expr) {
            let name = name.id.as_str();
            if parameters.contains(name) {
                continue;
            }
            first.entry(name).or_insert(statement);
            if value.is_some_and(|value| is_domain(name, value)) && !wanted.contains(&name) {
                wanted.push(name);
            }
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut uses = Uses::default();
    uses.visit_body(&function.body);
    let is_read_later = |name: &&str| {
        let assign = first.get(name)?.as_assign_stmt()?;
        let [Expr::Name(target)] = &assign.targets[..] else {
            return None;
        };
        let is_first = uses.first.get(name) == Some(&target.range);
        is_first.then_some(assign.range)
    };
    wanted.iter().filter_map(is_read_later).collect()
}

/// The first place of each name in a function.
#[derive(Default)]
struct Uses<'a> {
    first: HashMap<&'a str, TextRange>,
}

impl<'a> Visitor<'a> for Uses<'a> {
    fn visit_expr(&mut self, expression: &'a Expr) {
        if let Expr::Name(name) = expression {
            let first = self.first.entry(name.id.as_str()).or_insert(name.range);
            if name.range.start() < first.start() {
                *first = name.range;
            }
        }
        visitor::walk_expr(self, expression);
    }
}

fn is_domain(name: &str, value: &Expr) -> bool {
    let Expr::List(list) = value else {
        return false;
    };
    if list.elts.is_empty() {
        return name.ends_with("domain");
    }
    list.elts.iter().all(|term| match term {
        Expr::Tuple(term) => matches!(&term.elts[..], [_, Expr::StringLiteral(_), _]),
        Expr::StringLiteral(operator) => matches!(operator.value.to_str(), "&" | "|" | "!"),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::{Opened, opened};
    use crate::lines::Lines;
    use ruff_python_parser::parse_module;

    fn read(text: &str) -> Vec<Opened> {
        let module = parse_module(text).unwrap();
        let function = module.syntax().body[0].as_function_def_stmt().unwrap();
        opened(function, &Lines::new(text))
    }

    /// The line, whether the variable is open, and the kinds of the parts.
    fn short(text: &str) -> Vec<(usize, bool, Vec<&'static str>)> {
        let found = read(text).into_iter();
        let kinds = |one: &Opened| one.parts.iter().map(|part| part.1).collect();
        found
            .map(|one| (one.statement.0, one.is_open, kinds(&one)))
            .collect()
    }

    #[test]
    fn a_domain_is_open_unless_it_is_read_before() {
        let text = "
def f(self, given):
    domain = [('name', '=', 'x')]
    given = [('name', '=', 'x')]
    other = [1]
";
        assert_eq!(short(text), [(3, true, vec![])]);
        let text = "
def f(self):
    print(terms)
    terms = ['|']
";
        assert_eq!(short(text), []);
    }

    #[test]
    fn false_stands_for_a_missing_value() {
        let text = "
def f(self, flag):
    partner = False
    if flag:
        partner = self.partner_id
    is_done = False
    is_done = flag == 1
    rows = {'a': False, 'b': True}
    rows['a'] = self
    owner = self if flag else False
    self.owner = self or False
";
        let expected = [
            (10, false, vec!["false"]),
            (11, false, vec!["false"]),
            (3, false, vec!["any"]),
            (8, false, vec!["any"]),
        ];
        assert_eq!(short(text), expected);
    }
}
