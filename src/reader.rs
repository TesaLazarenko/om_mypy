// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Reads the values of a file: which name stands for which variable, and what the variables get.

use std::collections::{HashMap, HashSet};
use std::mem;

use om_struct::Value;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    self as ast, BoolOp, Comprehension, ExceptHandler, Expr, ExprCall, Operator, Parameters,
    Pattern, Stmt, UnaryOp,
};
use ruff_python_parser::parse_module;
use ruff_text_size::{Ranged, TextRange};

use crate::lines::Lines;
use crate::orm;
use crate::passed::{copied, is_dict_call};
use crate::written::{
    At, Block, End, Id, Joint, Kind, Name, Node, Settled, Start, Variable, Written,
};

/// Methods that take something out of a list or a dict.
const REMOVING: [&str; 4] = ["clear", "pop", "popitem", "remove"];

/// Reads the values of a file; `closed` are the places of variables with dicts that only their
/// functions change, and the places from which on other code may do it.
pub(crate) fn read(text: &str, closed: &HashMap<Start, Start>) -> Written {
    let mut reader = Reader {
        lines: Lines::new(text),
        closed,
        written: Written::default(),
        scopes: Vec::new(),
        known: HashMap::new(),
        block: 0,
        next: Block::default(),
        settled: HashMap::new(),
    };
    reader.written.blocks.push(Block::default());
    if let Ok(module) = parse_module(text) {
        let body = &module.syntax().body;
        reader.enter(Scoped::Function, |bound| bound.visit_body(body));
        reader.visit_body(body);
    }
    reader.written
}

struct Reader<'t> {
    lines: Lines<'t>,
    closed: &'t HashMap<Start, Start>,
    written: Written,
    scopes: Vec<Scope>,
    /// The expressions that are read already.
    known: HashMap<TextRange, Id>,
    /// The block that is being read.
    block: usize,
    /// What the statement around tells about its blocks.
    next: Block,
    /// The variables that surely get a value in each block.
    settled: HashMap<usize, HashSet<Name>>,
}

/// What has names of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scoped {
    Class,
    Comprehension,
    Function,
}

struct Scope {
    kind: Scoped,
    names: HashMap<String, Name>,
}

