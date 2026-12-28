// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The models as a stub for editors, which know nothing about plugins of mypy.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::{self, Write};

use om_struct::{ModelRef, View};

use crate::core::Core;
use crate::field::FieldType;
use crate::orm::environment_model;

/// The module that holds the classes; the stub of the environment refers to it.
pub(crate) const MODELS: &str = "om_mypy_models";

/// Words of Python: `rule["global"]` is the only way to such a field.
const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

const HEAD: &str = "\
# mypy: ignore-errors
# pyright: reportIncompatibleVariableOverride=false
# pyright: reportIncompatibleMethodOverride=false
# Made by om-mypy: run the command again after a change of models.
import builtins
import datetime
import typing

import typing_extensions

import odoo.api
import odoo.models

class Records(odoo.models.BaseModel):
    def __iter__(self) -> typing.Iterator[typing_extensions.Self]: ...
    def __getitem__(self, key) -> typing_extensions.Self: ...
    def create(self, vals_list: dict | builtins.list[dict]) -> typing_extensions.Self: ...
";

/// The stub with a class for every model that the modules see.
pub(crate) fn stub(core: &Core, modules: &[String]) -> Result<String, fmt::Error> {
    let views: Vec<_> = modules.iter().filter_map(|name| core.view(name)).collect();
    let mut models: BTreeMap<&str, Vec<ModelRef<'_>>> = BTreeMap::new();
    for model in views.iter().flat_map(View::models) {
        models.entry(model.name()).or_default().push(model);
    }
    let names = class_names(models.keys().copied());
    let mut imports = BTreeSet::new();
    let mut body = String::new();
    for ((_, mut seen), class) in models.into_iter().zip(names.values()) {
        // The module that sees most of the model tells its order and the types.
        seen.sort_by_key(|model| std::cmp::Reverse(model.linearization().count()));
        write_class(class, &seen, &mut imports, &mut body)?;
        write_fields(core, &names, &seen, &mut body)?;
    }
    write_environment(&names, &mut body)?;
    let mut text = HEAD.to_owned();
    for module in imports {
        writeln!(text, "import {module}")?;
    }
    Ok(text + &body)
}

/// The class with everything that builds the model as its bases.
fn write_class(
    class: &str,
    seen: &[ModelRef<'_>],
    imports: &mut BTreeSet<String>,
    body: &mut String,
) -> fmt::Result {
    let mut known = HashSet::new();
    write!(body, "\nclass {class}(Records")?;
    for base in seen.iter().flat_map(ModelRef::linearization) {
        // `Records` brings the classes of Odoo itself.
        if base.qualified_name().starts_with("odoo.addons.")
            && known.insert(base.qualified_name().to_owned())
            && let Some((module, _)) = base.qualified_name().rsplit_once('.')
        {
            imports.insert(module.to_owned());
            write!(body, ", {}", base.qualified_name())?;
        }
    }
    writeln!(body, "):")
}

fn write_fields(
    core: &Core,
    names: &BTreeMap<&str, String>,
    seen: &[ModelRef<'_>],
    body: &mut String,
) -> fmt::Result {
    let mut fields = BTreeMap::new();
    for field in seen.iter().flat_map(ModelRef::fields) {
        if !KEYWORDS.contains(&field.name()) {
            fields.entry(field.name().to_owned()).or_insert(field);
        }
    }
    if fields.is_empty() {
        writeln!(body, "    ...")?;
    }
    for (name, field) in fields {
        let kind = FieldType::new(&field, core.snapshot().version());
        writeln!(body, "    {name}: {}", written(&kind, names))?;
    }
    Ok(())
}

/// The part of the environment that knows models.
fn write_environment(names: &BTreeMap<&str, String>, body: &mut String) -> fmt::Result {
    writeln!(body, "\nclass Environment:")?;
    for (model, class) in names {
        writeln!(body, "    @typing.overload")?;
        let key = format!("typing.Literal[{model:?}]");
        writeln!(
            body,
            "    def __getitem__(self, model_name: {key}) -> {class}: ..."
        )?;
    }
    writeln!(body, "    @typing.overload")?;
    let any = "odoo.models.BaseModel";
    writeln!(
        body,
        "    def __getitem__(self, model_name: builtins.str) -> {any}: ..."
    )?;
    for name in ["user", "company", "companies"] {
        let class = environment_model(name).and_then(|model| names.get(model));
        writeln!(body, "    @property")?;
        writeln!(
            body,
            "    def {name}(self) -> {}: ...",
            class.map_or(any, String::as_str)
        )?;
    }
    Ok(())
}

/// A name for every class: `sale.order` is `SaleOrder`. No field has such a name, which would hide
/// the class.
fn class_names<'m>(models: impl Iterator<Item = &'m str>) -> BTreeMap<&'m str, String> {
    let mut taken = HashSet::from(["Environment", "Records"].map(str::to_owned));
    let named = models.map(|model| {
        let mut name = String::new();
        for part in model.split(|one: char| !one.is_alphanumeric()) {
            let mut letters = part.chars();
            name.extend(letters.next().into_iter().flat_map(char::to_uppercase));
            name.push_str(letters.as_str());
        }
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        (model, name)
    });
    named.collect()
}

/// The type of a field in words of Python.
fn written(field: &FieldType, names: &BTreeMap<&str, String>) -> String {
    let base = "odoo.models.BaseModel";
    let kind = match (field.value, &field.keys) {
        ("str", Some(keys)) if !keys.is_empty() => {
            let keys: Vec<_> = keys.iter().map(|key| format!("{key:?}")).collect();
            format!("typing.Literal[{}]", keys.join(", "))
        }
        ("date" | "datetime", _) => format!("datetime.{}", field.value),
        ("str" | "int" | "float" | "bool" | "bytes", _) => format!("builtins.{}", field.value),
        ("records", _) => {
            let class = field.comodel.as_deref().and_then(|model| names.get(model));
            class.map_or(base, String::as_str).to_owned()
        }
        ("reference", _) => base.to_owned(),
        _ => "typing.Any".to_owned(),
    };
    if field.is_optional {
        format!("{kind} | typing.Literal[False]")
    } else {
        kind
    }
}

#[cfg(test)]
mod tests {
    use super::class_names;

    #[test]
    fn classes_have_names_of_their_own() {
        let names = class_names(["a.b_c", "a_b.c", "environment"].into_iter());
        let names: Vec<_> = names.into_values().collect();
        assert_eq!(names, ["ABC", "ABC_", "Environment_"]);
    }
}
