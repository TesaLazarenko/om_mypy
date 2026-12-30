// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Variables of a function whose dicts become values of records.

use std::collections::HashSet;

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    self as ast, Arguments, BoolOp, Expr, ExprCall, Operator, Stmt, StmtFunctionDef,
};

/// Methods of records that get values; a dict has `update` too.
const TAKING: [&str; 5] = ["copy", "copy_data", "create", "new", "write"];

/// What an expression is for a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role {
    /// `{"name": "x"}` or a list of such dicts.
    Values,
    /// What a field gets: only commands in it matter.
    Field,
    /// `(0, 0, {…})` or `Command.create({…})`.
    Command,
}

/// The names of the variables with values, and of those with lists of commands.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Passed<'a> {
    /// Without those that never get anything but one plain value: mypy knows their types.
    pub(crate) values: HashSet<&'a str>,
    pub(crate) commands: HashSet<&'a str>,
}

/// Finds the variables of a function whose dicts reach a method of records.
pub(crate) fn passed(function: &StmtFunctionDef) -> Passed<'_> {
    let mut uses = Uses::default();
    uses.visit_body(&function.body);
    if uses.taken.is_empty() {
        return Passed::default();
    }
    let mut found = Found::default();
    for value in &uses.taken {
        match value {
            Expr::Name(name) => found.meet(name.id.as_str(), Role::Values),
            _ => found.add(value, Role::Values),
        }
    }
    while let Some((name, role)) = found.waiting.pop() {
        for (_, write) in uses.writes.iter().filter(|(owner, _)| *owner == name) {
            found.follow(write, role);
        }
        for (target, over) in &uses.loops {
            if role == Role::Values && *target == name {
                match over {
                    Expr::Name(over) => found.meet(over.id.as_str(), role),
                    _ => found.add(over, role),
                }
            } else if role == Role::Values && is_name(over, name) {
                found.meet(target, role);
            }
        }
    }
    let of = |wanted| {
        let names = found.known.iter().filter(move |(_, role)| *role == wanted);
        names.map(|(name, _)| *name)
    };
    Passed {
        values: of(Role::Values)
            .filter(|name| uses.holds_dicts(name))
            .filter(|name| found.joined.contains(name) || uses.is_changed(name))
            .collect(),
        commands: of(Role::Field)
            .filter(|name| uses.holds_commands(name))
            .collect(),
    }
}

