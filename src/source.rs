// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What the text of one file tells and mypy does not pass on.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{CmpOp, Expr, Stmt};
use ruff_python_parser::parse_module;

/// An attribute in a file: the line, the column in bytes and the name.
pub(crate) type Spot = (usize, usize, String);

/// Facts about a file.
#[derive(Default)]
pub(crate) struct Source {
    /// The texts on the left of `in` and `not in` and the texts passed to calls that look
    /// something up: `"sale.order" in self.env`, `hasattr(record, "x")`. The file expects that
    /// such things may be absent.
    pub(crate) asked: HashSet<String>,
    /// The texts that attributes are set to or compared with: `order.state = "draft"`,
    /// `order.state in ("draft", "sent")`.
    pub(crate) keys: HashMap<Spot, Vec<String>>,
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

const QUESTIONS: [&str; 5] = ["hasattr", "getattr", "get", "_get", "ensure_installed"];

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
        let offset = attribute.range.start().to_usize();
        let line = self.ends.partition_point(|end| *end < offset);
        let start = line
            .checked_sub(1)
            .and_then(|before| self.ends.get(before))
            .map_or(0, |end| end + 1);
        let spot = (line + 1, offset - start, attribute.attr.to_string());
        self.found.keys.entry(spot).or_default().extend(texts);
    }
}

impl<'a> Visitor<'a> for Reader {
    fn visit_stmt(&mut self, statement: &'a Stmt) {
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
            Expr::Compare(compare) => {
                let sides = compare.operands.iter().zip(compare.operands.iter().skip(1));
                for (operator, (left, right)) in compare.ops.iter().zip(sides) {
                    match operator {
                        CmpOp::In | CmpOp::NotIn => {
                            self.ask(left);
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
            Expr::Call(call) => {
                let name = match &*call.func {
                    Expr::Name(name) => name.id.as_str(),
                    Expr::Attribute(attribute) => attribute.attr.as_str(),
                    _ => "",
                };
                if QUESTIONS.contains(&name) {
                    call.arguments.args.iter().for_each(|item| self.ask(item));
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expression);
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
";

    #[test]
    fn questions_are_found_and_uses_are_not() {
        let asked = Source::new(TEXT).asked;
        assert!(
            ["sale.order", "x_flag", "sale"]
                .iter()
                .all(|name| asked.contains(*name))
        );
        assert!(!asked.contains("stock.move"));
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