impl Reader<'_> {
    /// Opens a scope with the names that `bind` finds.
    fn enter(&mut self, kind: Scoped, bind: impl FnOnce(&mut Bound)) {
        let mut bound = Bound::default();
        bind(&mut bound);
        let mut names = HashMap::new();
        for (name, imported) in bound.names {
            if bound.outer.contains(&name) {
                continue;
            }
            names.insert(name, self.written.variables.len());
            self.written.variables.push(Variable {
                imported,
                ..Variable::default()
            });
        }
        self.scopes.push(Scope { kind, names });
    }

    /// The variable behind a name. Functions do not see the names of the class around them.
    fn find(&self, name: &str) -> Option<Name> {
        let mut is_inside = false;
        for scope in self.scopes.iter().rev() {
            if scope.kind == Scoped::Class && is_inside {
                continue;
            }
            if let Some(found) = scope.names.get(name) {
                return Some(*found);
            }
            is_inside |= scope.kind == Scoped::Function;
        }
        None
    }

    fn name_of(&self, expression: &Expr) -> Option<Name> {
        self.find(expression.as_name_expr()?.id.as_str())
    }

    fn variable(&mut self, expression: &Expr) -> Option<&mut Variable> {
        let name = self.name_of(expression)?;
        self.written.variables.get_mut(name)
    }

    /// Adds a value that has no place of its own.
    fn add(&mut self, at: &Expr, kind: Kind) -> Id {
        let span = self.lines.span(at);
        let block = self.block;
        self.written.nodes.push(Node { span, block, kind });
        self.written.nodes.len() - 1
    }

    fn all(&mut self, items: &[Expr]) -> Vec<Id> {
        items.iter().map(|item| self.value(item)).collect()
    }

    fn value(&mut self, expression: &Expr) -> Id {
        if let Some(known) = self.known.get(&expression.range()) {
            return *known;
        }
        let kind = self.kind(expression);
        let id = self.add(expression, kind);
        self.known.insert(expression.range(), id);
        let places = &mut self.written.places;
        let place = places.entry(self.lines.span(expression));
        place.and_modify(|other| *other = None).or_insert(Some(id));
        id
    }

    fn kind(&mut self, expression: &Expr) -> Kind {
        if let Some(value) = literal(expression) {
            return Kind::Literal(value);
        }
        match expression {
            Expr::Name(name) => Kind::Name(self.find(name.id.as_str())),
            Expr::List(list) => Kind::List(self.all(&list.elts)),
            Expr::Tuple(tuple) => Kind::Tuple(self.all(&tuple.elts)),
            Expr::Dict(dict) => {
                let items = dict.items.iter().map(|item| {
                    let key = item.key.as_ref().map(|key| self.value(key));
                    (key, self.value(&item.value))
                });
                Kind::Dict(items.collect())
            }
            Expr::ListComp(made) => {
                self.enter_loops(&made.generators);
                let item = self.value(&made.elt);
                self.scopes.pop();
                Kind::Made(item)
            }
            Expr::Starred(starred) => Kind::Star(self.value(&starred.value)),
            Expr::UnaryOp(unary) => Kind::Unary(self.value(&unary.operand)),
            Expr::If(condition) => {
                let ends = [&*condition.body, &*condition.orelse];
                Kind::Joined(Joint::Either, ends.map(|end| self.value(end)).to_vec())
            }
            Expr::BoolOp(joined) if joined.op == BoolOp::Or => {
                Kind::Joined(Joint::Either, self.all(&joined.values))
            }
            Expr::BoolOp(joined) => match joined.values.last() {
                Some(last) => Kind::Last(self.value(last)),
                None => Kind::Unclear,
            },
            Expr::BinOp(joined) => {
                let joint = match joined.op {
                    Operator::Add => Joint::Add,
                    Operator::BitOr | Operator::BitAnd => Joint::Bits,
                    _ => return Kind::Unclear,
                };
                let sides = [&*joined.left, &*joined.right];
                Kind::Joined(joint, sides.map(|side| self.value(side)).to_vec())
            }
            Expr::Attribute(part) => {
                Kind::Attribute(part.attr.to_string(), self.value(&part.value))
            }
            Expr::Call(call) => self.call_kind(call),
            _ => Kind::Unclear,
        }
    }

    /// `dict(base, name=1)` as `{**base, "name": 1}`.
    fn dict_kind(&mut self, call: &ExprCall) -> Kind {
        let bases = call.arguments.args.iter();
        let mut items: Vec<_> = bases.map(|base| (None, self.value(base))).collect();
        for one in &call.arguments.keywords {
            let key = one.arg.as_ref().map(|name| {
                let key = Kind::Literal(Value::Str(name.as_str().into()));
                self.add(&one.value, key)
            });
            items.push((key, self.value(&one.value)));
        }
        Kind::Dict(items)
    }

    fn call_kind(&mut self, call: &ExprCall) -> Kind {
        if is_dict_call(call) && self.find("dict").is_none() {
            return self.dict_kind(call);
        }
        if let Some(owner) = copied(call) {
            // `+` makes a new list too.
            return Kind::Joined(Joint::Add, vec![self.value(owner)]);
        }
        let (name, is_command) = match &*call.func {
            Expr::Name(_) => (self.real_name(&call.func), false),
            Expr::Attribute(method) => {
                let owner = self.real_name(&method.value);
                (method.attr.to_string(), owner == "Command")
            }
            _ => return Kind::Unclear,
        };
        let named = call.arguments.keywords.iter().map(|one| &one.value);
        let given: Vec<_> = call.arguments.args.iter().chain(named).collect();
        let given = given.into_iter().map(|one| self.value(one)).collect();
        Kind::Call(name, is_command, given)
    }

    /// The last name of the expression as its module has it: imports may give it another one.
    fn real_name(&mut self, expression: &Expr) -> String {
        match expression {
            Expr::Name(name) => {
                let known = self.variable(expression);
                let imported = known.and_then(|one| one.imported.clone());
                imported.unwrap_or_else(|| name.id.to_string())
            }
            Expr::Attribute(part) => part.attr.to_string(),
            _ => String::new(),
        }
    }

    fn enter_loops(&mut self, loops: &[Comprehension]) {
        self.enter(Scoped::Comprehension, |bound| {
            for one in loops {
                bound.is_open = true;
                bound.visit_expr(&one.target);
            }
        });
    }

    fn enter_function(&mut self, parameters: Option<&Parameters>, body: &[Stmt]) {
        let names = parameters.into_iter().flat_map(Parameters::iter);
        let names: Vec<_> = names.map(|one| one.name().to_string()).collect();
        self.enter(Scoped::Function, |bound| {
            let given = names.iter().map(|name| (name.clone(), None));
            bound.names.extend(given);
            bound.visit_body(body);
        });
        let known = self.scopes.last().map(|scope| &scope.names);
        for name in names {
            if let Some(name) = known.and_then(|known| known.get(&name))
                && let Some(variable) = self.written.variables.get_mut(*name)
            {
                variable.is_given = true;
            }
        }
    }

    /// Remembers what a statement gives to variables.
    fn take(&mut self, statement: &Stmt) {
        // A value that is written on several lines may still need the old one of the variable.
        let place = match statement {
            Stmt::For(_) | Stmt::With(_) => statement.start(),
            _ => statement.end(),
        };
        let line = At {
            line: self.lines.line(place),
            block: self.block,
        };
        match statement {
            Stmt::Assign(assign) => {
                let value = self.value(&assign.value);
                for target in &assign.targets {
                    self.assign(line, target, value);
                }
            }
            Stmt::AnnAssign(assign) => {
                let value = match &assign.value {
                    Some(value) => self.value(value),
                    None => self.add(&assign.target, Kind::Unclear),
                };
                self.assign(line, &assign.target, value);
            }
            Stmt::AugAssign(assign) => {
                self.write_key(&assign.target);
                let value = self.value(&assign.value);
                self.add_inner(line, &assign.target, value);
                if let Some(variable) = self.variable(&assign.target) {
                    variable.added.push((line, value));
                }
            }
            Stmt::Delete(delete) => {
                if let [Expr::Subscript(item)] = &delete.targets[..] {
                    self.remove(&item.value, text_of(&item.slice));
                }
            }
            Stmt::Expr(expression) => {
                if let Expr::Call(call) = &*expression.value {
                    self.change(line, call);
                }
            }
            Stmt::For(each) => self.go_over(line, &each.target, &each.iter),
            Stmt::With(with) => {
                let targets = with.items.iter();
                for target in targets.filter_map(|item| item.optional_vars.as_deref()) {
                    self.forget(target);
                }
            }
            _ => {}
        }
    }

    fn assign(&mut self, line: At, target: &Expr, value: Id) {
        self.write_key(target);
        match target {
            Expr::Tuple(_) | Expr::List(_) => self.forget(target),
            Expr::Name(name) => {
                let place = self.lines.place(name.range.start());
                let until = self.closed.get(&place).copied();
                if let Some(variable) = self.variable(target) {
                    variable.assigned.push((line, value));
                    variable.closed.extend(until.map(|until| (place, until)));
                    variable.over = None;
                }
                if let Some(name) = self.name_of(target) {
                    self.settle(name, line.line, line, false);
                }
            }
            Expr::Attribute(part) => {
                let (line, column) = self.lines.place(part.range.start());
                let place = (line, column, part.attr.to_string());
                self.written.set.insert(place, value);
            }
            Expr::Subscript(item) if item.value.is_name_expr() => {
                let key = self.value(&item.slice);
                if let Some(variable) = self.variable(&item.value) {
                    variable.items.push((line, key, value));
                }
            }
            _ => {}
        }
    }

    /// Remembers that a variable surely has a new value after a place.
    fn settle(&mut self, name: Name, since: usize, at: At, leaves_loop: bool) {
        if let Some(variable) = self.written.variables.get_mut(name) {
            variable.settled.push(Settled {
                since,
                at,
                leaves_loop,
            });
        }
        self.settled.entry(at.block).or_default().insert(name);
    }

    /// Finds the variables that every way through a statement sets or never comes to its end;
    /// `first` is the first block in it.
    fn settle_after(&mut self, statement: &Stmt, first: usize) {
        let blocks = self.written.blocks.iter().enumerate().skip(first);
        let inner = blocks.filter(|(_, one)| one.parent == Some(self.block));
        let inner: Vec<_> = inner.map(|(index, one)| (index, one.end)).collect();
        let ways = ways(statement, &inner);
        let of = |block: &usize| self.settled.get(block);
        let is_ended = |way: &[(usize, End)], end: Option<End>| {
            way.iter().any(|(_, one)| match end {
                Some(end) => *one == end,
                None => *one != End::Open,
            })
        };
        let names: HashSet<_> = ways
            .iter()
            .flatten()
            .filter_map(|(block, _)| of(block))
            .flatten()
            .copied()
            .collect();
        let is_set = |name: &Name| {
            ways.iter().all(|way| {
                let mut all = way.iter().filter_map(|(block, _)| of(block));
                is_ended(way, None) || all.any(|names| names.contains(name))
            })
        };
        let names: Vec<_> = names.into_iter().filter(is_set).collect();
        let leaves_loop = ways.iter().any(|way| is_ended(way, Some(End::Loop)));
        let at = At {
            line: self.lines.line(statement.end()),
            block: self.block,
        };
        for name in names {
            self.settle(name, self.lines.line(statement.start()), at, leaves_loop);
        }
    }

    /// Reads `values.update({…})`, `values.setdefault("name", …)` and `domain.append(…)`.
    fn change(&mut self, line: At, call: &ExprCall) {
        let Expr::Attribute(method) = &*call.func else {
            return;
        };
        let owner = &*method.value;
        let given = &call.arguments.args[..];
        let mut items = Vec::new();
        match (method.attr.as_str(), given) {
            ("setdefault", _) => {
                self.write_keys(owner, call);
                if let [key, value] = given {
                    items.push((line, self.value(key), self.value(value)));
                }
            }
            ("update", _) => {
                self.write_keys(owner, call);
                items = self.updated(line, call);
                if let [dict] = given {
                    let dict = self.value(dict);
                    if let Some(variable) = self.variable(owner) {
                        variable.merged.push((line, dict));
                    }
                }
            }
            ("append", [item]) => {
                let items = vec![self.value(item)];
                let value = self.add(item, Kind::List(items));
                self.add_inner(line, owner, value);
                if let Some(variable) = self.variable(owner) {
                    variable.added.push((line, value));
                }
            }
            ("extend", [value]) => {
                let value = self.value(value);
                self.add_inner(line, owner, value);
                if let Some(variable) = self.variable(owner) {
                    variable.added.push((line, value));
                }
            }
            _ => {}
        }
        if let Some(variable) = self.variable(owner) {
            variable.items.extend(items);
        }
    }

    /// Remembers what goes into `values["line_ids"]`.
    fn add_inner(&mut self, at: At, target: &Expr, value: Id) {
        if let Expr::Subscript(item) = target
            && item.value.is_name_expr()
        {
            let key = self.value(&item.slice);
            if let Some(variable) = self.variable(&item.value) {
                variable.inner.push((at, key, value));
            }
        }
    }

    /// The items that the keywords of `update` put into a dict.
    fn updated(&mut self, line: At, call: &ExprCall) -> Vec<(At, Id, Id)> {
        let mut found = Vec::new();
        for keyword in &call.arguments.keywords {
            if let Some(name) = &keyword.arg {
                let key = Kind::Literal(Value::Str(name.as_str().into()));
                let key = self.add(&keyword.value, key);
                found.push((line, key, self.value(&keyword.value)));
            }
        }
        found
    }

    fn write_key(&mut self, target: &Expr) {
        let Expr::Subscript(item) = target else {
            return;
        };
        if let Some(key) = text_of(&item.slice) {
            self.written.keys.insert(key.to_owned());
        } else if let Some(variable) = self.variable(&item.value) {
            variable.is_refilled = true;
        }
    }

    fn write_keys(&mut self, owner: &Expr, call: &ExprCall) {
        let mut is_refilled = false;
        for value in &call.arguments.args {
            let keys: Option<Vec<_>> = match value {
                Expr::StringLiteral(key) => Some(vec![key.value.to_str()]),
                Expr::Dict(dict) => {
                    let keys = dict.items.iter();
                    keys.map(|item| text_of(item.key.as_ref()?)).collect()
                }
                _ => None,
            };
            is_refilled |= keys.is_none();
            let keys = keys.into_iter().flatten().map(str::to_owned);
            self.written.keys.extend(keys);
        }
        for keyword in &call.arguments.keywords {
            match &keyword.arg {
                Some(name) => {
                    self.written.keys.insert(name.to_string());
                }
                None => is_refilled = true,
            }
        }
        if let Some(variable) = self.variable(owner).filter(|_| is_refilled) {
            variable.is_refilled = true;
        }
    }

    fn go_over(&mut self, at: At, target: &Expr, over: &Expr) {
        let is_new = self
            .variable(target)
            .is_some_and(|one| one.assigned.is_empty() && !one.is_given && !one.is_unclear);
        self.forget(target);
        let rows = self.value(over);
        let over = self.name_of(over);
        let Some(name) = self.name_of(target) else {
            return;
        };
        let Some(variable) = self.written.variables.get_mut(name) else {
            return;
        };
        variable.over = is_new.then_some((at, rows));
        variable.is_given = !variable.is_given && over.is_some();
        if let Some(over) = over.and_then(|over| self.written.variables.get_mut(over)) {
            over.loops.push(name);
        }
    }

    fn remove(&mut self, owner: &Expr, key: Option<&str>) {
        if let Some(variable) = self.variable(owner) {
            if let Some(key) = key {
                variable.removed.insert(key.to_owned());
            } else {
                variable.is_unclear = true;
                variable.is_emptied = true;
            }
        }
    }

    /// Only running code knows what the variables hold.
    fn forget(&mut self, target: &Expr) {
        let targets = match target {
            Expr::Tuple(tuple) => &tuple.elts[..],
            Expr::List(list) => &list.elts[..],
            single => std::slice::from_ref(single),
        };
        for target in targets {
            if let Some(variable) = self.variable(target) {
                variable.is_unclear = true;
            }
        }
    }

    /// Reads the arguments of a call that the plugin checks.
    fn read_call(&mut self, call: &ExprCall) {
        let Expr::Attribute(method) = &*call.func else {
            return;
        };
        let name = method.attr.as_str();
        if REMOVING.contains(&name) {
            let key = call.arguments.args.first().and_then(text_of);
            self.remove(&method.value, key.filter(|_| name == "pop"));
        }
        if orm::is_checked(name) {
            for value in &call.arguments.args {
                self.value(value);
            }
            for keyword in &call.arguments.keywords {
                self.value(&keyword.value);
            }
        }
    }
}