/// How a function writes to a variable.
enum Write<'a> {
    /// `x = value`, `x += value`, `x.extend(value)`, `x.update(value)`.
    Whole(&'a Expr),
    /// `x.append(value)`.
    Item(&'a Expr),
    /// `x["name"] = value`, `x.update(name=value)`.
    Key(&'a Expr),
    /// `x["name"].append(value)`.
    Inner(&'a Expr),
}

#[derive(Default)]
struct Uses<'a> {
    taken: Vec<&'a Expr>,
    writes: Vec<(&'a str, Write<'a>)>,
    loops: Vec<(&'a str, &'a Expr)>,
}

impl<'a> Uses<'a> {
    fn write(&mut self, target: &'a Expr, value: &'a Expr) {
        match target {
            Expr::Name(name) => self.writes.push((name.id.as_str(), Write::Whole(value))),
            Expr::Subscript(item) => {
                if let Expr::Name(owner) = &*item.value {
                    self.writes.push((owner.id.as_str(), Write::Key(value)));
                }
            }
            Expr::Tuple(targets) => {
                if let Expr::Tuple(values) = value
                    && values.len() == targets.len()
                {
                    for (target, value) in targets.iter().zip(values) {
                        self.write(target, value);
                    }
                }
            }
            _ => {}
        }
    }

    fn call(&mut self, call: &'a ExprCall) {
        let Expr::Attribute(method) = &*call.func else {
            return;
        };
        let name = method.attr.as_str();
        let first = call.arguments.args.first();
        if TAKING.contains(&name) && !is_command(call) {
            let named = call.arguments.keywords.first().map(|one| &one.value);
            self.taken.extend(first.or(named));
        }
        let (owner, is_inner) = match &*method.value {
            Expr::Name(owner) => (owner, false),
            Expr::Subscript(item) => match &*item.value {
                Expr::Name(owner) => (owner, true),
                _ => return,
            },
            _ => return,
        };
        let owner = owner.id.as_str();
        if name == "update" && !is_inner {
            let named = call.arguments.keywords.iter();
            let named = named.map(|one| match one.arg {
                Some(_) => (owner, Write::Key(&one.value)),
                None => (owner, Write::Whole(&one.value)),
            });
            self.writes.extend(named);
        }
        let write = match (name, first) {
            ("append", Some(value)) if is_inner => Write::Inner(value),
            ("append", Some(value)) => Write::Item(value),
            ("extend", Some(value)) if is_inner => Write::Key(value),
            ("extend" | "update", Some(value)) if !is_inner => Write::Whole(value),
            ("setdefault", _) if !is_inner => match call.arguments.args.get(1) {
                Some(value) => Write::Key(value),
                None => return,
            },
            _ => return,
        };
        self.writes.push((owner, write));
    }

    /// Whether a variable gets more than one plain value: itself, under another name or in a loop
    /// over it.
    fn is_changed(&self, name: &str) -> bool {
        let of = |name: &str| {
            let own = self.writes.iter().filter(|(owner, _)| *owner == name);
            own.map(|(_, write)| write).collect::<Vec<_>>()
        };
        let mut loops = self.loops.iter().filter(|(_, over)| is_name(over, name));
        let is_plain = matches!(of(name)[..], [Write::Whole(value)] if is_plain(value));
        let mut others = self.writes.iter();
        !is_plain
            || loops.any(|(target, _)| !of(target).is_empty())
            || others.any(|(_, write)| matches!(write, Write::Whole(value) if may_be(value, name)))
    }

    fn whole(&self, name: &str) -> impl Iterator<Item = &'a Expr> {
        let own = self.writes.iter().filter(move |(owner, _)| *owner == name);
        own.filter_map(|(_, write)| match write {
            Write::Whole(value) => Some(*value),
            _ => None,
        })
    }

    /// Whether the variable is a dict or a list that ever gets one.
    fn holds_dicts(&self, name: &str) -> bool {
        let is_dict = |value: &Expr| match value {
            Expr::Name(name) => self
                .whole(name.id.as_str())
                .any(|value| shape(value) == Some("dict")),
            _ => shape(value) == Some("dict"),
        };
        let own = self.writes.iter().filter(|(owner, _)| *owner == name);
        own.into_iter().any(|(_, write)| match write {
            Write::Whole(value) => is_dict(value) || items(value).into_iter().any(is_dict),
            Write::Item(value) => is_dict(value),
            Write::Key(_) | Write::Inner(_) => false,
        })
    }

    /// Whether a list ever gets a command.
    fn holds_commands(&self, name: &str) -> bool {
        let own = self.writes.iter().filter(|(owner, _)| *owner == name);
        own.into_iter().any(|(_, write)| match write {
            Write::Whole(value) => items(value).into_iter().any(is_command_like),
            Write::Item(value) => is_command_like(value),
            Write::Key(_) | Write::Inner(_) => false,
        })
    }
}

impl<'a> Visitor<'a> for Uses<'a> {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        match statement {
            Stmt::FunctionDef(_) | Stmt::ClassDef(_) => return,
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    self.write(target, &assign.value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.write(&assign.target, value);
                }
            }
            Stmt::AugAssign(assign) => self.write(&assign.target, &assign.value),
            Stmt::For(each) => {
                if let Expr::Name(target) = &*each.target {
                    self.loops.push((target.id.as_str(), &each.iter));
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, statement);
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        if let Expr::Call(call) = expression {
            self.call(call);
        }
        visitor::walk_expr(self, expression);
    }
}

