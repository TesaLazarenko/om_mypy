// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Which part of the plugin answers a question of mypy about a name.

use crate::orm;

const COLLECTIONS: &[&str] = &[
    "builtins.dict.__getitem__",
    "builtins.dict.get",
    "builtins.dict.items",
    "builtins.dict.pop",
    "builtins.dict.setdefault",
    "builtins.dict.values",
    "builtins.list.__getitem__",
    "builtins.list.__iter__",
    "builtins.list.pop",
];

const COMMANDS: &[&str] = &["odoo.fields.Command", "odoo.orm.commands.Command"];

const CONVERSIONS: &[&str] = &["from_string", "to_date", "to_datetime", "to_string"];

/// Classes that give attributes by names that only running code knows.
const OPEN: &[&str] = &[
    "odoo.http.HTTPRequest",
    "odoo.http._facade.HTTPRequest",
    "odoo.orm.query.TableSQL",
    "odoo.tools.safe_eval.wrap_module",
];

const ROUTES: &[&str] = &["odoo.http.route", "odoo.http.routing_map.route"];

/// Kinds of questions to which only names of Odoo have answers.
pub(crate) const OF_ODOO: [&str; 6] = [
    "attribute",
    "base",
    "function_signature",
    "metaclass",
    "method_signature",
    "mro",
];

