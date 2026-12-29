// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What the methods and attributes of the ORM give. Odoo 17 and 18 annotate few of them.

use crate::hooks::OF_ODOO;

/// Methods of records that give records of the same model.
const SAME_RECORDS: &[&str] = &[
    "__add__",
    "__and__",
    "__or__",
    "__sub__",
    "_filtered_access",
    "_origin",
    "browse",
    "concat",
    "copy",
    "create",
    "ensure_one",
    "exists",
    "filtered",
    "filtered_domain",
    "new",
    "search",
    "search_fetch",
    "sorted",
    "sudo",
    "union",
    "with_company",
    "with_context",
    "with_env",
    "with_prefetch",
    "with_user",
];

/// Methods that get values of fields.
pub(crate) const VALUES: [&str; 6] = ["copy", "copy_data", "create", "new", "update", "write"];

/// Methods that get a domain first.
pub(crate) const DOMAINS: [&str; 8] = [
    "_read_group",
    "_search",
    "filtered_domain",
    "read_group",
    "search",
    "search_count",
    "search_fetch",
    "search_read",
];

/// Methods that group records. They get a domain first too.
pub(crate) const GROUPS: [&str; 5] = [
    "_read_group",
    "_read_grouping_sets",
    "formatted_read_group",
    "formatted_read_grouping_sets",
    "read_group",
];

/// The parameters of [`GROUPS`] with columns.
pub(crate) const COLUMNS: [&str; 4] = ["groupby", "grouping_sets", "aggregates", "fields"];

/// How the name of the model begins whose XML id a method gets.
pub(crate) fn record_wanted(method: &str) -> Option<&'static str> {
    match method {
        "_for_xml_id" => Some("ir.actions."),
        "has_group" | "has_groups" | "user_has_groups" => Some("res.groups"),
        _ => None,
    }
}

/// Which argument of a method names fields.
pub(crate) fn field_list(method: &str) -> Option<usize> {
    match method {
        "filtered" | "grouped" | "mapped" | "read" | "fetch" => Some(0),
        "search_read" | "search_fetch" => Some(1),
        _ => None,
    }
}

/// Whether the plugin checks what a method of records gets.
pub(crate) fn is_checked(method: &str) -> bool {
    method == "sorted"
        || VALUES.contains(&method)
        || DOMAINS.contains(&method)
        || GROUPS.contains(&method)
        || record_wanted(method).is_some()
        || field_list(method).is_some()
}

/// What a method takes first, when Odoo leaves its type out or writes one that is too narrow.
pub(crate) fn taken_by(method: &str) -> Option<&'static str> {
    Some(match method {
        name if VALUES.contains(&name) => "values",
        name if DOMAINS.contains(&name) => "terms",
        "browse" => "ids",
        "read" => "load",
        "filtered" | "grouped" | "mapped" | "sorted" => "function",
        _ => return None,
    })
}

/// The types of the values that a method of [`VALUES`] takes.
pub(crate) fn values_for(method: &str) -> &'static [&'static str] {
    match method {
        "create" => &["values", "rows"],
        "write" | "update" => &["values"],
        _ => &["values", "false", "none"],
    }
}

/// Which arguments of a method of records the plugin checks: those of the whole call or the key
/// of an item.
pub(crate) fn checks_of(method: &str) -> &'static str {
    match method {
        "__getitem__" | "__setitem__" => "item",
        name if is_checked(name) => "call",
        _ => "",
    }
}

const BASES: [&str; 2] = ["odoo.models.BaseModel", "odoo.orm.models.BaseModel"];

const ENVIRONMENTS: [&str; 2] = ["odoo.api.Environment", "odoo.orm.environments.Environment"];

/// Names of Odoo and of its modules that mean the same; Python asks for each list once.
pub(crate) fn names(meaning: &str) -> &'static [&'static str] {
    match meaning {
        "base" => &BASES,
        "environment" => &ENVIRONMENTS,
        // The modules with the class of controllers.
        "http" => &["odoo.http", "odoo.http.routing_map"],
        // Attributes of every model that a model may compute in a property: Odoo only reads them.
        "computed" => &["_order", "_rec_names_search", "_table_query"],
        // Functions that return a decorator and do not say so.
        "decorating" => &["ondelete", "route", "standalone", "tagged", "users"],
        // Classes of objects of the database that other classes of a model replace.
        "database" => &["Constraint", "Index", "UniqueIndex"],
        // Kinds of questions to which only names of Odoo have answers.
        "questions" => &OF_ODOO,
        // Parameters without a type that are values of fields.
        "values" => &["default", "vals", "vals_list", "values"],
        _ => &[],
    }
}

/// Whether the class is the one that all models have among their bases.
pub(crate) fn is_base(class: &str) -> bool {
    BASES.contains(&class)
}

pub(crate) fn is_environment(class: &str) -> bool {
    ENVIRONMENTS.contains(&class)
}