#[derive(Default)]
struct Found<'a> {
    known: HashSet<(&'a str, Role)>,
    /// The variables that become a part of another value.
    joined: HashSet<&'a str>,
    waiting: Vec<(&'a str, Role)>,
}

impl<'a> Found<'a> {
    fn meet(&mut self, name: &'a str, role: Role) {
        if self.known.insert((name, role)) {
            self.waiting.push((name, role));
        }
    }

    fn follow(&mut self, write: &Write<'a>, role: Role) {
        match (write, role) {
            (Write::Whole(value), _) | (Write::Item(value), Role::Values) => self.add(value, role),
            (Write::Item(value), Role::Field) | (Write::Inner(value), Role::Values) => {
                self.add(value, Role::Command);
            }
            (Write::Key(value), Role::Values) => self.add(value, Role::Field),
            _ => {}
        }
    }

    /// Goes over the parts of an expression with a role.
    fn add(&mut self, value: &'a Expr, role: Role) {
        match (value, role) {
            (Expr::Name(name), Role::Values | Role::Field) => {
                self.joined.insert(name.id.as_str());
                self.meet(name.id.as_str(), role);
            }
            (Expr::If(one), _) => {
                self.add(&one.body, role);
                self.add(&one.orelse, role);
            }
            (Expr::BoolOp(one), _) => {
                for value in &one.values {
                    self.add(value, role);
                }
            }
            (Expr::BinOp(one), Role::Values | Role::Field) => {
                self.add(&one.left, role);
                self.add(&one.right, role);
            }
            (Expr::Starred(one), Role::Command) => self.add(&one.value, Role::Field),
            (Expr::Starred(one), _) => self.add(&one.value, role),
            (Expr::List(list), Role::Values) => self.add_all(&list.elts, role),
            (Expr::List(list), Role::Field) => self.add_all(&list.elts, Role::Command),
            (Expr::ListComp(made), Role::Values) => self.add(&made.elt, role),
            (Expr::ListComp(made), Role::Field) => self.add(&made.elt, Role::Command),
            (Expr::Dict(dict), Role::Values) => {
                for item in &dict.items {
                    let is_base = item.key.is_none();
                    self.add(&item.value, if is_base { role } else { Role::Field });
                }
            }
            (Expr::Call(call), Role::Values) if is_dict_call(call) => {
                self.add_all(&call.arguments.args, role);
                for one in &call.arguments.keywords {
                    let is_base = one.arg.is_none();
                    self.add(&one.value, if is_base { role } else { Role::Field });
                }
            }
            (Expr::Call(call), Role::Values) => {
                if let Some(owner) = copied(call) {
                    self.add(owner, role);
                }
            }
            (Expr::Tuple(command), Role::Command) => {
                if let [kind, _, values] = &command.elts[..]
                    && !takes_ids(kind)
                {
                    self.add(values, Role::Values);
                }
            }
            (Expr::Call(call), Role::Command) if is_command(call) => {
                if let Some(values) = call.arguments.args.last()
                    && !takes_ids(&call.func)
                {
                    self.add(values, Role::Values);
                }
            }
            _ => {}
        }
    }

    fn add_all(&mut self, items: &'a [Expr], role: Role) {
        for item in items {
            self.add(item, role);
        }
    }
}

fn is_name(value: &Expr, name: &str) -> bool {
    matches!(value, Expr::Name(one) if one.id.as_str() == name)
}

/// Whether a value may be what the variable holds, or a copy of it.
fn may_be(value: &Expr, name: &str) -> bool {
    match value {
        Expr::If(one) => may_be(&one.body, name) || may_be(&one.orelse, name),
        Expr::BoolOp(one) => one.values.iter().any(|value| may_be(value, name)),
        Expr::BinOp(one) => may_be(&one.left, name) || may_be(&one.right, name),
        Expr::Call(call) => copied(call).is_some_and(|value| may_be(value, name)),
        _ => is_name(value, name),
    }
}

/// Whether the call is `Command.create(…)` or another command.
fn is_command(call: &ExprCall) -> bool {
    let Expr::Attribute(method) = &*call.func else {
        return false;
    };
    match &*method.value {
        Expr::Name(owner) => owner.id.as_str() == "Command",
        Expr::Attribute(owner) => owner.attr.as_str() == "Command",
        _ => false,
    }
}

/// Whether the first part of a command or its method tells that it is not about values:
/// `(6, 0, ids)`, `(Command.SET, 0, ids)`, `Command.set(ids)`.
fn takes_ids(kind: &Expr) -> bool {
    match kind {
        Expr::NumberLiteral(number) => {
            !matches!(number.value.as_int().and_then(ast::Int::as_u8), Some(0 | 1))
        }
        Expr::Attribute(kind) => {
            let name = kind.attr.to_ascii_lowercase();
            !matches!(name.as_str(), "create" | "update")
        }
        _ => false,
    }
}

fn is_command_like(value: &Expr) -> bool {
    match value {
        Expr::Tuple(command) => command.len() == 3,
        Expr::Call(call) => is_command(call),
        _ => false,
    }
}

/// The items that a list is written with.
fn items(value: &Expr) -> Vec<&Expr> {
    match value {
        Expr::List(list) => list.iter().collect(),
        Expr::ListComp(made) => vec![&made.elt],
        Expr::BinOp(one) => [items(&one.left), items(&one.right)].concat(),
        Expr::If(one) => [items(&one.body), items(&one.orelse)].concat(),
        _ => Vec::new(),
    }
}

pub(crate) fn is_dict_call(call: &ExprCall) -> bool {
    is_name(&call.func, "dict")
}

/// The dict or the list behind `values.copy()`.
pub(crate) fn copied(call: &ExprCall) -> Option<&Expr> {
    match &*call.func {
        Expr::Attribute(method) if method.attr.as_str() == "copy" && call.arguments.is_empty() => {
            Some(&method.value)
        }
        _ => None,
    }
}

/// Whether mypy finds the type of a value for a record itself: one dict, or a list of alike ones.
fn is_plain(value: &Expr) -> bool {
    match value {
        Expr::Dict(dict) => {
            let mut items = dict.items.iter();
            !dict.is_empty() && items.all(|one| one.key.is_some() && is_filled(&one.value))
        }
        Expr::Call(call) => {
            let Arguments { args, keywords, .. } = &call.arguments;
            let mut named = keywords.iter();
            is_dict_call(call)
                && args.is_empty()
                && !keywords.is_empty()
                && named.all(|one| one.arg.is_some() && is_filled(&one.value))
        }
        Expr::List(list) => matches!(&list.elts[..], [one] if is_plain(one)),
        Expr::ListComp(made) => is_plain(&made.elt),
        _ => false,
    }
}

/// Whether there is no `[]` or `{}` in a value: mypy cannot tell what they are for.
fn is_filled(value: &Expr) -> bool {
    match value {
        Expr::Dict(dict) => !dict.is_empty() && dict.items.iter().all(|one| is_filled(&one.value)),
        Expr::List(list) => !list.is_empty() && list.iter().all(is_filled),
        Expr::Tuple(tuple) => tuple.iter().all(is_filled),
        Expr::ListComp(made) => is_filled(&made.elt),
        Expr::If(one) => is_filled(&one.body) && is_filled(&one.orelse),
        Expr::BoolOp(one) => one.values.iter().all(is_filled),
        _ => true,
    }
}

/// Whether a value is a dict with all its keys: `{"name": 1}`, `dict(name=1)`.
pub(crate) fn is_written(value: &Expr) -> bool {
    match value {
        Expr::Dict(_) => true,
        Expr::Call(call) => is_dict_call(call) && call.arguments.args.is_empty(),
        Expr::If(one) => is_written(&one.body) && is_written(&one.orelse),
        _ => false,
    }
}

/// The type of a value written for a record: `dict` for a dict, `rows` for a list of them.
pub(crate) fn shape(value: &Expr) -> Option<&'static str> {
    match value {
        Expr::Dict(_) => Some("dict"),
        Expr::Call(call) if is_dict_call(call) => Some("dict"),
        Expr::List(_) | Expr::ListComp(_) => Some("rows"),
        Expr::If(one) => same(&one.body, &one.orelse),
        Expr::BinOp(one) if matches!(one.op, Operator::Add | Operator::BitOr) => {
            same(&one.left, &one.right)
        }
        Expr::BoolOp(one) if one.op == BoolOp::Or => match &one.values[..] {
            [first, second] => same(first, second),
            _ => None,
        },
        _ => None,
    }
}