impl<'a> Visitor<'a> for Reader<'_> {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        self.take(statement);
        match statement {
            Stmt::FunctionDef(function) => {
                for decorator in &function.decorator_list {
                    self.visit_decorator(decorator);
                }
                self.visit_parameters(&function.parameters);
                self.enter_function(Some(&function.parameters), &function.body);
                self.visit_own(&function.body);
                self.scopes.pop();
            }
            Stmt::ClassDef(class) => {
                self.enter(Scoped::Class, |bound| bound.visit_body(&class.body));
                self.visit_own(&class.body);
                self.scopes.pop();
            }
            _ => {
                let line = self.lines.line(statement.start());
                let is_choice = matches!(statement, Stmt::If(_) | Stmt::Match(_));
                let next = Block {
                    choice: is_choice.then_some(line),
                    is_loop: matches!(statement, Stmt::For(_) | Stmt::While(_)),
                    ..Block::default()
                };
                let outer = mem::replace(&mut self.next, next);
                let first = self.written.blocks.len();
                visitor::walk_stmt(self, statement);
                self.next = outer;
                self.settle_after(statement, first);
            }
        }
    }

    fn visit_body(&mut self, body: &'a [Stmt]) {
        let outer = self.block;
        self.block = self.written.blocks.len();
        self.written.blocks.push(Block {
            parent: Some(outer),
            end: end_of(body),
            choice: self.next.choice,
            is_loop: self.next.is_loop,
        });
        visitor::walk_body(self, body);
        self.block = outer;
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        let loops = match expression {
            Expr::ListComp(made) => &made.generators[..],
            Expr::SetComp(made) => &made.generators[..],
            Expr::DictComp(made) => &made.generators[..],
            Expr::Generator(made) => &made.generators[..],
            Expr::Lambda(function) => {
                self.enter_function(function.parameters.as_deref(), &[]);
                visitor::walk_expr(self, expression);
                self.scopes.pop();
                return;
            }
            _ => {
                self.read(expression);
                visitor::walk_expr(self, expression);
                return;
            }
        };
        self.enter_loops(loops);
        visitor::walk_expr(self, expression);
        self.scopes.pop();
    }
}

