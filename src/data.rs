// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The records that data files of modules create.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};
use ruff_python_ast::Expr;
use ruff_python_parser::parse_expression;

/// The models of records by their full XML ids: `base.main_partner`.
pub(crate) type Records = HashMap<String, String>;

/// Lists of files in a manifest that Odoo loads.
const LISTS: [&str; 5] = ["data", "demo", "init_xml", "update_xml", "demo_xml"];

/// Names of ids that Odoo itself gives to records about modules, models and fields.
const REFLECTED: [(&str, &str); 7] = [
    ("module_category_", "ir.module.category"),
    ("module_", "ir.module.module"),
    ("model_inherit__", "ir.model.inherit"),
    ("model_", "ir.model"),
    ("field_", "ir.model.fields"),
    ("selection__", "ir.model.fields.selection"),
    ("constraint_", "ir.model.constraint"),
];

/// The model of a record that no file declares: Odoo makes one for each module, model and field.
pub(crate) fn reflected(name: &str) -> Option<&'static str> {
    let is_known = |(start, _): &&(&str, _)| name.starts_with(start);
    REFLECTED.iter().find(is_known).map(|(_, model)| *model)
}

/// Reads the files that the manifest of a module lists.
pub(crate) fn read(module: &str, directory: &Path) -> Records {
    read_some(module, directory, |_| true)
}

/// The records that the files of a module create under the names of other modules.
pub(crate) fn read_lent(module: &str, directory: &Path) -> Records {
    let mut found = read_some(module, directory, |text| lends(module, text));
    found.retain(|id, _| id.split('.').next() != Some(module));
    found
}

/// Whether a file may name a record of another module; much faster than to read its structure.
fn lends(module: &str, text: &str) -> bool {
    let is_other = |id: &str| {
        let id = id.trim_start_matches(['"', '\'']);
        let end = id.find(|part: char| !part.is_alphanumeric() && part != '_');
        end.is_some_and(|end| id[end..].starts_with('.') && &id[..end] != module)
    };
    if text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('<')
    {
        text.match_indices(" id=")
            .any(|(at, start)| is_other(&text[at + start.len()..]))
    } else {
        text.lines().any(is_other)
    }
}

fn read_some(module: &str, directory: &Path, is_read: impl Fn(&str) -> bool) -> Records {
    let mut found = Records::new();
    if module == "base" {
        let first = directory.join("data").join("base_data.sql");
        read_sql(&fs::read_to_string(first).unwrap_or_default(), &mut found);
    }
    for file in listed(directory) {
        let path = directory.join(&file);
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if !is_read(&text) {
            continue;
        }
        let name = Path::new(&file);
        if name.extension().is_some_and(|end| end == "xml") {
            read_xml(module, &text, &mut found);
        } else if name.extension().is_some_and(|end| end == "csv")
            && let Some(stem) = name.file_stem().and_then(|stem| stem.to_str())
        {
            let model = stem.split('-').next().unwrap_or(stem);
            for id in csv_ids(&text) {
                found.insert(full(module, &id), model.to_owned());
            }
        }
    }
    found
}

pub(crate) fn listed(directory: &Path) -> Vec<String> {
    let text = fs::read_to_string(directory.join("__manifest__.py")).unwrap_or_default();
    let code = text.lines().filter(|line| !line.starts_with('#'));
    let code = code.collect::<Vec<_>>().join("\n");
    let Ok(parsed) = parse_expression(code.trim()) else {
        return Vec::new();
    };
    let Expr::Dict(manifest) = &*parsed.syntax().body else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for item in &manifest.items {
        if let Some(Expr::StringLiteral(key)) = &item.key
            && LISTS.contains(&key.value.to_str())
        {
            add_texts(&item.value, &mut found);
        }
    }
    found
}

fn add_texts(files: &Expr, found: &mut Vec<String>) {
    match files {
        Expr::StringLiteral(file) => found.push(file.value.to_str().to_owned()),
        Expr::List(list) => list.elts.iter().for_each(|one| add_texts(one, found)),
        Expr::Tuple(tuple) => tuple.elts.iter().for_each(|one| add_texts(one, found)),
        Expr::BinOp(sum) => {
            add_texts(&sum.left, found);
            add_texts(&sum.right, found);
        }
        _ => {}
    }
}

pub(crate) fn full(module: &str, id: &str) -> String {
    if id.contains('.') {
        id.to_owned()
    } else {
        format!("{module}.{id}")
    }
}

