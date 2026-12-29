// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! XML ids that code gives to records.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, InterpolatedStringElement, Operator};
use ruff_python_parser::parse_module;

use crate::core::{in_parallel, sources_of};
use crate::data::csv_ids;
use crate::source::REFERENCES;

/// What a file has when it creates records with XML ids.
const MAKERS: [&str; 5] = [
    "ir.model.data",
    "\"xml_id\"",
    "'xml_id'",
    "_update_xmlids",
    "_load_records",
];

/// A text that code puts together: its known pieces, and nothing for what running code adds.
type Pattern = Vec<Option<String>>;

/// The files with which a module may create records, read once for all questions.
pub(crate) struct Makers {
    files: Vec<File>,
}

struct File {
    text: String,
    is_xml: bool,
    /// The records of a table: its other cells only refer to some.
    rows: Option<HashSet<String>>,
    /// Every name in it may be one of a record.
    is_maker: bool,
    patterns: HashSet<Pattern>,
}

impl Makers {
    pub(crate) fn read(directory: &Path) -> Self {
        let files = sources_of(directory, &["py", "xml", "csv", "sql"]);
        Self {
            files: in_parallel(&files, |file| File::read(file)),
        }
    }

    /// Whether the files may create the record: they have its name or put it together. Odoo does
    /// not know the owner when `is_strange`.
    pub(crate) fn make(&self, id: &str, is_strange: bool) -> bool {
        id.split_once('.').is_some_and(|(owner, name)| {
            let mut files = self.files.iter();
            files.any(|file| {
                file.makes(id, name, is_strange)
                    || (is_strange && !file.is_xml && creates_module(&file.text, owner))
            })
        })
    }
}

impl File {
    fn read(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap_or_default();
        let is_code = path.extension().is_some_and(|end| end == "py");
        let is_table = path.extension().is_some_and(|end| end == "csv");
        let has_maker = MAKERS.iter().any(|maker| text.contains(maker));
        Self {
            is_xml: path.extension().is_some_and(|end| end == "xml"),
            rows: is_table.then(|| csv_ids(&text).into_iter().collect()),
            is_maker: has_maker || !is_code,
            patterns: if is_code && has_maker {
                patterns(&text)
            } else {
                HashSet::new()
            },
            text,
        }
    }

    fn makes(&self, id: &str, name: &str, is_strange: bool) -> bool {
        if self.is_xml {
            return declares(&self.text, name);
        }
        if let Some(rows) = &self.rows {
            return rows.contains(name) || rows.contains(id);
        }
        let mut patterns = self.patterns.iter();
        is_named(&self.text, name, self.is_maker || is_strange)
            || patterns.any(|one| fits(one, id) || fits(one, name))
    }
}

/// Whether a text has the name as a whole; after a dot it counts only when the file `makes`
/// records: `"xml_id": "sale.order_1"` does, and `env.ref("sale.order_1")` does not.
fn is_named(text: &str, name: &str, makes: bool) -> bool {
    let is_part = |part: char| part.is_alphanumeric() || part == '_';
    text.match_indices(name).any(|(at, _)| {
        let (before, rest) = text.split_at(at);
        let rest = rest.get(name.len()..).unwrap_or_default();
        let line = before.rsplit('\n').next().unwrap_or_default();
        !line.trim_start().starts_with('#')
            && !rest.starts_with(is_part)
            && (before.is_empty()
                || before.ends_with(['"', '\'', '\n'])
                || (before.ends_with('.') && makes && !is_used(before)))
    })
}

/// Whether the text that begins last is what a call such as `env.ref("…")` or `groups="…"` gets.
fn is_used(before: &str) -> bool {
    let is_quote = |one: char| one == '"' || one == '\'';
    let call = before.trim_end_matches(|one| !is_quote(one));
    let call = call.trim_end_matches(is_quote).trim_end();
    if let Some(name) = call.strip_suffix('=') {
        return name.trim_end().ends_with("groups");
    }
    let name = call.strip_suffix('(').unwrap_or_default();
    REFERENCES.iter().any(|one| name.ends_with(one))
}

/// Whether an XML file has a record with the name.
fn declares(text: &str, name: &str) -> bool {
    // `<record id="…"` and `eval="[{'xml_id': '…'}]"` for `_update_xmlids`.
    let is_place = |before: &str| {
        let before = before.trim_end();
        let key = before.trim_end_matches(':').trim_end_matches(['"', '\'']);
        before.ends_with(" id=") || (before.ends_with(':') && key.ends_with("xml_id"))
    };
    text.match_indices(name).any(|(at, _)| {
        let (before, rest) = text.split_at(at);
        let quote = rest.get(name.len()..).and_then(|rest| rest.chars().next());
        let start = before.trim_end_matches(|one: char| one != '"' && one != '\'');
        let owner = before.get(start.len()..).unwrap_or_default();
        matches!(quote, Some('"' | '\''))
            && (owner.is_empty() || owner.ends_with('.'))
            && is_place(start.trim_end_matches(['"', '\'']))
    })
}