impl Reader<'_> {
    /// Reads the body of a function or a class.
    fn visit_own(&mut self, body: &[Stmt]) {
        let outer = mem::take(&mut self.next);
        self.visit_body(body);
        self.next = outer;
    }

    fn read(&mut self, expression: &Expr) {
        match expression {
            Expr::Name(name) => {
                if let Some(found) = self.find(name.id.as_str()) {
                    let place = self.lines.place(name.range.start());
                    self.written.names.insert(place, found);
                }
            }
            Expr::Call(call) => self.read_call(call),
            _ => {}
        }
    }
}

/// How a block ends: only the last statement tells it.
fn end_of(body: &[Stmt]) -> End {
    let joined = |ends: &[End]| {
        if ends.contains(&End::Open) {
            End::Open
        } else if ends.contains(&End::Loop) {
            End::Loop
        } else {
            End::Function
        }
    };
    match body.last() {
        Some(Stmt::Return(_) | Stmt::Raise(_)) => End::Function,
        Some(Stmt::Continue(_) | Stmt::Break(_)) => End::Loop,
        Some(Stmt::With(with)) => end_of(&with.body),
        Some(Stmt::If(one)) if has_else(one) => {
            let others = one.elif_else_clauses.iter().map(|one| end_of(&one.body));
            let ends: Vec<_> = others.chain([end_of(&one.body)]).collect();
            joined(&ends)
        }
        Some(Stmt::Match(one)) if is_exhaustive(one) => {
            let ends: Vec<_> = one.cases.iter().map(|one| end_of(&one.body)).collect();
            joined(&ends)
        }
        Some(Stmt::Try(one)) => {
            let last = end_of(&one.finalbody);
            if last != End::Open {
                return last;
            }
            let body = match end_of(&one.body) {
                End::Open => end_of(&one.orelse),
                end => end,
            };
            let handlers = one.handlers.iter().map(|one| {
                let ExceptHandler::ExceptHandler(one) = one;
                end_of(&one.body)
            });
            let ends: Vec<_> = handlers.chain([body]).collect();
            joined(&ends)
        }
        _ => End::Open,
    }
}

