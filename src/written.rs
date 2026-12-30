// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! What a file writes into its variables, and the values that these variables stand for.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::iter::successors;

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
    pub(crate) block: usize,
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

/// A place in the order of the code: the line and the block of statements around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct At {
    pub(crate) line: usize,
    pub(crate) block: usize,
}

/// When a value counts: a variable has what it got before `seen`, and other code may change the
/// same dict or list before `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Moment {
    seen: At,
    until: At,
}

impl Moment {
    fn of(at: At) -> Self {
        Self {
            seen: at,
            until: at,
        }
    }

    /// The moment for a value that a dict got at another place, while the dict counts at this one.
    pub(crate) fn or(self, own: Self) -> Self {
        let is_later = own.until.line < self.until.line;
        Self {
            seen: own.seen,
            until: if is_later { self.until } else { own.until },
        }
    }

    /// The moment for what is copied: later changes do not get into the copy.
    pub(crate) fn copied(self) -> Self {
        Self::of(self.seen)
    }

    /// The moment for a value that is given away earlier and stays the same object.
    fn before(self, seen: At) -> Self {
        Self { seen, ..self }
    }
}

/// How a block ends for the code after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum End {
    #[default]
    Open,
    /// `continue` and `break`.
    Loop,
    /// `return` and `raise`.
    Function,
}

/// Statements that run one after another.
#[derive(Debug, Default)]
pub(crate) struct Block {
    pub(crate) parent: Option<usize>,
    /// The line of the `if` or `match` that runs only one of its blocks.
    pub(crate) choice: Option<usize>,
    pub(crate) is_loop: bool,
    pub(crate) end: End,
}

/// A key of a dict with its value.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub(crate) key: Id,
    pub(crate) value: Id,
    /// Whether the dict surely has no unknown source, so that a strange key is a mistake.
    pub(crate) is_own: bool,
    /// Whether the value is only added to what the key has.
    pub(crate) is_added: bool,
}

/// What a file does with one variable. With each value comes its place.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "different code tells each of them, and none rules out another"
)]
pub(crate) struct Variable {
    pub(crate) assigned: Vec<(At, Id)>,
    /// What `+=`, `append` and `extend` add.
    pub(crate) added: Vec<(At, Id)>,
    /// The keys and the values that the code puts into the dict.
    pub(crate) items: Vec<(At, Id, Id)>,
    /// What the code adds to a list in the dict: `values["line_ids"].append(…)`.
    pub(crate) inner: Vec<(At, Id, Id)>,
    /// The dicts that `update` puts into this one.
    pub(crate) merged: Vec<(At, Id)>,
    /// The keys that the code takes out of the dict.
    pub(crate) removed: BTreeSet<String>,
    /// Whether the code takes out what only running code knows.
    pub(crate) is_emptied: bool,
    /// Whether only running code knows what the variable holds.
    pub(crate) is_unclear: bool,
    /// Whether a function gets it: a parameter, or what a loop takes from one.
    pub(crate) is_given: bool,
    /// The variables of the loops over this one.
    pub(crate) loops: Vec<Name>,
    /// The place and the list of the only loop that sets the variable.
    pub(crate) over: Option<(At, Id)>,
    /// Whether the dict gets keys that only running code knows.
    pub(crate) is_refilled: bool,
    /// The place from which on other code may change the dict.
    pub(crate) closed_until: Option<Start>,
    /// The name that an import gives to it, before `as`.
    pub(crate) imported: Option<String>,
}