/// The part that answers, and what it has to know besides the question.
pub(crate) type Hook = (&'static str, Vec<String>);

/// The part that answers a question about a full name; `model_of` tells the model of a class.
pub(crate) fn hook(
    question: &str,
    name: &str,
    model_of: impl Fn(&str) -> Option<String>,
) -> Option<Hook> {
    let (owner, last) = name.rsplit_once('.').unwrap_or(("", name));
    let is_model =
        || orm::is_base(owner) || (owner.starts_with("odoo.addons.") && model_of(owner).is_some());
    match question {
        "annotation" => annotation(owner, name),
        "mro" => class_order(name, model_of),
        "metaclass" => {
            let is_of_models =
                matches!(name, "odoo.models.MetaModel" | "odoo.orm.models.MetaModel");
            is_of_models.then(|| plain("open_base_model"))
        }
        "base" => name.starts_with("odoo.").then(|| plain("set_members")),
        "attribute" if name.starts_with("odoo.") => Some(attribute(owner, last, model_of)),
        "function" => function(name),
        "function_signature" if is_of_fields(name) => Some(plain("field_call")),
        "function_signature" => ROUTES.contains(&name).then(|| plain("route")),
        "method" => method(owner, last, name, is_model),
        "method_signature" => method_signature(owner, last, is_model),
        _ => None,
    }
}

fn plain(part: &'static str) -> Hook {
    (part, Vec::new())
}

fn is_of_fields(name: &str) -> bool {
    name.starts_with("odoo.fields") || name.starts_with("odoo.orm.fields")
}

fn is_environment(class: &str) -> bool {
    orm::is_environment(class) || class.ends_with("registry.Registry")
}

fn is_reference(owner: &str, name: &str) -> bool {
    (name == "ref" && orm::is_environment(owner)) || name == "browse_ref"
}

fn annotation(module: &str, name: &str) -> Option<Hook> {
    if matches!(name, "typing.Self" | "typing_extensions.Self") {
        return Some(plain("self_annotation"));
    }
    is_of_fields(module).then(|| plain("annotation"))
}

fn class_order(name: &str, model_of: impl Fn(&str) -> Option<String>) -> Option<Hook> {
    if OPEN.contains(&name) {
        Some(plain("open_class"))
    } else if name == "odoo.tools.misc.frozendict" {
        Some(plain("base_frozendict"))
    } else if !orm::attributes(name).is_empty() {
        Some(plain("add_attributes"))
    } else if !name.starts_with("odoo.addons.") {
        None
    } else if model_of(name).is_none() {
        Some(plain("prepare"))
    } else {
        Some(plain("set_bases"))
    }
}

fn attribute(owner: &str, name: &str, model_of: impl Fn(&str) -> Option<String>) -> Hook {
    if let Some(kind) = orm::reading(owner, name) {
        return ("declared", vec![kind.to_owned()]);
    }
    let model = orm::environment_model(name).filter(|_| orm::is_environment(owner));
    if let Some(model) = model {
        ("environment_records", vec![model.to_owned()])
    } else if orm::is_base(owner) && name == "__setattr__" {
        plain("assigned")
    } else if orm::is_base(owner) || model_of(owner).is_some() {
        ("attribute", vec![owner.to_owned(), name.to_owned()])
    } else {
        plain("other_attribute")
    }
}

fn function(name: &str) -> Option<Hook> {
    if name == "odoo.tools.sql.SQL" {
        Some(plain("sql"))
    } else if name == "builtins.type" {
        Some(plain("class_of"))
    } else if name == "collections.defaultdict" || name.starts_with("odoo.tools.") {
        Some(plain("container"))
    } else if name.contains('.') {
        None
    } else {
        // `create of Item`, `"create" of "Item"`: a call of `super()`.
        let clean = name.replace('"', "");
        let method = clean.split_whitespace().next()?;
        Some(("super_result", result(method)))
    }
}

/// The method, what it gives and what of its arguments to check.
fn result(method: &str) -> Vec<String> {
    let given = orm::result_of(method).unwrap_or_default();
    [method, given, orm::checks_of(method)]
        .map(str::to_owned)
        .to_vec()
}

fn method(owner: &str, last: &str, name: &str, is_model: impl Fn() -> bool) -> Option<Hook> {
    if COLLECTIONS.contains(&name) {
        return Some(plain("mixed"));
    }
    if !name.starts_with("odoo.") {
        return None;
    }
    Some(match last {
        "__getitem__" | "get" if orm::is_environment(owner) => plain("environment_item"),
        _ if is_reference(owner, last) => plain("reference"),
        "ref" if owner.starts_with("odoo.tests.") => plain("reference_id"),
        "__getitem__" if is_environment(owner) => plain("registry_item"),
        _ if CONVERSIONS.contains(&last) && is_of_fields(owner) => plain("converted"),
        _ if COMMANDS.contains(&owner) => plain("command"),
        _ if is_model() => ("result", result(last)),
        _ => plain("other_result"),
    })
}

fn method_signature(owner: &str, last: &str, is_model: impl Fn() -> bool) -> Option<Hook> {
    if matches!(last, "__getitem__" | "__contains__" | "get") && is_environment(owner) {
        Some(plain("environment_signature"))
    } else if is_reference(owner, last) {
        Some(plain("checked_reference"))
    } else {
        let taken = orm::taken_by(last).filter(|_| is_model())?;
        Some(("signature", vec![last.to_owned(), taken.to_owned()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(question: &str, name: &str) -> Option<&'static str> {
        let model_of = |class: &str| (class == "odoo.addons.shop.Item").then(|| "item".to_owned());
        hook(question, name, model_of).map(|(part, _)| part)
    }

    #[test]
    fn records_are_told_from_other_classes() {
        let item = part("attribute", "odoo.addons.shop.Item.name");
        assert_eq!(item, Some("attribute"));
        let other = part("attribute", "odoo.addons.shop.Other.name");
        assert_eq!(other, Some("other_attribute"));
        assert_eq!(part("attribute", "builtins.str.name"), None);
        assert_eq!(part("mro", "odoo.addons.shop.Item"), Some("set_bases"));
        assert_eq!(part("mro", "odoo.addons.shop.Other"), Some("prepare"));
    }

    #[test]
    fn a_reference_depends_on_who_gives_it() {
        assert_eq!(
            part("method", "odoo.api.Environment.ref"),
            Some("reference")
        );
        assert_eq!(
            part("method", "odoo.tests.common.TransactionCase.ref"),
            Some("reference_id")
        );
        assert_eq!(part("method", "odoo.addons.shop.Item.ref"), Some("result"));
    }

    #[test]
    fn a_call_of_super_names_its_method() {
        let named = hook("function", "\"create\" of \"Item\"", |_| None);
        let known = ["create", "records", "call"].map(str::to_owned).to_vec();
        assert_eq!(named, Some(("super_result", known)));
        assert_eq!(part("function", "odoo.addons.shop.make"), None);
    }

    #[test]
    fn only_methods_that_odoo_leaves_open_get_a_signature() {
        let write = part("method_signature", "odoo.models.BaseModel.write");
        assert_eq!(write, Some("signature"));
        assert_eq!(
            part("method_signature", "odoo.models.BaseModel.unlink"),
            None
        );
    }
}