fn has_else(one: &ast::StmtIf) -> bool {
    let last = one.elif_else_clauses.last();
    last.is_some_and(|one| one.test.is_none())
}

fn is_exhaustive(one: &ast::StmtMatch) -> bool {
    let last = one.cases.last();
    last.is_some_and(|one| one.guard.is_none() && one.pattern.is_irrefutable())
}

/// The ways through a statement, each with its blocks; none when it may run no block at all.
fn ways(statement: &Stmt, inner: &[(usize, End)]) -> Vec<Vec<(usize, End)>> {
    let is_any = match statement {
        Stmt::With(_) => true,
        Stmt::If(one) => has_else(one),
        Stmt::Match(one) => is_exhaustive(one),
        Stmt::Try(_) => {
            let [body, handlers @ .., orelse, last] = inner else {
                return Vec::new();
            };
            let handlers = handlers.iter().map(|one| vec![*one, *last]);
            return handlers.chain([vec![*body, *orelse, *last]]).collect();
        }
        _ => false,
    };
    let all = inner.iter().filter(|_| is_any);
    all.map(|one| vec![*one]).collect()
}

/// The names that a block binds.
#[derive(Default)]
struct Bound {
    /// Each with the name that it has in the module of an import.
    names: Vec<(String, Option<String>)>,
    /// Those of `global` and `nonlocal`.
    outer: HashSet<String>,
    /// Whether the targets of a comprehension count.
    is_open: bool,
}