/// The values of a file.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub(crate) nodes: Vec<Node>,
    pub(crate) variables: Vec<Variable>,
    pub(crate) blocks: Vec<Block>,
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
    block: 0,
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

    /// The moment at which a node itself stands in the code.
    pub(crate) fn moment(&self, id: Id) -> Moment {
        let node = self.node(id);
        Moment::of(At {
            line: node.span.0,
            block: node.block,
        })
    }

    /// The blocks around a place, the inner ones first.
    fn around(&self, block: usize) -> impl Iterator<Item = usize> {
        successors(Some(block), |one| self.blocks.get(*one)?.parent)
    }

    fn is_around(&self, outer: usize, inner: usize) -> bool {
        self.around(inner).any(|one| one == outer)
    }

    /// Whether what one place does is still there at a later one.
    fn reaches(&self, from: At, to: At) -> bool {
        let is_left = |one: &usize| !self.is_around(*one, to.block);
        from.line < to.line
            && self.around(from.block).take_while(is_left).all(|one| {
                let Some(block) = self.blocks.get(one) else {
                    return true;
                };
                let is_other = |other: usize| {
                    let other = self.blocks.get(other);
                    other.is_some_and(|other| {
                        block.choice.is_some()
                            && other.choice == block.choice
                            && other.parent == block.parent
                    })
                };
                let goes_on = match block.end {
                    End::Open => true,
                    End::Function => false,
                    End::Loop => {
                        let is_loop =
                            |one: &usize| self.blocks.get(*one).is_some_and(|one| one.is_loop);
                        let around = self.around(one).find(is_loop);
                        around.is_none_or(|one| !self.is_around(one, to.block))
                    }
                };
                goes_on && !self.around(to.block).any(is_other)
            })
    }

    /// Whether an assignment surely comes between two places.
    fn is_replaced(&self, variable: &Variable, from: At, to: At) -> bool {
        variable.assigned.iter().any(|(at, _)| {
            let is_sure =
                self.is_around(at.block, to.block) || self.is_around(at.block, from.block);
            from.line < at.line && at.line < to.line && is_sure
        })
    }

    /// Whether the variable still has at a place what it got at another one.
    fn has(&self, variable: &Variable, from: At, to: At) -> bool {
        self.reaches(from, to) && !self.is_replaced(variable, from, to)
    }

    /// Whether what changes a dict or a list counts at a moment.
    fn counts(&self, variable: &Variable, at: At, when: Moment) -> bool {
        if at.line < when.seen.line {
            return self.has(variable, at, when.seen);
        }
        let mut assigned = variable.assigned.iter();
        let is_same = !assigned.any(|(one, _)| (when.seen.line..=at.line).contains(&one.line));
        is_same && self.reaches(at, when.until)
    }

    /// Whether the variable may still hold what the function got.
    fn may_be_given(&self, variable: &Variable, at: At) -> bool {
        let is_set =
            |(one, _): &(At, Id)| one.line < at.line && self.is_around(one.block, at.block);
        variable.is_given && !variable.assigned.iter().any(is_set)
    }

    /// Whether the dicts of the variable come from outside of the function.
    fn is_foreign(&self, variable: &Variable, at: At) -> bool {
        match variable.over {
            Some((before, rows)) if variable.assigned.is_empty() && before.line < at.line => self
                .variable(rows)
                .is_none_or(|rows| self.is_foreign(rows, before)),
            _ => self.may_be_given(variable, at),
        }
    }

    /// The expressions that make up the value at a moment: both sides of `+`, both ends of a
    /// condition, what the variable got before. With each comes the moment at which its own
    /// variables count, so that `domain = [*domain, …]` leads to an end.
    pub(crate) fn parts(&self, id: Id, when: Moment) -> Vec<(Id, Moment)> {
        let mut found = Vec::new();
        self.add_parts(id, when, &mut HashSet::new(), &mut found);
        found
    }

    fn add_parts(
        &self,
        id: Id,
        when: Moment,
        met: &mut HashSet<(Id, Moment)>,
        found: &mut Vec<(Id, Moment)>,
    ) {
        if !met.insert((id, when)) {
            return;
        }
        match &self.node(id).kind {
            Kind::Name(_) => {
                let Some(variable) = self.variable(id) else {
                    return;
                };
                if variable.is_unclear || !variable.removed.is_empty() {
                    return;
                }
                self.add_written(variable, when, |value, when| {
                    self.add_parts(value, when, met, found);
                });
            }
            Kind::Joined(joint, values) => {
                let when = joint.moment(when);
                for value in values {
                    self.add_parts(*value, when, met, found);
                }
            }
            _ => found.push((id, when)),
        }
    }

    /// Goes over what a variable was set to and what was added to it.
    fn add_written(&self, variable: &Variable, when: Moment, mut add: impl FnMut(Id, Moment)) {
        for (at, value) in &variable.assigned {
            if self.has(variable, *at, when.seen) {
                add(*value, when.before(*at));
            }
        }
        for (at, value) in &variable.added {
            if self.counts(variable, *at, when) {
                add(*value, when.before(*at));
            }
        }
    }

    /// The keys and values of a dict, or of each dict in a list, at a moment.
    pub(crate) fn entries(&self, id: Id, when: Moment) -> Vec<Entry> {
        let mut found = Vec::new();
        self.add_entries(id, when, &mut HashSet::new(), &mut found);
        let mut met = HashSet::new();
        found.retain(|one| met.insert((one.key, one.value)));
        found
    }

    fn add_entries(
        &self,
        id: Id,
        when: Moment,
        met: &mut HashSet<(Id, Moment)>,
        found: &mut Vec<Entry>,
    ) {
        if !met.insert((id, when)) {
            return;
        }
        match &self.node(id).kind {
            Kind::Name(_) => {
                if let Some(variable) = self.variable(id) {
                    self.add_held(variable, when, met, found);
                }
            }
            Kind::Joined(joint, values) => {
                let when = joint.moment(when);
                for value in values {
                    self.add_entries(*value, when, met, found);
                }
            }
            Kind::List(items) => {
                for item in items {
                    self.add_entries(*item, when, met, found);
                }
            }
            Kind::Made(item) | Kind::Last(item) => self.add_entries(*item, when, met, found),
            Kind::Star(item) => self.add_entries(*item, when.copied(), met, found),
            Kind::Dict(items) => {
                let own: HashSet<_> = items
                    .iter()
                    .filter_map(|(key, _)| self.text((*key)?))
                    .collect();
                for (key, value) in items {
                    if let Some(key) = *key {
                        found.push(Entry {
                            key,
                            value: *value,
                            is_own: true,
                            is_added: false,
                        });
                        continue;
                    }
                    let mut base = Vec::new();
                    self.add_entries(*value, when.copied(), met, &mut base);
                    let is_kept =
                        |one: &Entry| self.text(one.key).is_none_or(|key| !own.contains(key));
                    found.extend(base.into_iter().filter(is_kept));
                }
            }
            _ => {}
        }
    }

    /// Adds what a variable holds and what the code puts into its dicts.
    fn add_held(
        &self,
        variable: &Variable,
        when: Moment,
        met: &mut HashSet<(Id, Moment)>,
        found: &mut Vec<Entry>,
    ) {
        let loops: Vec<_> = variable
            .loops
            .iter()
            .filter_map(|name| self.variables.get(*name))
            .filter(|one| one.over.is_some())
            .collect();
        if variable.is_emptied || loops.iter().any(|one| one.is_emptied) {
            return;
        }
        let mut held = Vec::new();
        if let Some((at, over)) = variable.over.filter(|(at, _)| at.line < when.seen.line) {
            self.add_entries(over, when.before(at), met, &mut held);
        } else if !variable.is_unclear {
            self.add_written(variable, when, |value, when| {
                self.add_entries(value, when, met, &mut held);
            });
        }
        let is_own = !self.is_foreign(variable, when.seen);
        if !variable.is_unclear || (variable.is_given && variable.assigned.is_empty()) {
            self.add_items(variable, when, is_own, &mut held);
        }
        for one in &loops {
            self.add_items(one, Moment::of(when.until), is_own, &mut held);
        }
        let is_removed = |one: &Entry| {
            let mut all = std::iter::once(variable).chain(loops.iter().copied());
            self.text(one.key)
                .is_some_and(|key| all.any(|one| one.removed.contains(key)))
        };
        held.retain(|one| !is_removed(one));
        found.extend(held);
    }

    fn add_items(&self, variable: &Variable, when: Moment, is_own: bool, found: &mut Vec<Entry>) {
        for (items, is_added) in [(&variable.items, false), (&variable.inner, true)] {
            for (at, key, value) in items {
                if self.counts(variable, *at, when) {
                    found.push(Entry {
                        key: *key,
                        value: *value,
                        is_own,
                        is_added,
                    });
                }
            }
        }
        for (at, dict) in &variable.merged {
            if self.counts(variable, *at, when) {
                let merged = self.entries(*dict, Moment::of(*at)).into_iter();
                found.extend(merged.map(|one| Entry {
                    is_own: one.is_own && is_own,
                    ..one
                }));
            }
        }
    }

    /// All that a dict ever holds under a key; nothing when other code may have changed the dict.
    pub(crate) fn kept(&self, owner: Start, key: &str) -> Vec<Span> {
        let variable = self
            .variable_at(owner)
            .filter(|one| one.closed_until.is_some_and(|until| owner < until));
        let Some(variable) = variable.filter(|one| one.is_plain()) else {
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
    /// Whether the variable is set only once.
    fn is_plain(&self) -> bool {
        self.assigned.len() == 1 && !self.is_unclear && self.merged.is_empty()
    }
}

impl Joint {
    /// The moment for the sides: `+` and `|` make a new list or dict of them.
    fn moment(self, when: Moment) -> Moment {
        match self {
            Self::Either => when,
            Self::Add | Self::Bits => when.copied(),
        }
    }
}
