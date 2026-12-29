// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Values that domains compare fields with.

use om_struct::{FieldRef, Value, Version};

/// Operators that compare the value itself, not a pattern, a tree or a domain.
const COMPARING: [&str; 11] = [
    "=", "!=", "=?", "==", "<>", "<", ">", "<=", ">=", "in", "not in",
];
/// What `PostgreSQL` reads as a date besides numbers.
const SPECIAL_DATES: [&str; 7] = [
    "today",
    "now",
    "yesterday",
    "tomorrow",
    "epoch",
    "infinity",
    "-infinity",
];
const WEEKDAYS: [&str; 8] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "week_start",
];

/// The names of the types that a value may have, each with those of its items.
pub(crate) type Kinds = Vec<(String, Vec<String>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Id,
    Number,
    Date,
    Records,
    Other,
}

/// One comparison of a domain.
pub(crate) struct Compared<'v> {
    field: &'v FieldRef<'v>,
    group: Group,
    operator: &'v str,
    version: Version,
    /// Whether the database evaluates the domain, not a loop over records.
    is_search: bool,
}

impl<'v> Compared<'v> {
    /// None when the operator compares no values or a method of the field gets the value.
    pub(crate) fn new(
        field: &'v FieldRef<'v>,
        operator: &'v str,
        version: Version,
        is_search: bool,
    ) -> Option<Self> {
        let is_stored = !matches!(field.argument("store"), None | Some(Value::Bool(false)));
        let has_method = field.argument("search").is_some() && !is_stored;
        if has_method || field.has_unpack() || !COMPARING.contains(&operator) {
            return None;
        }
        let group = match field.kind() {
            _ if field.name() == "id" => Group::Id,
            "integer" | "float" | "monetary" | "many2one_reference" => Group::Number,
            "date" | "datetime" => Group::Date,
            "many2one" | "one2many" | "many2many" => Group::Records,
            _ => Group::Other,
        };
        Some(Self {
            field,
            group,
            operator,
            version,
            is_search,
        })
    }

    /// What is wrong with a written value.
    pub(crate) fn literal_error(&self, value: &Value) -> Option<String> {
        match value {
            Value::List(items) | Value::Tuple(items) if self.takes_list() => {
                items.iter().find_map(|item| self.item_error(item))
            }
            Value::Str(_) if self.wants_list("str") => Some(self.no_list("str")),
            Value::Int(_) if self.wants_list("int") => Some(self.no_list("int")),
            _ => self.item_error(value),
        }
    }

    /// What is wrong with the type of a value. One type that suits is enough: only running code
    /// knows which of them comes.
    pub(crate) fn kind_error(&self, kinds: &Kinds) -> Option<String> {
        let is_empty = |name: &str| matches!(name, "bool" | "none");
        let mut errors = kinds
            .iter()
            .filter(|(name, _)| !is_empty(name))
            .map(|(name, items)| self.one_error(name, items));
        let first = errors.next()??;
        errors.all(|error| error.is_some()).then_some(first)
    }

    fn one_error(&self, name: &str, items: &[String]) -> Option<String> {
        if self.is_refused(name) {
            return Some(self.refusal(name));
        }
        if self.wants_list(name) {
            return Some(self.no_list(name));
        }
        if !self.takes_list() || !matches!(name, "list" | "tuple" | "set" | "frozenset") {
            return None;
        }
        let first = items.first()?;
        let are_refused = items.iter().all(|item| self.is_refused(item));
        are_refused.then(|| self.refusal(first))
    }

    fn item_error(&self, value: &Value) -> Option<String> {
        match (self.group, value) {
            (Group::Id | Group::Number, Value::Str(text))
                if text.trim().parse::<f64>().is_err() =>
            {
                Some(self.unread(text, "number"))
            }
            (Group::Date, Value::Str(text)) if !is_date(text, self.version) => {
                Some(self.unread(text, "date"))
            }
            (Group::Date, Value::Int(_)) => Some(self.refusal("int")),
            _ => None,
        }
    }

    fn takes_list(&self) -> bool {
        matches!(self.operator, "in" | "not in" | "=" | "!=")
    }

