// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What a file writes into its variables, and the values that these variables stand for.

use std::collections::{BTreeSet, HashMap, HashSet};

use om_struct::Value;

use crate::lines::Span;

/// The place of a value in [`Written`].
pub(crate) type Id = usize;

/// The place of a variable in [`Written`].
pub(crate) type Name = usize;

/// The line and the column.
pub(crate) type Start = (usize, usize);

/// An expression as far as the checks look into it.
#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) span: Span,
    pub(crate) kind: Kind,
}

#[derive(Debug)]
pub(crate) enum Kind {
    /// A text, a whole number, a flag or `None`.
    Literal(Value),
    Name(Option<Name>),
    List(Vec<Id>),
    Tuple(Vec<Id>),
    Dict(Vec<(Option<Id>, Id)>),
    /// `[… for … in …]` with its item.
    Made(Id),
    Star(Id),
    /// An operator before a value.
    Unary(Id),
    /// Any of the values, or all of them together: `+`, `or`, `|`, `&`, `… if … else …`.
    Joined(Joint, Vec<Id>),
    /// The last value of `and`.
    Last(Id),
    Attribute(String, Id),
    /// The name of the function, whether `Command` has it, and the arguments.
    Call(String, bool, Vec<Id>),
    /// Only running code knows it.
    Unclear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Joint {
    Add,
    Bits,
    Either,
}

/// What a file does with one variable. With each value comes its line.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "different code tells each of them, and none rules out another"
)]
pub(crate) struct Variable {
    pub(crate) assigned: Vec<(usize, Id)>,
    /// What `+=`, `append` and `extend` add.
    pub(crate) added: Vec<(usize, Id)>,
    /// The keys and the values that the code puts into the dict.
    pub(crate) items: Vec<(usize, Id, Id)>,
    /// The keys that the code takes out of the dict.
    pub(crate) removed: BTreeSet<String>,
    /// Whether only running code knows what the variable holds.
    pub(crate) is_unclear: bool,
    /// Whether a function gets it: a parameter, or what a loop takes from one.
    pub(crate) is_given: bool,
    /// The variables of the loops over this one.
    pub(crate) loops: Vec<Name>,
    /// Whether the dict gets keys that only running code knows.
    pub(crate) is_refilled: bool,
    /// Whether no other code can change the dict.
    pub(crate) is_closed: bool,
    /// The name that an import gives to it, before `as`.
    pub(crate) imported: Option<String>,
}

/// The values of a file.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub(crate) nodes: Vec<Node>,
    pub(crate) variables: Vec<Variable>,
    /// The values by their places. Letters of several bytes may give two of them one place, which
    /// then tells nothing.
    pub(crate) places: HashMap<Span, Option<Id>>,
    /// The variables behind names by the places of these.
    pub(crate) names: HashMap<Start, Name>,
    /// What assignments give to attributes.
    pub(crate) set: HashMap<(usize, usize, String), Id>,
    /// The keys that the file puts into any dict.
    pub(crate) keys: HashSet<String>,
}

const UNCLEAR: Node = Node {
    span: (0, 0, 0, 0),
    kind: Kind::Unclear,
};

impl Written {
    pub(crate) fn node(&self, id: Id) -> &Node {
        self.nodes.get(id).unwrap_or(&UNCLEAR)
    }

    pub(crate) fn at(&self, span: Span) -> Option<Id> {
        self.places.get(&span).copied().flatten()
    }

    pub(crate) fn text(&self, id: Id) -> Option<&str> {
        match &self.node(id).kind {
            Kind::Literal(value) => value.as_str(),
            _ => None,
        }
    }

    pub(crate) fn variable(&self, id: Id) -> Option<&Variable> {
        match self.node(id).kind {
            Kind::Name(Some(name)) => self.variables.get(name),
            _ => None,
        }
    }

    pub(crate) fn variable_at(&self, start: Start) -> Option<&Variable> {
        self.variables.get(*self.names.get(&start)?)
    }