impl Bound {
    fn add(&mut self, name: &str, imported: Option<&str>) {
        if !self.names.iter().any(|(known, _)| known == name) {
            let imported = imported.map(str::to_owned);
            self.names.push((name.to_owned(), imported));
        }
    }
}

impl<'a> Visitor<'a> for Bound {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
        match statement {
            Stmt::FunctionDef(function) => self.add(&function.name, None),
            Stmt::ClassDef(class) => self.add(&class.name, None),
            Stmt::Import(import) => {
                for one in &import.names {
                    let first = one.name.split('.').next().unwrap_or_default();
                    let name = one.asname.as_ref().map_or(first, |name| name.as_str());
                    self.add(name, None);
                }
            }
            Stmt::ImportFrom(import) => {
                for one in &import.names {
                    let name = one.asname.as_ref().unwrap_or(&one.name);
                    self.add(name, Some(&one.name));
                }
            }
            Stmt::Global(ast::StmtGlobal { names, .. })
            | Stmt::Nonlocal(ast::StmtNonlocal { names, .. }) => {
                let names = names.iter().map(ToString::to_string);
                self.outer.extend(names);
            }
            _ => visitor::walk_stmt(self, statement),
        }
    }

    fn visit_expr(&mut self, expression: &'a Expr) {
        match expression {
            Expr::Name(name) if self.is_open || name.ctx.is_store() => self.add(&name.id, None),
            Expr::Lambda(_)
            | Expr::ListComp(_)
            | Expr::SetComp(_)
            | Expr::DictComp(_)
            | Expr::Generator(_) => {}
            _ => visitor::walk_expr(self, expression),
        }
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(one) = handler;
        if let Some(name) = &one.name {
            self.add(name, None);
        }
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        let name = match pattern {
            Pattern::MatchAs(one) => one.name.as_ref(),
            Pattern::MatchStar(one) => one.name.as_ref(),
            Pattern::MatchMapping(one) => one.rest(),
            _ => None,
        };
        if let Some(name) = name {
            self.add(name, None);
        }
        visitor::walk_pattern(self, pattern);
    }
}

fn text_of(expression: &Expr) -> Option<&str> {
    Some(expression.as_string_literal_expr()?.value.to_str())
}