    /// Before Odoo 19 a search raises an error for `in` with anything but a list or a tuple.
    fn wants_list(&self, name: &str) -> bool {
        let is_one = matches!(name, "str" | "int" | "float" | "date" | "datetime");
        let is_other = matches!(name, "set" | "frozenset" | "dict_keys");
        self.is_search
            && self.version < Version::V19
            && matches!(self.operator, "in" | "not in")
            && match self.field.kind() {
                "one2many" | "many2many" => false,
                "many2one" => (is_one && name != "str") || is_other,
                _ => is_one || is_other,
            }
    }

    fn is_refused(&self, name: &str) -> bool {
        name == "model"
            || match self.group {
                // The database reads digits in a text as an id.
                Group::Id => matches!(name, "bytes" | "date" | "datetime" | "dict"),
                Group::Number => matches!(name, "str" | "bytes" | "date" | "datetime" | "dict"),
                Group::Date => matches!(name, "int" | "float" | "bytes" | "dict"),
                Group::Records => matches!(name, "date" | "datetime" | "dict"),
                Group::Other => false,
            }
    }

    fn subject(&self) -> String {
        let model = self.field.model().name();
        let name = self.field.name();
        format!(
            "Field \"{name}\" of Odoo model \"{model}\" is {}",
            self.field.kind()
        )
    }

    fn refusal(&self, name: &str) -> String {
        if name == "model" {
            return "A domain compares with ids, not with records".to_owned();
        }
        format!("{} and is not compared with \"{name}\"", self.subject())
    }

    fn unread(&self, text: &str, wanted: &str) -> String {
        format!("{}, and \"{text}\" is not a {wanted}", self.subject())
    }

    fn no_list(&self, name: &str) -> String {
        format!(
            "Operator \"{}\" takes a list or a tuple, not \"{name}\"",
            self.operator
        )
    }
}

fn is_date(text: &str, version: Version) -> bool {
    let text = text.trim();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let is_calendar = digits > 0 && text[digits..].starts_with('-');
    if is_calendar {
        return is_calendar_date(text, version >= Version::V19);
    }
    if version >= Version::V19 {
        return is_relative(text);
    }
    SPECIAL_DATES.contains(&text) || digits > 0
}

/// Reads `2026-01-31` at the start; what follows it is the time.
fn is_calendar_date(text: &str, is_strict: bool) -> bool {
    let day = text.split([' ', 'T']).next().unwrap_or_default();
    if day.contains('W') {
        return true;
    }
    let parts: Vec<_> = day.split('-').collect();
    let numbers: Vec<_> = parts.iter().map(|part| part.parse::<u32>()).collect();
    let [Ok(year), Ok(month), Ok(day)] = numbers[..] else {
        return false;
    };
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if is_leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    let widths = parts.iter().map(|part| part.len());
    (1..=last).contains(&day) && (!is_strict || widths.eq([4, 2, 2]))
}

/// `today -7d =monday`: how Odoo writes dates since version 19.
fn is_relative(text: &str) -> bool {
    let mut terms = text.split_whitespace().peekable();
    if terms.peek().is_none() {
        return false;
    }
    terms.next_if(|term| matches!(*term, "today" | "now"));
    terms.all(|term| {
        let Some(rest) = term.strip_prefix(['+', '-', '=']) else {
            return false;
        };
        let number = rest.strip_suffix(['d', 'w', 'm', 'y', 'H', 'M', 'S']);
        WEEKDAYS.contains(&rest) || number.is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dates() {
        for good in ["2026-12-29", "2024-02-29 10:00:00", "today"] {
            assert!(is_date(good, Version::V17), "{good}");
            assert!(is_date(good, Version::V19), "{good}");
        }
        for bad in ["", "2026-99-99", "2026-02-29", "2026-01", "soon"] {
            assert!(!is_date(bad, Version::V17), "{bad}");
            assert!(!is_date(bad, Version::V19), "{bad}");
        }
        assert!(is_date("2026-1-5", Version::V18));
        assert!(!is_date("2026-1-5", Version::V20));
        assert!(is_date("today -7d =monday +3H", Version::V20));
        assert!(!is_date("today -7d", Version::V18));
        assert!(!is_date("today -7x", Version::V20));
    }
}