pub(crate) fn options<'t>() -> ParsingOptions<'t> {
    ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    }
}

fn read_xml(module: &str, text: &str, found: &mut Records) {
    let Ok(document) = Document::parse_with_options(text, options()) else {
        return;
    };
    for node in document.descendants().filter(Node::is_element) {
        let model = match node.tag_name().name() {
            "record" => node.attribute("model"),
            "template" => Some("ir.ui.view"),
            "menuitem" => Some("ir.ui.menu"),
            "asset" => Some("ir.asset"),
            "report" => Some("ir.actions.report"),
            "act_window" => Some("ir.actions.act_window"),
            _ => None,
        };
        if let (Some(model), Some(id)) = (model, node.attribute("id")) {
            found.insert(full(module, id), model.to_owned());
        }
    }
}

/// `insert into ir_model_data (name, module, model, …) VALUES ('main_company', 'base', …)`.
fn read_sql(text: &str, found: &mut Records) {
    let inserts = text.split("insert into ir_model_data").skip(1);
    for values in inserts.filter_map(|insert| insert.split_once("VALUES")) {
        let mut quoted = values.1.split('\'').skip(1).step_by(2);
        if let (Some(name), Some(module), Some(model)) =
            (quoted.next(), quoted.next(), quoted.next())
        {
            found.insert(full(module, name), model.to_owned());
        }
    }
}

/// The column `id` of a file with a header.
pub(crate) fn csv_ids(text: &str) -> Vec<String> {
    let mut rows = rows(text).into_iter();
    let (_, header) = rows.next().unwrap_or_default();
    let Some(at) = header.iter().position(|name| name.trim() == "id") else {
        return Vec::new();
    };
    rows.filter_map(|(_, row)| row.into_iter().nth(at))
        .filter(|id| !id.is_empty())
        .collect()
}

/// The rows of a table with the lines at which they begin.
pub(crate) fn rows(text: &str) -> Vec<(u32, Vec<String>)> {
    let mut rows = vec![(1, vec![String::new()])];
    let mut is_quoted = false;
    let mut line = 1;
    for character in text.trim_start_matches('\u{feff}').chars() {
        if character == '\n' {
            line += 1;
        }
        match character {
            '"' => is_quoted = !is_quoted,
            '\r' if !is_quoted => {}
            '\n' if !is_quoted => rows.push((line, vec![String::new()])),
            ',' if !is_quoted => {
                if let Some((_, row)) = rows.last_mut() {
                    row.push(String::new());
                }
            }
            _ => {
                if let Some(cell) = rows.last_mut().and_then(|(_, row)| row.last_mut()) {
                    cell.push(character);
                }
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{Records, csv_ids, lends, read_sql, read_xml};

    #[test]
    fn records_of_other_modules_are_seen() {
        assert!(lends(
            "shop",
            "<odoo><record model='x' id='sale.one'/></odoo>"
        ));
        assert!(!lends(
            "shop",
            "<odoo><record id=\"shop.one\"/><b id=\"two\"/></odoo>"
        ));
        assert!(lends("shop", "id,name\nsale.one,One\n"));
        assert!(!lends("shop", "id,name\none,1.5\n"));
    }

    #[test]
    fn xml_gives_records_of_all_kinds() {
        let text = r#"<?xml version="1.0"?><odoo>
            <record id="one" model="res.partner"><field name="child_ids">
                <record id="inner" model="res.bank"/></field></record>
            <!-- <record id="no" model="res.partner"/> -->
            <template id="view"/><menuitem id="other.menu"/></odoo>"#;
        let mut found = Records::new();
        read_xml("shop", text, &mut found);
        let model = |id| found.get(id).map(String::as_str);
        assert_eq!(model("shop.one"), Some("res.partner"));
        assert_eq!(model("shop.inner"), Some("res.bank"));
        assert_eq!(model("shop.view"), Some("ir.ui.view"));
        assert_eq!(model("other.menu"), Some("ir.ui.menu"));
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn a_table_gives_its_ids() {
        let text = "name,\"id\"\n\"a, b\nc\",one\nd,two\n";
        assert_eq!(csv_ids(text), ["one", "two"]);
    }

    #[test]
    fn sql_gives_the_first_records() {
        let text = "insert into ir_model_data (name, module, model) VALUES ('a', 'base', 'res.x');";
        let mut found = Records::new();
        read_sql(text, &mut found);
        assert_eq!(found.get("base.a").map(String::as_str), Some("res.x"));
    }
}