/// Whether a test writes a module of its own: `("foo/__manifest__.py", …)`.
fn creates_module(text: &str, module: &str) -> bool {
    text.contains(&format!("{module}/__manifest__.py"))
}

fn fits(pattern: &Pattern, text: &str) -> bool {
    // `f"{module}.{name}"` and `f"account.{company}_{name}"` suit everything.
    let known = pattern.iter().flatten().map(|piece| {
        let name = piece
            .split_once('.')
            .map_or(piece.as_str(), |(_, name)| name);
        name.len()
    });
    if known.sum::<usize>() < 4 {
        return false;
    }
    let mut pieces = pattern.iter();
    let mut rest = text;
    if let Some(Some(start)) = pattern.first() {
        pieces.next();
        let Some(after) = rest.strip_prefix(start.as_str()) else {
            return false;
        };
        rest = after;
    }
    if let Some(Some(end)) = pieces.clone().next_back() {
        pieces.next_back();
        let Some(before) = rest.strip_suffix(end.as_str()) else {
            return false;
        };
        rest = before;
    }
    pieces.flatten().all(|piece| {
        let after = rest.split_once(piece.as_str()).map(|(_, after)| after);
        rest = after.unwrap_or_default();
        after.is_some()
    })
}

fn patterns(text: &str) -> HashSet<Pattern> {
    let mut finder = Finder::default();
    if let Ok(module) = parse_module(text) {
        finder.visit_body(&module.syntax().body);
    }
    finder.found
}

#[derive(Default)]
struct Finder {
    found: HashSet<Pattern>,
}

impl<'a> Visitor<'a> for Finder {
    fn visit_expr(&mut self, expression: &'a Expr) {
        let pattern = pieces(expression);
        if pattern.contains(&None) && pattern.iter().any(Option::is_some) {
            self.found.insert(pattern);
        } else {
            visitor::walk_expr(self, expression);
        }
    }
}

/// The pieces of `f"wh_{x}"`, `"wh_" + x`, `"wh_%s" % x` and `"wh_{}".format(x)`.
fn pieces(expression: &Expr) -> Pattern {
    match expression {
        Expr::StringLiteral(text) => vec![Some(text.value.to_str().to_owned())],
        Expr::FString(text) => text
            .value
            .elements()
            .map(|element| match element {
                InterpolatedStringElement::Literal(piece) => Some(piece.value.to_string()),
                InterpolatedStringElement::Interpolation(_) => None,
            })
            .collect(),
        Expr::BinOp(sum) if sum.op == Operator::Add => {
            [pieces(&sum.left), pieces(&sum.right)].concat()
        }
        Expr::BinOp(filled) if filled.op == Operator::Mod => match &*filled.left {
            Expr::StringLiteral(text) => split(text.value.to_str(), '%', |rest| {
                rest.find(char::is_alphabetic).map(|at| at + 1)
            }),
            _ => vec![None],
        },
        Expr::Call(call) => match &*call.func {
            Expr::Attribute(method) if method.attr.as_str() == "format" => match &*method.value {
                Expr::StringLiteral(text) => split(text.value.to_str(), '{', |rest| {
                    rest.find('}').map(|at| at + 1)
                }),
                _ => vec![None],
            },
            _ => vec![None],
        },
        _ => vec![None],
    }
}

/// The text around places that begin with a sign; `length` tells how long each of them is.
fn split(text: &str, sign: char, length: impl Fn(&str) -> Option<usize>) -> Pattern {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(sign) {
        found.push(Some(rest[..at].to_owned()));
        found.push(None);
        let Some(end) = length(&rest[at..]) else {
            return found;
        };
        rest = &rest[at + end..];
    }
    found.push(Some(rest.to_owned()));
    found
}

#[cfg(test)]
mod tests {
    use super::{declares, fits, is_named, patterns};

    #[test]
    fn ids_put_together_are_known() {
        let text = r#"
a = f"shop.wh_{x}_stock"
b = "tax_%s_group" % x
c = "medium_" + x
d = "level_{}".format(x)
e = f"{module}.{name}"
"#;
        let found = patterns(text);
        let is_known = |id: &str| found.iter().any(|one| fits(one, id));
        assert!(is_known("shop.wh_main_stock"));
        assert!(is_known("tax_ten_group"));
        assert!(is_known("medium_paper"));
        assert!(is_known("level_1"));
        assert!(!is_known("shop.wh_main"));
        assert!(!is_known("other"));
    }

    #[test]
    fn a_use_does_not_make_a_record() {
        assert!(!is_named("env.ref(\"shop.one\")", "one", true));
        assert!(!declares(
            "<field ref=\"shop.one\" groups=\"shop.one\"/>",
            "one"
        ));
        assert!(declares("<asset id=\"shop.one\"/>", "one"));
        assert!(declares("<asset id=\"one\"/>", "one"));
        assert!(declares("eval=\"[{'xml_id': 'shop.one'}]\"", "one"));
        assert!(!is_named("x = \"shop.one\"", "one", false));
        assert!(is_named("x = \"one\"", "one", false));
        assert!(!is_named("# as in \"shop.one\"", "one", true));
    }
}