/// What a call of a method without a type gives: `records`, `item` or a type.
pub(crate) fn result_of(method: &str) -> Option<&'static str> {
    Some(match method {
        name if SAME_RECORDS.contains(&name) => "records",
        "__getitem__" => "item",
        "mapped" | "grouped" => "values",
        "_read_group" => "groups",
        "read" | "search_read" => "rows",
        "search_count" | "__len__" => "int",
        "write" | "unlink" => "true",
        "__bool__" | "__contains__" => "bool",
        _ => return None,
    })
}

/// What attributes read as where Odoo declares something else. Odoo 17 gives `ids` no type,
/// `env.cr` of Odoo 18 has a type without `execute`, the context of Odoo 20 is of a class that mypy
/// cannot index, and a controller always works with a request that has an environment.
pub(crate) fn reading(class: &str, attribute: &str) -> Option<&'static str> {
    let is_environment = is_environment(class);
    let is_request = matches!(class, "odoo.http.Request" | "odoo.http.requestlib.Request");
    let is_controller = matches!(
        class,
        "odoo.http.Controller" | "odoo.http.routing_map.Controller"
    );
    let is_record = is_base(class);
    Some(match attribute {
        "ids" if is_record => "ids",
        "cr" if is_environment => "Cursor",
        "context" if is_environment => "dict",
        "env" if is_request || is_controller => "Environment",
        "registry" if is_request => "Registry",
        "params" if is_request => "dict",
        _ => return None,
    })
}

/// The model of the records behind an attribute of the environment.
pub(crate) fn environment_model(attribute: &str) -> Option<&'static str> {
    Some(match attribute {
        "user" => "res.users",
        "company" | "companies" => "res.company",
        _ => return None,
    })
}

/// Names that Odoo puts on its classes in ways that mypy does not see or does not type, with
/// their types.
pub(crate) fn attributes(class: &str) -> &'static [(&'static str, &'static str)] {
    match class {
        "odoo.models.BaseModel" | "odoo.orm.models.BaseModel" => &[
            ("env", "Environment"),
            ("pool", "Registry"),
            ("id", "int"),
            ("_ids", "any"),
            ("_prefetch_ids", "any"),
            ("_fields", "any"),
            ("_base_classes__", "any"),
        ],
        "odoo.api.Environment" | "odoo.orm.environments.Environment" => &[
            ("cr", "Cursor"),
            ("uid", "int"),
            ("uid_origin", "any"),
            ("context", "any"),
            ("su", "bool"),
            ("registry", "Registry"),
            ("cache", "any"),
            ("all", "any"),
            ("args", "any"),
            ("transaction", "any"),
            ("_cache_key", "any"),
            ("_protected", "any"),
        ],
        "odoo.tests.common.BaseCase" => &[
            ("env", "Environment"),
            ("cr", "Cursor"),
            ("registry", "Registry"),
        ],
        "odoo.http.Request" | "odoo.http.requestlib.Request" => {
            &[("env", "Environment"), ("session", "Session")]
        }
        _ => &[],
    }
}

/// Decorators that give the function back.
pub(crate) const DECORATORS: &[&str] = &[
    "autovacuum",
    "model",
    "model_create_multi",
    "private",
    "readonly",
];

/// Functions that give such a decorator.
pub(crate) const DECORATOR_MAKERS: &[&str] = &[
    "constrains",
    "depends",
    "depends_context",
    "onchange",
    "returns",
];

/// What Odoo knows how to put together, with the operators of money.
pub(crate) const AGGREGATORS: [&str; 13] = [
    "array_agg",
    "array_agg_distinct",
    "avg",
    "avg_currency",
    "bool_and",
    "bool_or",
    "count",
    "count_distinct",
    "max",
    "min",
    "recordset",
    "sum",
    "sum_currency",
];

/// Whether a column of `_read_group` may end so: `amount:sum`, `date:month`.
pub(crate) fn is_group_function(name: &str) -> bool {
    const PERIODS: [&str; 9] = [
        "day",
        "day_of_month",
        "day_of_week",
        "day_of_year",
        "hour",
        "month",
        "quarter",
        "week",
        "year",
    ];
    AGGREGATORS.contains(&name) || PERIODS.contains(&name) || name.ends_with(NUMBER_PARTS)
}

const NUMBER_PARTS: &str = "_number";

/// What a column of `_read_group` holds: a type of Python, `value` for what the field reads as,
/// `records` for the records it leads to.
pub(crate) fn group_value(function: Option<&str>) -> &'static str {
    match function {
        None | Some("sum" | "min" | "max") => "value",
        Some("count" | "count_distinct" | "day_of_year" | "day_of_month" | "day_of_week") => "int",
        Some(part) if part.ends_with(NUMBER_PARTS) => "int",
        Some("avg") => "float",
        Some("bool_and" | "bool_or") => "bool",
        Some("recordset") => "records",
        Some("array_agg" | "array_agg_distinct") => "any",
        Some(_) => "value",
    }
}
