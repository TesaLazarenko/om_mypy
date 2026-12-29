// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Reads the values of a file: which name stands for which variable, and what the variables get.

use std::collections::{HashMap, HashSet};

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
use crate::written::{Id, Joint, Kind, Name, Node, Start, Variable, Written};

/// Methods that take something out of a list or a dict.
const REMOVING: [&str; 4] = ["clear", "pop", "popitem", "remove"];

/// Reads the values of a file; `closed` are the places of variables with dicts that only their
/// functions change.
pub(crate) fn read(text: &str, closed: &HashSet<Start>) -> Written {
    let mut reader = Reader {
        lines: Lines::new(text),
        closed,
        written: Written::default(),
        scopes: Vec::new(),
        known: HashMap::new(),
    };
    if let Ok(module) = parse_module(text) {
        let body = &module.syntax().body;
        reader.enter(Block::Function, |bound| bound.visit_body(body));
        reader.visit_body(body);
    }
    reader.written
}

struct Reader<'t> {
    lines: Lines<'t>,
    closed: &'t HashSet<Start>,
    written: Written,
    scopes: Vec<Scope>,
    /// The expressions that are read already.
    known: HashMap<TextRange, Id>,
}

/// What has names of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Class,
    Comprehension,
    Function,
}

struct Scope {
    block: Block,
    names: HashMap<String, Name>,
}

impl Reader<'_> {
    /// Opens a scope with the names that `bind` finds.
    fn enter(&mut self, block: Block, bind: impl FnOnce(&mut Bound)) {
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
        self.scopes.push(Scope { block, names });
    }

    /// The variable behind a name. Functions do not see the names of the class around them.
    fn find(&self, name: &str) -> Option<Name> {
        let mut is_inside = false;
        for scope in self.scopes.iter().rev() {
            if scope.block == Block::Class && is_inside {
                continue;
            }
            if let Some(found) = scope.names.get(name) {
                return Some(*found);
            }
            is_inside |= scope.block == Block::Function;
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
        self.written.nodes.push(Node { span, kind });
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

    fn call_kind(&mut self, call: &ExprCall) -> Kind {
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
        self.enter(Block::Comprehension, |bound| {
            for one in loops {
                bound.is_open = true;
                bound.visit_expr(&one.target);
            }
        });
    }

    fn enter_function(&mut self, parameters: Option<&Parameters>, body: &[Stmt]) {
        let names = parameters.into_iter().flat_map(Parameters::iter);
        let names: Vec<_> = names.map(|one| one.name().to_string()).collect();
        self.enter(Block::Function, |bound| {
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
        let line = self.lines.line(statement.start());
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
            Stmt::For(each) => self.go_over(&each.target, &each.iter),
            Stmt::With(with) => {
                let targets = with.items.iter();
                for target in targets.filter_map(|item| item.optional_vars.as_deref()) {
                    self.forget(target);
                }
            }
            _ => {}
        }
    }

    fn assign(&mut self, line: usize, target: &Expr, value: Id) {
        self.write_key(target);
        match target {
            Expr::Tuple(_) | Expr::List(_) => self.forget(target),
            Expr::Name(name) => {
                let place = self.lines.place(name.range.start());
                let is_closed = self.closed.contains(&place);
                if let Some(variable) = self.variable(target) {
                    variable.assigned.push((line, value));
                    variable.is_closed = is_closed;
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

    /// Reads `values.update({…})`, `values.setdefault("name", …)` and `domain.append(…)`.
    fn change(&mut self, line: usize, call: &ExprCall) {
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
            }
            ("append", [item]) => {
                let items = vec![self.value(item)];
                let value = self.add(item, Kind::List(items));
                if let Some(variable) = self.variable(owner) {
                    variable.added.push((line, value));
                }
            }
            ("extend", [value]) => {
                let value = self.value(value);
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

    /// The items that a call of `update` puts into a dict.
    fn updated(&mut self, line: usize, call: &ExprCall) -> Vec<(usize, Id, Id)> {
        let mut found = Vec::new();
        for dict in call.arguments.args.iter().filter_map(Expr::as_dict_expr) {
            for item in &dict.items {
                if let Some(key) = &item.key {
                    found.push((line, self.value(key), self.value(&item.value)));
                }
            }
        }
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

    fn go_over(&mut self, target: &Expr, over: &Expr) {
        self.forget(target);
        let over = self.name_of(over);
        let Some(name) = self.name_of(target) else {
            return;
        };
        let Some(variable) = self.written.variables.get_mut(name) else {
            return;
        };
        if variable.is_given {
            variable.is_given = false;
        } else if let Some(over) = over {
            variable.is_given = true;
            if let Some(over) = self.written.variables.get_mut(over) {
                over.loops.push(name);
            }
        }
    }

    fn remove(&mut self, owner: &Expr, key: Option<&str>) {
        if let Some(variable) = self.variable(owner) {
            match key {
                Some(key) => {
                    variable.removed.insert(key.to_owned());
                }
                None => variable.is_unclear = true,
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
                self.visit_body(&function.body);
                self.scopes.pop();
            }
            Stmt::ClassDef(class) => {
                self.enter(Block::Class, |bound| bound.visit_body(&class.body));
                self.visit_body(&class.body);
                self.scopes.pop();
            }
            _ => visitor::walk_stmt(self, statement),
        }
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
    use std::collections::HashSet;

    use super::read;
    use crate::written::{Kind, Written};

    /// The texts among the parts of what a call of `search` gets first.
    fn searched(text: &str) -> Vec<String> {
        let written = read(text, &HashSet::new());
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
        let parts = written.parts(id, line).into_iter();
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
        assert_eq!(searched(text), [""; 0]);
    }

    #[test]
    fn values_kept_under_a_key_are_found() {
        let text = "values = {'a': 1}\nvalues['a'] = 2\nvalues['b'] = 3\n";
        let written = read(text, &HashSet::from([(1, 0)]));
        assert_eq!(written.kept((1, 0), "a"), [(1, 15, 1, 16), (2, 14, 2, 15)]);
    }
}