fn literal(expression: &Expr) -> Option<Value> {
    match expression {
        Expr::StringLiteral(text) => Some(Value::Str(text.value.to_str().into())),
        Expr::BooleanLiteral(flag) => Some(Value::Bool(flag.value)),
        Expr::NoneLiteral(_) => Some(Value::None),
        Expr::NumberLiteral(number) => match &number.value {
            ast::Number::Int(number) => Some(Value::Int(number.as_i64()?)),
            _ => None,
        },
        Expr::UnaryOp(unary) if unary.op == UnaryOp::USub => match literal(&unary.operand)? {
            Value::Int(number) => Some(Value::Int(number.checked_neg()?)),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::read;
    use crate::written::{Kind, Written};

    /// The texts among the parts of what a call of `search` gets first.
    fn searched(text: &str) -> Vec<String> {
        let written = read(text, &HashMap::new());
        let line = text
            .lines()
            .position(|line| line.contains("search("))
            .unwrap()
            + 1;
        let column = text.lines().nth(line - 1).unwrap().find("search(").unwrap() + 7;
        let at = |(span, id): (&_, &Option<usize>)| {
            let (first, start, ..): &(usize, usize, usize, usize) = span;
            (*first == line && *start == column).then_some((*id)?)
        };
        let id = written.places.iter().find_map(at).unwrap();
        let parts = written.parts(id, written.moment(id)).into_iter();
        parts.flat_map(|(part, _)| texts(&written, part)).collect()
    }

    fn texts(written: &Written, id: usize) -> Vec<String> {
        match &written.node(id).kind {
            Kind::List(items) => items.iter().flat_map(|one| texts(written, *one)).collect(),
            _ => written.text(id).map(str::to_owned).into_iter().collect(),
        }
    }

    #[test]
    fn a_variable_holds_what_it_got_before_the_line() {
        let text = "
def f(self):
    domain = ['a']
    domain += ['b']
    domain.append('c')
    self.search(domain)
    domain += ['d']
";
        assert_eq!(searched(text), ["a", "b", "c"]);
    }

    #[test]
    fn names_belong_to_their_functions() {
        let text = "
domain = ['module']
class Item:
    domain = ['class']
    def f(self):
        def g():
            domain = ['inner']
        self.search(domain)
";
        assert_eq!(searched(text), ["module"]);
        let text = "
def f(self):
    domain = ['a']
    return [self.search(domain) for domain in self.domains]
";
        assert_eq!(searched(text), [""; 0]);
    }

    #[test]
    fn what_other_code_changes_is_unclear() {
        let text = "
def f(self):
    domain = ['a']
    domain.pop()
    self.search(domain)
";
        assert_eq!(searched(text), [""; 0]);
        let text = "
def f(self, flag):
    domain = ['a']
    if flag:
        domain = ['b']
    self.search(domain)
";
        assert_eq!(searched(text), ["a", "b"]);
    }

    /// The keys that a call of `create` gets, with `?` after those of an unknown dict.
    fn created(body: &str) -> Vec<String> {
        let mut text = "def f(self, given, flag):".to_owned();
        for line in body.trim_start_matches('\n').lines() {
            text.push_str("\n    ");
            text.push_str(line);
        }
        let written = read(&text, &HashMap::new());
        let line = text
            .lines()
            .position(|line| line.contains("create("))
            .unwrap();
        let column = text.lines().nth(line).unwrap().find("create(").unwrap() + 7;
        let mut at = written.places.iter();
        let found = at.find(|(span, _)| span.0 == line + 1 && span.1 == column);
        let id = found.unwrap().1.unwrap();
        let entries = written.entries(id, written.moment(id)).into_iter();
        let sign = |is_own| if is_own { "" } else { "?" };
        let names = entries.map(|one| {
            let name = written.text(one.key).unwrap_or_default();
            format!("{name}{}", sign(one.is_own))
        });
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn branches_give_all_their_keys() {
        let text = "
if flag:
    v = {'a': 1}
    v['b'] = 1
else:
    v = {'c': 1}
v['d'] = 1
self.create(v)";
        assert_eq!(created(text), ["a", "b", "c", "d"]);
        let text = "
v = {'a': 1}
if flag:
    v = {'b': 1}
v = {'c': 1}
self.create(v)";
        assert_eq!(created(text), ["c"]);
        let text = "
v = {'a': 1}
if flag:
    v = {'b': 1}
    v['c'] = 1
    return v
self.create(v)";
        assert_eq!(created(text), ["a"]);
        let text = "
v = {'a': 1}
if flag:
    v['b'] = 1
else:
    self.create(v)";
        assert_eq!(created(text), ["a"]);
    }

    #[test]
    fn every_way_through_a_statement_replaces() {
        for ways in [
            "if flag:\n    v = {'b': 1}\nelse:\n    v = {'c': 1}",
            "if flag:\n    v = {'b': 1}\n    v = {'c': 1}\nelif given:\n    return\nelse:\n    v = {'b': 1}",
            "with given:\n    if flag:\n        v = {'b': 1}\n    else:\n        v = {'c': 1}",
            "try:\n    v = {'b': 1}\nexcept A:\n    raise\nexcept B:\n    v = {'c': 1}",
            "match flag:\n    case 1:\n        v = {'b': 1}\n    case _:\n        v = {'c': 1}",
        ] {
            let text = format!("v = {{'a': 1}}\n{ways}\nself.create(v)");
            assert_eq!(created(&text), ["b", "c"], "{ways}");
        }
        for ways in [
            "if flag:\n    v = {'b': 1}",
            "try:\n    v = {'b': 1}\nexcept A:\n    pass",
            "match flag:\n    case 1:\n        v = {'b': 1}",
            "for one in given:\n    v = {'b': 1}",
        ] {
            let text = format!("v = {{'a': 1}}\n{ways}\nself.create(v)");
            assert_eq!(created(&text), ["a", "b"], "{ways}");
        }
    }

    #[test]
    fn branches_that_leave_do_not_count() {
        for end in [
            "with given:\n        return v",
            "if given:\n        return v\n    else:\n        raise A",
            "try:\n        return v\n    except A:\n        raise",
        ] {
            let text =
                format!("v = {{'a': 1}}\nif flag:\n    v = {{'b': 1}}\n    {end}\nself.create(v)");
            assert_eq!(created(&text), ["a"], "{end}");
        }
        let text = "
for one in given:
    v = {'a': 1}
    if flag:
        v = {'b': 1}
        break
    v = {'c': 1}
self.create(v)";
        assert_eq!(created(text), ["b", "c"]);
    }

    #[test]
    fn a_variable_may_get_the_result() {
        let text = "
v = {'a': 1}
v = self.create(
    v
)";
        let text = text.replace("create(\n    v", "create([\n    v]");
        assert_eq!(created(&text), ["a"]);
    }

    #[test]
    fn copies_and_other_names_are_followed() {
        assert_eq!(
            created("self.create(dict(given, a=1, **{'b': 1}))"),
            ["a", "b"]
        );
        let text = "
base = {'a': 1, 'b': 1}
v = {**base, 'b': 2}
base['c'] = 1
self.create(v.copy())";
        assert_eq!(created(text), ["a", "b"]);
        assert_eq!(
            created("v = {'a': 1, 'b': 1}\nself.create([{**v, 'a': 2}, v])"),
            ["a", "a", "b"]
        );
        assert_eq!(
            created("v = {'a': 1}\nself.create({'a': 2, **v})"),
            ["a", "a"]
        );
        let text = "
v = {'a': 1}
rows = [v]
rows.append(v)
v['b'] = 1
v.update({'c': 1}, d=1)
self.create(rows)";
        assert_eq!(created(text), ["a", "b", "c", "d"]);
        let text = "
v = {'a': 1}
rows = []
rows.append(v)
v = {'b': 1}
v['c'] = 1
self.create(rows)";
        assert_eq!(created(text), ["a"]);
    }

    #[test]
    fn loops_go_over_known_rows() {
        let text = "
rows = [{'a': 1, 'x': 1}]
for v in rows:
    v['b'] = 1
    v.pop('x')
self.create(rows)";
        assert_eq!(created(text), ["a", "b"]);
        let text = "
rows = [{'a': 1}]
for v in rows:
    v['b'] = 1
    self.create(v)";
        assert_eq!(created(text), ["a", "b"]);
        let text = "
for v in given:
    v['b'] = 1
    self.create(v)";
        assert_eq!(created(text), ["b?"]);
        for rows in ["given if flag else [given]", "self.made()", "[*given]"] {
            let text = format!("rows = {rows}\nfor v in rows:\n    v['b'] = 1\nself.create(rows)");
            assert_eq!(created(&text), ["b?"], "{rows}");
        }
        let text = "
rows = [{'a': 1}]
for v in rows:
    v = {'b': 1}
    v['c'] = 1
self.create(rows)";
        assert_eq!(created(text), ["a"]);
        let text = "
rows = [{'a': 1}]
for v in rows:
    v['b'] = 1
rows = [{'c': 1}]
self.create(rows)";
        assert_eq!(created(text), ["c"]);
        let text = "
other = [{'a': 1}]
for v in other:
    v['c'] = 1
rows = [{'a': 1, 'b': 1}]
for v in rows:
    v.pop('b')
self.create(rows)";
        assert_eq!(created(text), ["a"]);
        let text = "
rows = []
for one in given:
    if one:
        rows.append({'a': 1})
        continue
    rows.append({'b': 1})
self.create(rows)";
        assert_eq!(created(text), ["a", "b"]);
    }

    #[test]
    fn what_the_function_gets_stays_unknown() {
        assert_eq!(created("given['a'] = 1\nself.create(given)"), ["a?"]);
        let text = "
if flag:
    given = {'a': 1}
given['b'] = 1
self.create(given)";
        assert_eq!(created(text), ["a", "b?"]);
        let text = "
v = {'a': 1}
v.clear()
self.create(v)";
        assert_eq!(created(text), [""; 0]);
    }

    #[test]
    fn lists_in_a_dict_get_more() {
        let text = "
v = {'lines': []}
v['lines'].append(1)
v['lines'] += [1]
self.create(v)";
        assert_eq!(created(text), ["lines", "lines", "lines"]);
    }

    #[test]
    fn values_kept_under_a_key_are_found() {
        let text = "values = {'a': 1}\nvalues['a'] = 2\nvalues['b'] = 3\n";
        let written = read(text, &HashMap::from([((1, 0), (99, 0))]));
        let kept = written.kept((1, 0), "a");
        assert_eq!(kept.values, [(1, 15, 1, 16), (2, 14, 2, 15)]);
    }
}