fn same(first: &Expr, second: &Expr) -> Option<&'static str> {
    shape(first).filter(|kind| shape(second) == Some(*kind))
}

#[cfg(test)]
mod tests {
    use super::passed;
    use ruff_python_parser::parse_module;

    fn found(body: &str) -> (Vec<String>, Vec<String>) {
        let text = format!("def f(self):\n    {}\n", body.replace('\n', "\n    "));
        let module = parse_module(&text).unwrap();
        let function = module.syntax().body[0].as_function_def_stmt().unwrap();
        let found = passed(function);
        let sorted = |names: std::collections::HashSet<&str>| {
            let mut names: Vec<_> = names.into_iter().map(str::to_owned).collect();
            names.sort();
            names
        };
        (sorted(found.values), sorted(found.commands))
    }

    #[test]
    fn dicts_are_followed_to_records() {
        let text = "a = {'x': 1}\nb = dict(a)\nrows = [b]\nother = {'x': 1}\nself.create(rows)";
        assert_eq!(found(text).0, ["a", "b", "rows"]);
        let text = "rows = [{}]\nfor one in rows:\n    self.write(one)";
        assert_eq!(found(text).0, ["rows"]);
        let text = "names = ['a']\nfor one in names:\n    file.write(one)";
        assert_eq!(found(text).0, [""; 0]);
        assert_eq!(found("a = {}\nself.update(a)").0, [""; 0]);
        for one in ["a = {'x': 1}", "a = dict(x=1)", "a = [{'x': b} for b in c]"] {
            assert_eq!(found(&format!("{one}\nself.create(a)")).0, [""; 0]);
            assert_eq!(found(&format!("{one}\na += b\nself.create(a)")).0, ["a"]);
        }
        assert_eq!(found("a = {'x': []}\nself.create(a)").0, ["a"]);
    }

    #[test]
    fn dicts_are_followed_through_commands() {
        let text = "
line = {'x': 1}
lines = []
lines.append((0, 0, line))
numbers = [1, 2]
self.create({'line_ids': lines, 'numbers': numbers})";
        let names = |all: &[&str]| all.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(found(text), (names(&["line"]), names(&["lines"])));
        let text = "
line = {'x': 1}
a = {}
a['line_ids'].append(Command.create(line))
self.create(a)";
        assert_eq!(found(text).0, ["a", "line"]);
        let text = "a = {'x': 1}\nb = a\nb['y'] = 's'\nself.create(a)";
        assert_eq!(found(text).0, ["a"]);
        let text = "lines = [(0, 0, {'x': 1})]\na = {}\na.update(line_ids=lines)\nself.create(a)";
        assert_eq!(found(text), (names(&["a"]), names(&["lines"])));
        let text = "ids = []\nself.write({'a': [(6, 0, ids), Command.set(ids)]})";
        assert_eq!(found(text).0, [""; 0]);
    }
}