    /// The value of a literal; what only running code knows is a computed one.
    pub(crate) fn value(&self, id: Id) -> Value {
        let all = |items: &[Id]| items.iter().map(|item| self.value(*item)).collect();
        match &self.node(id).kind {
            Kind::Literal(value) => value.clone(),
            Kind::List(items) => Value::List(all(items)),
            Kind::Tuple(items) => Value::Tuple(all(items)),
            _ => Value::Computed("…".into()),
        }
    }

    /// The expressions that make up the value at a line: both sides of `+`, both ends of a
    /// condition, what the variable got before. With each comes the line at which its own
    /// variables count, so that `domain = [*domain, …]` leads to an end.
    pub(crate) fn parts(&self, id: Id, line: usize) -> Vec<(Id, usize)> {
        let mut found = Vec::new();
        self.add_parts(id, line, &mut found);
        found
    }

    fn add_parts(&self, id: Id, line: usize, found: &mut Vec<(Id, usize)>) {
        let inner = |id: Id, line, found: &mut _| {
            let is_changed = self.variable(id).is_some_and(|one| !one.removed.is_empty());
            if !is_changed {
                self.add_parts(id, line, found);
            }
        };
        match &self.node(id).kind {
            Kind::Name(_) => {
                let Some((variable, start)) = self.variable(id).and_then(Variable::plain) else {
                    return;
                };
                for (before, value) in variable.assigned.iter().chain(&variable.added) {
                    if (start..line).contains(before) {
                        inner(*value, *before, found);
                    }
                }
            }
            Kind::Joined(_, values) => {
                for value in values {
                    inner(*value, line, found);
                }
            }
            _ => found.push((id, line)),
        }
    }

    /// The keys and values that `values["name"] = …` put into a dict before a line.
    pub(crate) fn items(&self, id: Id, line: usize) -> Vec<(Id, Id)> {
        let Some((variable, start)) = self.variable(id).and_then(Variable::plain) else {
            return Vec::new();
        };
        let items = variable.items.iter();
        items
            .filter(|(before, ..)| start < *before && *before < line)
            .map(|(_, key, value)| (*key, *value))
            .collect()
    }

    /// The keys and values that a function puts into a dict that it gets, or into each dict of a
    /// list, before a line. The dict may have any other keys.
    pub(crate) fn given_items(&self, id: Id, line: usize) -> Vec<(Id, Id)> {
        let Some(variable) = self.variable(id) else {
            return Vec::new();
        };
        let loops = variable.loops.iter();
        let loops = loops.filter_map(|name| self.variables.get(*name));
        std::iter::once(variable)
            .chain(loops)
            .filter(|one| one.is_given && one.assigned.is_empty())
            .flat_map(|one| &one.items)
            .filter(|(before, ..)| *before < line)
            .map(|(_, key, value)| (*key, *value))
            .collect()
    }

    /// All that a dict ever holds under a key; nothing when other code may change the dict.
    pub(crate) fn kept(&self, owner: Start, key: &str) -> Vec<Span> {
        let variable = self.variable_at(owner).filter(|one| one.is_closed);
        let Some((variable, _)) = variable.and_then(Variable::plain) else {
            return Vec::new();
        };
        let made = variable
            .assigned
            .first()
            .map(|(_, id)| &self.node(*id).kind);
        let Some(Kind::Dict(made)) = made else {
            return Vec::new();
        };
        if made.iter().any(|(key, _)| key.is_none()) {
            return Vec::new();
        }
        let made = made
            .iter()
            .filter_map(|(key, value)| Some(((*key)?, *value)));
        let later = variable.items.iter().map(|(_, key, value)| (*key, *value));
        made.chain(later)
            .filter(|(name, _)| self.text(*name) == Some(key))
            .map(|(_, value)| self.node(value).span)
            .collect()
    }
}

impl Variable {
    /// The variable with the line of its only assignment.
    fn plain(&self) -> Option<(&Self, usize)> {
        match self.assigned[..] {
            [(start, _)] if !self.is_unclear => Some((self, start)),
            _ => None,
        }
    }
}
